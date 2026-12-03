//! Camada segura sobre COM/WASAPI (Windows) para enumeração, reprodução, captura e loopback.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::mem::{ManuallyDrop, size_of};
use std::ptr;
use std::slice;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
    AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, ActivateAudioInterfaceAsync, DEVICE_STATE_ACTIVE,
    EDataFlow, IActivateAudioInterfaceCompletionHandler, IAudioCaptureClient, IAudioClient,
    IAudioRenderClient, IMMDevice, IMMDeviceEnumerator, IMMEndpoint, MMDeviceEnumerator,
    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eCapture,
    eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{BSTR, GUID, HRESULT, HSTRING, IUnknown, Interface, PCWSTR, PWSTR};

#[derive(Debug, thiserror::Error)]
pub(crate) enum WasapiError {
    #[error("windows audio error: {0}")]
    Windows(#[from] windows::core::Error),
    #[error("invalid UTF-16 string from windows: {0}")]
    Utf16(#[from] std::string::FromUtf16Error),
    #[error("unsupported audio format")]
    UnsupportedFormat,
    #[error("unsupported audio subformat: {0:?}")]
    UnsupportedSubformat(GUID),
    #[error("illegal audio device direction: {0}")]
    IllegalDirection(i32),
    #[error("audio client has not been initialized")]
    ClientNotInitialized,
    #[error("audio event wait timed out")]
    EventTimeout,
    #[error("write length {received} is not a multiple of frame size {frame_bytes}")]
    DataLengthMismatch { received: usize, frame_bytes: usize },
    #[error("cannot render to a capture device")]
    RenderToCaptureDevice,
    #[error("activation succeeded without returning an audio client")]
    MissingActivatedInterface,
    #[error("audio device returned a null buffer pointer")]
    NullBuffer,
}

/// RAII guard for COM multi-threaded apartment initialization on the current thread.
pub(crate) struct ComGuard {
    // `!Send + !Sync` so `CoUninitialize` always runs on the same thread as `CoInitializeEx`.
    _not_send_sync: PhantomData<*mut ()>,
}

impl ComGuard {
    pub(crate) fn enter_mta() -> Result<Self, WasapiError> {
        #[expect(
            unsafe_code,
            reason = "CoInitializeEx has no safe wrapper in the windows crate"
        )]
        // SAFETY: initializes COM MTA for this thread; balanced by `CoUninitialize` in `Drop`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self {
            _not_send_sync: PhantomData,
        })
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "CoUninitialize has no safe wrapper in the windows crate"
        )]
        // SAFETY: balances the matching successful `CoInitializeEx` on this same thread.
        unsafe {
            CoUninitialize();
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Direction {
    Render,
    Capture,
}

impl Direction {
    fn to_data_flow(self) -> EDataFlow {
        match self {
            Self::Render => eRender,
            Self::Capture => eCapture,
        }
    }

    fn from_data_flow(flow: EDataFlow) -> Result<Self, WasapiError> {
        if flow == eRender {
            Ok(Self::Render)
        } else if flow == eCapture {
            Ok(Self::Capture)
        } else {
            Err(WasapiError::IllegalDirection(flow.0))
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SampleType {
    Float,
    Int,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StreamMode {
    PollingShared {
        autoconvert: bool,
        buffer_duration_hns: i64,
    },
    EventsShared {
        autoconvert: bool,
        buffer_duration_hns: i64,
    },
}

#[derive(Clone)]
pub(crate) struct WaveFormat {
    wave_fmt: WAVEFORMATEXTENSIBLE,
}

impl WaveFormat {
    pub(crate) fn new(
        store_bits: usize,
        valid_bits: usize,
        sample_type: SampleType,
        sample_rate: u32,
        channels: usize,
    ) -> Self {
        let block_align = channels * store_bits / 8;
        let byte_rate = sample_rate as usize * block_align;
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: channels as u16,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: byte_rate as u32,
            nBlockAlign: block_align as u16,
            wBitsPerSample: store_bits as u16,
            cbSize: 22,
        };
        let samples = WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: valid_bits as u16,
        };
        let subformat = match sample_type {
            SampleType::Float => KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            SampleType::Int => KSDATAFORMAT_SUBTYPE_PCM,
        };
        let mask = default_channel_mask(channels);
        Self {
            wave_fmt: WAVEFORMATEXTENSIBLE {
                Format: format,
                Samples: samples,
                dwChannelMask: mask,
                SubFormat: subformat,
            },
        }
    }

    pub(crate) fn from_waveformatex(header: WAVEFORMATEX) -> Result<Self, WasapiError> {
        let channels = usize::from(header.nChannels);
        if channels == 0 {
            return Err(WasapiError::UnsupportedFormat);
        }
        let sample_type = match u32::from(header.wFormatTag) {
            WAVE_FORMAT_PCM => SampleType::Int,
            WAVE_FORMAT_IEEE_FLOAT => SampleType::Float,
            _ => return Err(WasapiError::UnsupportedFormat),
        };
        let block_align = usize::from(header.nBlockAlign);
        let store_bits = (8 * block_align) / channels;
        if store_bits == 0 {
            return Err(WasapiError::UnsupportedFormat);
        }
        let valid_bits = usize::from(header.wBitsPerSample);
        Ok(Self::new(
            store_bits,
            valid_bits,
            sample_type,
            header.nSamplesPerSec,
            channels,
        ))
    }

    pub(crate) fn bits_per_sample(&self) -> u16 {
        self.wave_fmt.Format.wBitsPerSample
    }

    pub(crate) fn sample_rate(&self) -> u32 {
        self.wave_fmt.Format.nSamplesPerSec
    }

    pub(crate) fn channels(&self) -> u16 {
        self.wave_fmt.Format.nChannels
    }

    pub(crate) fn block_align(&self) -> usize {
        usize::from(self.wave_fmt.Format.nBlockAlign)
    }

    pub(crate) fn subformat(&self) -> Result<SampleType, WasapiError> {
        let guid = self.wave_fmt.SubFormat;
        if guid == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT {
            Ok(SampleType::Float)
        } else if guid == KSDATAFORMAT_SUBTYPE_PCM {
            Ok(SampleType::Int)
        } else {
            Err(WasapiError::UnsupportedSubformat(guid))
        }
    }

    pub(crate) fn is_float32(&self) -> bool {
        self.bits_per_sample() == 32 && matches!(self.subformat(), Ok(SampleType::Float))
    }

    fn as_waveformatex_ptr(&self) -> *const WAVEFORMATEX {
        &raw const self.wave_fmt.Format
    }
}

fn default_channel_mask(channels: usize) -> u32 {
    if (1..=18).contains(&channels) {
        (1u32 << channels) - 1
    } else {
        0
    }
}

fn compute_stream_flags(
    device_direction: Direction,
    stream_direction: Direction,
    stream_mode: StreamMode,
) -> Result<(u32, i64), WasapiError> {
    let mut flags = match (device_direction, stream_direction) {
        (Direction::Render, Direction::Capture) => AUDCLNT_STREAMFLAGS_LOOPBACK,
        (Direction::Capture, Direction::Render) => return Err(WasapiError::RenderToCaptureDevice),
        _ => 0,
    };
    let (autoconvert, events, buffer_duration_hns) = match stream_mode {
        StreamMode::PollingShared {
            autoconvert,
            buffer_duration_hns,
        } => (autoconvert, false, buffer_duration_hns),
        StreamMode::EventsShared {
            autoconvert,
            buffer_duration_hns,
        } => (autoconvert, true, buffer_duration_hns),
    };
    if autoconvert {
        flags |= AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    }
    if events {
        flags |= AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
    }
    Ok((flags, buffer_duration_hns))
}

fn build_process_loopback_params(
    process_id: u32,
    include_tree: bool,
) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process_id,
                ProcessLoopbackMode: if include_tree {
                    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                } else {
                    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                },
            },
        },
    }
}

fn validate_write_frames(byte_len: usize, bytes_per_frame: usize) -> Result<u32, WasapiError> {
    if bytes_per_frame == 0 || !byte_len.is_multiple_of(bytes_per_frame) {
        return Err(WasapiError::DataLengthMismatch {
            received: byte_len,
            frame_bytes: bytes_per_frame,
        });
    }
    u32::try_from(byte_len / bytes_per_frame).map_err(|_| WasapiError::DataLengthMismatch {
        received: byte_len,
        frame_bytes: bytes_per_frame,
    })
}

fn parse_waveformatex_bytes(bytes: &[u8]) -> Result<WaveFormat, WasapiError> {
    if bytes.len() < size_of::<WAVEFORMATEX>() {
        return Err(WasapiError::UnsupportedFormat);
    }
    #[expect(
        unsafe_code,
        reason = "WAVEFORMATEX is a packed C struct read from a length-checked byte slice"
    )]
    // SAFETY: `bytes.len() >= size_of::<WAVEFORMATEX>()` is verified above and `WAVEFORMATEX`
    // is a plain-old-data `#[repr(C, packed(1))]` struct.
    let header = unsafe { ptr::read_unaligned(bytes.as_ptr().cast::<WAVEFORMATEX>()) };
    if u32::from(header.wFormatTag) == WAVE_FORMAT_EXTENSIBLE {
        const MIN_EXT_SIZE: usize = size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>();
        if usize::from(header.cbSize) < MIN_EXT_SIZE
            || bytes.len() < size_of::<WAVEFORMATEXTENSIBLE>()
        {
            return Err(WasapiError::UnsupportedFormat);
        }
        #[expect(
            unsafe_code,
            reason = "WAVEFORMATEXTENSIBLE is a packed C struct read from a length-checked byte slice"
        )]
        // SAFETY: `bytes.len() >= size_of::<WAVEFORMATEXTENSIBLE>()` is verified above and
        // `WAVEFORMATEXTENSIBLE` is a plain-old-data `#[repr(C, packed(1))]` struct.
        let ext = unsafe { ptr::read_unaligned(bytes.as_ptr().cast::<WAVEFORMATEXTENSIBLE>()) };
        return Ok(WaveFormat { wave_fmt: ext });
    }
    WaveFormat::from_waveformatex(header)
}

struct CoTaskMemGuard(*const c_void);

impl Drop for CoTaskMemGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            #[expect(
                unsafe_code,
                reason = "CoTaskMemFree has no safe wrapper in the windows crate"
            )]
            // SAFETY: `self.0` was allocated by a COM API using the task memory allocator and is freed once.
            unsafe {
                CoTaskMemFree(Some(self.0));
            }
        }
    }
}

fn take_pwstr(pwstr: PWSTR) -> Result<String, WasapiError> {
    let _guard = CoTaskMemGuard(pwstr.0.cast());
    if pwstr.is_null() {
        return Ok(String::new());
    }
    #[expect(
        unsafe_code,
        reason = "PWSTR::to_string reads a COM-allocated NUL-terminated UTF-16 string"
    )]
    // SAFETY: `pwstr` is a non-null NUL-terminated UTF-16 string returned by COM, alive until `_guard` drops.
    let text = unsafe { pwstr.to_string() }?;
    Ok(text)
}

pub(crate) struct DeviceEnumerator {
    enumerator: IMMDeviceEnumerator,
}

impl DeviceEnumerator {
    pub(crate) fn new() -> Result<Self, WasapiError> {
        #[expect(
            unsafe_code,
            reason = "CoCreateInstance has no safe wrapper in the windows crate"
        )]
        // SAFETY: COM is initialized on this thread by `ComGuard`; `MMDeviceEnumerator` is a valid CLSID.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        Ok(Self { enumerator })
    }

    pub(crate) fn default_device(&self, direction: Direction) -> Result<Device, WasapiError> {
        #[expect(
            unsafe_code,
            reason = "IMMDeviceEnumerator::GetDefaultAudioEndpoint is a raw COM call"
        )]
        // SAFETY: `self.enumerator` is a live COM interface on this apartment.
        let device = unsafe {
            self.enumerator
                .GetDefaultAudioEndpoint(direction.to_data_flow(), eConsole)
        }?;
        Ok(Device { device, direction })
    }

    pub(crate) fn device_by_id(&self, device_id: &str) -> Result<Device, WasapiError> {
        let wide = HSTRING::from(device_id);
        #[expect(
            unsafe_code,
            reason = "IMMDeviceEnumerator::GetDevice is a raw COM call"
        )]
        // SAFETY: `self.enumerator` is a live COM interface and `wide` outlives the call.
        let device = unsafe { self.enumerator.GetDevice(&wide) }?;
        let endpoint: IMMEndpoint = device.cast()?;
        #[expect(unsafe_code, reason = "IMMEndpoint::GetDataFlow is a raw COM call")]
        // SAFETY: `endpoint` is a live interface queried from `device`.
        let flow = unsafe { endpoint.GetDataFlow() }?;
        let direction = Direction::from_data_flow(flow)?;
        Ok(Device { device, direction })
    }

    pub(crate) fn active_devices(&self, direction: Direction) -> Result<Vec<Device>, WasapiError> {
        #[expect(
            unsafe_code,
            reason = "IMMDeviceEnumerator::EnumAudioEndpoints is a raw COM call"
        )]
        // SAFETY: `self.enumerator` is a live COM interface.
        let collection = unsafe {
            self.enumerator
                .EnumAudioEndpoints(direction.to_data_flow(), DEVICE_STATE_ACTIVE)
        }?;
        #[expect(
            unsafe_code,
            reason = "IMMDeviceCollection::GetCount is a raw COM call"
        )]
        // SAFETY: `collection` is a live COM collection returned by `EnumAudioEndpoints`.
        let count = unsafe { collection.GetCount() }?;
        let mut devices = Vec::with_capacity(count as usize);
        for index in 0..count {
            #[expect(unsafe_code, reason = "IMMDeviceCollection::Item is a raw COM call")]
            // SAFETY: `index < count` and `collection` is a live COM collection.
            let device = unsafe { collection.Item(index) }?;
            devices.push(Device { device, direction });
        }
        Ok(devices)
    }
}

pub(crate) struct Device {
    device: IMMDevice,
    direction: Direction,
}

impl Device {
    pub(crate) fn id(&self) -> Result<String, WasapiError> {
        #[expect(unsafe_code, reason = "IMMDevice::GetId is a raw COM call")]
        // SAFETY: `self.device` is a live COM interface; the returned string is freed by `take_pwstr`.
        let raw = unsafe { self.device.GetId() }?;
        take_pwstr(raw)
    }

    pub(crate) fn friendly_name(&self) -> Result<String, WasapiError> {
        #[expect(unsafe_code, reason = "IMMDevice::OpenPropertyStore is a raw COM call")]
        // SAFETY: `self.device` is a live COM interface opened read-only.
        let store = unsafe { self.device.OpenPropertyStore(STGM_READ) }?;
        #[expect(unsafe_code, reason = "IPropertyStore::GetValue is a raw COM call")]
        // SAFETY: `store` is a live property store and `PKEY_Device_FriendlyName` is a static key;
        // the returned `PROPVARIANT` calls `PropVariantClear` on `Drop`.
        let prop = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }?;
        let bstr = BSTR::try_from(&prop)?;
        Ok(String::try_from(&bstr)?)
    }

    pub(crate) fn audio_client(&self) -> Result<AudioClient, WasapiError> {
        #[expect(unsafe_code, reason = "IMMDevice::Activate is a raw COM call")]
        // SAFETY: `self.device` is a live COM interface activating `IAudioClient` with no extra params.
        let client: IAudioClient = unsafe { self.device.Activate(CLSCTX_ALL, None) }?;
        Ok(AudioClient {
            client,
            direction: self.direction,
            initialized: false,
            bytes_per_frame: 0,
        })
    }
}

mod activation_handler {
    #![expect(
        unsafe_code,
        reason = "windows::core::implement expands to sibling items containing COM vtable and IUnknown glue"
    )]

    use std::sync::{Arc, Condvar, Mutex, PoisonError};

    use windows::Win32::Media::Audio::{
        IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
        IActivateAudioInterfaceCompletionHandler_Impl,
    };
    use windows::core::{Ref, implement};

    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct ActivationHandler(Arc<(Mutex<bool>, Condvar)>);

    impl IActivateAudioInterfaceCompletionHandler_Impl for ActivationHandler_Impl {
        fn ActivateCompleted(
            &self,
            _activateoperation: Ref<IActivateAudioInterfaceAsyncOperation>,
        ) -> windows::core::Result<()> {
            let (lock, cvar) = &*self.0;
            let mut completed = lock.lock().unwrap_or_else(PoisonError::into_inner);
            *completed = true;
            drop(completed);
            cvar.notify_one();
            Ok(())
        }
    }

    pub(super) fn into_interface(
        state: Arc<(Mutex<bool>, Condvar)>,
    ) -> IActivateAudioInterfaceCompletionHandler {
        ActivationHandler(state).into()
    }
}

pub(crate) struct AudioClient {
    client: IAudioClient,
    direction: Direction,
    initialized: bool,
    bytes_per_frame: usize,
}

impl AudioClient {
    pub(crate) fn new_application_loopback(
        process_id: u32,
        include_tree: bool,
    ) -> Result<Self, WasapiError> {
        let params = build_process_loopback_params(process_id, include_tree);
        // `PROPVARIANT` calls `PropVariantClear` on drop, which would try to `CoTaskMemFree`
        // our stack-allocated `params` pointer; `ManuallyDrop` keeps the borrowed blob safe.
        let activation_prop = ManuallyDrop::new(PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                    vt: VT_BLOB,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: PROPVARIANT_0_0_0 {
                        blob: BLOB {
                            cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                            pBlobData: ptr::from_ref(&params).cast_mut().cast::<u8>(),
                        },
                    },
                }),
            },
        });

        let state = Arc::new((Mutex::new(false), Condvar::new()));
        let callback: IActivateAudioInterfaceCompletionHandler =
            activation_handler::into_interface(Arc::clone(&state));

        #[expect(
            unsafe_code,
            reason = "ActivateAudioInterfaceAsync has no safe wrapper in the windows crate"
        )]
        // SAFETY: `activation_prop` and `params` remain pinned on the stack until after the
        // completion handler signals and `GetActivateResult` finishes below.
        let operation = unsafe {
            ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&*activation_prop),
                &callback,
            )
        }?;

        let (lock, cvar) = &*state;
        let mut completed = lock.lock().unwrap_or_else(PoisonError::into_inner);
        while !*completed {
            completed = cvar.wait(completed).unwrap_or_else(PoisonError::into_inner);
        }
        drop(completed);

        let mut activate_hr = HRESULT::default();
        let mut activated: Option<IUnknown> = None;
        #[expect(
            unsafe_code,
            reason = "IActivateAudioInterfaceAsyncOperation::GetActivateResult is a raw COM call"
        )]
        // SAFETY: `operation` has completed and both out pointers are live locals.
        unsafe { operation.GetActivateResult(&mut activate_hr, &mut activated) }?;

        // Keep stack activation structs live past `GetActivateResult`.
        let _ = (&activation_prop, &params);

        activate_hr.ok()?;
        let unknown = activated.ok_or(WasapiError::MissingActivatedInterface)?;
        let client: IAudioClient = unknown.cast()?;
        Ok(Self {
            client,
            direction: Direction::Render,
            initialized: false,
            bytes_per_frame: 0,
        })
    }

    pub(crate) fn mix_format(&self) -> Result<WaveFormat, WasapiError> {
        #[expect(unsafe_code, reason = "IAudioClient::GetMixFormat is a raw COM call")]
        // SAFETY: `self.client` is a live COM interface; the returned format is freed by `_guard`.
        let ptr = unsafe { self.client.GetMixFormat() }?;
        let _guard = CoTaskMemGuard(ptr.cast());
        if ptr.is_null() {
            return Err(WasapiError::UnsupportedFormat);
        }
        #[expect(
            unsafe_code,
            reason = "IAudioClient::GetMixFormat returns a COM-allocated WAVEFORMATEX header"
        )]
        // SAFETY: `ptr` is non-null and valid for reading `WAVEFORMATEX` until `_guard` drops.
        let header = unsafe { ptr::read_unaligned(ptr) };
        let total_size = size_of::<WAVEFORMATEX>() + usize::from(header.cbSize);
        #[expect(
            unsafe_code,
            reason = "IAudioClient::GetMixFormat allocates size_of::<WAVEFORMATEX>() + cbSize bytes"
        )]
        // SAFETY: WASAPI allocates `size_of::<WAVEFORMATEX>() + cbSize` readable bytes at `ptr`.
        let bytes = unsafe { slice::from_raw_parts(ptr.cast::<u8>(), total_size) };
        parse_waveformatex_bytes(bytes)
    }

    pub(crate) fn initialize(
        &mut self,
        format: &WaveFormat,
        direction: Direction,
        mode: StreamMode,
    ) -> Result<(), WasapiError> {
        let (flags, buffer_duration_hns) = compute_stream_flags(self.direction, direction, mode)?;
        #[expect(unsafe_code, reason = "IAudioClient::Initialize is a raw COM call")]
        // SAFETY: `self.client` is a live COM interface and `format` points to a valid
        // `WAVEFORMATEXTENSIBLE` whose `Format` header has `cbSize = 22`.
        unsafe {
            self.client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                buffer_duration_hns,
                0,
                format.as_waveformatex_ptr(),
                None,
            )
        }?;
        self.direction = direction;
        self.initialized = true;
        self.bytes_per_frame = format.block_align();
        Ok(())
    }

    pub(crate) fn set_event_handle(&self) -> Result<EventHandle, WasapiError> {
        #[expect(
            unsafe_code,
            reason = "CreateEventW has no safe wrapper in the windows crate"
        )]
        // SAFETY: creates an unnamed auto-reset event handle owned and closed by `EventHandle`.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }?;
        let event = EventHandle(handle);
        #[expect(unsafe_code, reason = "IAudioClient::SetEventHandle is a raw COM call")]
        // SAFETY: `self.client` is a live COM interface and `event.0` is a valid event handle.
        unsafe { self.client.SetEventHandle(event.0) }?;
        Ok(event)
    }

    pub(crate) fn available_frames(&self) -> Result<u32, WasapiError> {
        if !self.initialized {
            return Err(WasapiError::ClientNotInitialized);
        }
        #[expect(
            unsafe_code,
            reason = "IAudioClient::GetCurrentPadding and GetBufferSize are raw COM calls"
        )]
        // SAFETY: `self.client` is an initialized live COM interface.
        let (padding, buffer_size) = unsafe {
            (
                self.client.GetCurrentPadding()?,
                self.client.GetBufferSize()?,
            )
        };
        Ok(buffer_size.saturating_sub(padding))
    }

    pub(crate) fn start(&self) -> Result<(), WasapiError> {
        #[expect(unsafe_code, reason = "IAudioClient::Start is a raw COM call")]
        // SAFETY: `self.client` is a live COM interface.
        unsafe { self.client.Start() }?;
        Ok(())
    }

    pub(crate) fn stop(&self) -> Result<(), WasapiError> {
        #[expect(unsafe_code, reason = "IAudioClient::Stop is a raw COM call")]
        // SAFETY: `self.client` is a live COM interface.
        unsafe { self.client.Stop() }?;
        Ok(())
    }

    pub(crate) fn render_client(&self) -> Result<AudioRenderClient, WasapiError> {
        if !self.initialized {
            return Err(WasapiError::ClientNotInitialized);
        }
        #[expect(unsafe_code, reason = "IAudioClient::GetService is a raw COM call")]
        // SAFETY: `self.client` is an initialized live COM interface.
        let client: IAudioRenderClient = unsafe { self.client.GetService() }?;
        Ok(AudioRenderClient {
            client,
            bytes_per_frame: self.bytes_per_frame,
        })
    }

    pub(crate) fn capture_client(&self) -> Result<AudioCaptureClient, WasapiError> {
        if !self.initialized {
            return Err(WasapiError::ClientNotInitialized);
        }
        #[expect(unsafe_code, reason = "IAudioClient::GetService is a raw COM call")]
        // SAFETY: `self.client` is an initialized live COM interface.
        let client: IAudioCaptureClient = unsafe { self.client.GetService() }?;
        Ok(AudioCaptureClient {
            client,
            bytes_per_frame: self.bytes_per_frame,
        })
    }
}

pub(crate) struct AudioRenderClient {
    client: IAudioRenderClient,
    bytes_per_frame: usize,
}

impl AudioRenderClient {
    pub(crate) fn write_bytes(&self, data: &[u8]) -> Result<(), WasapiError> {
        let frames = validate_write_frames(data.len(), self.bytes_per_frame)?;
        if frames == 0 {
            return Ok(());
        }
        #[expect(
            unsafe_code,
            reason = "IAudioRenderClient::GetBuffer is a raw COM call"
        )]
        // SAFETY: `self.client` is a live COM interface; `frames` fits in the buffer space queried by caller.
        let ptr = unsafe { self.client.GetBuffer(frames) }?;
        if ptr.is_null() {
            #[expect(
                unsafe_code,
                reason = "IAudioRenderClient::ReleaseBuffer balances GetBuffer"
            )]
            // SAFETY: balances `GetBuffer` with 0 written frames on unexpected null pointer.
            let _ = unsafe { self.client.ReleaseBuffer(0, 0) };
            return Err(WasapiError::NullBuffer);
        }
        #[expect(
            unsafe_code,
            reason = "writing PCM bytes into the buffer returned by IAudioRenderClient::GetBuffer"
        )]
        // SAFETY: `GetBuffer(frames)` guarantees `frames * bytes_per_frame == data.len()` writable bytes
        // until `ReleaseBuffer` is called immediately below.
        unsafe {
            slice::from_raw_parts_mut(ptr, data.len()).copy_from_slice(data);
        }
        #[expect(
            unsafe_code,
            reason = "IAudioRenderClient::ReleaseBuffer is a raw COM call"
        )]
        // SAFETY: balances the matching `GetBuffer(frames)` call above.
        unsafe { self.client.ReleaseBuffer(frames, 0) }?;
        Ok(())
    }
}

pub(crate) struct AudioCaptureClient {
    client: IAudioCaptureClient,
    bytes_per_frame: usize,
}

impl AudioCaptureClient {
    pub(crate) fn next_packet_frames(&self) -> Result<u32, WasapiError> {
        #[expect(
            unsafe_code,
            reason = "IAudioCaptureClient::GetNextPacketSize is a raw COM call"
        )]
        // SAFETY: `self.client` is a live COM interface.
        let frames = unsafe { self.client.GetNextPacketSize() }?;
        Ok(frames)
    }

    pub(crate) fn read_to_deque(&self, out: &mut VecDeque<u8>) -> Result<u32, WasapiError> {
        let mut ptr = ptr::null_mut();
        let mut frames = 0u32;
        let mut flags = 0u32;
        #[expect(
            unsafe_code,
            reason = "IAudioCaptureClient::GetBuffer is a raw COM call"
        )]
        // SAFETY: `self.client` is a live COM interface and out pointers are live locals.
        unsafe {
            self.client
                .GetBuffer(&mut ptr, &mut frames, &mut flags, None, None)
        }?;
        if frames == 0 {
            return Ok(0);
        }
        let byte_len = frames as usize * self.bytes_per_frame;
        let old_len = out.len();
        let silent = (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
        if silent || ptr.is_null() {
            out.resize(old_len + byte_len, 0);
        } else {
            #[expect(
                unsafe_code,
                reason = "reading captured audio bytes from IAudioCaptureClient::GetBuffer"
            )]
            // SAFETY: `GetBuffer` returned a non-null pointer valid for `frames * bytes_per_frame`
            // readable bytes until `ReleaseBuffer` is called below.
            let slice = unsafe { slice::from_raw_parts(ptr, byte_len) };
            out.extend(slice);
        }
        #[expect(
            unsafe_code,
            reason = "IAudioCaptureClient::ReleaseBuffer is a raw COM call"
        )]
        // SAFETY: balances the matching `GetBuffer` call above.
        if let Err(err) = unsafe { self.client.ReleaseBuffer(frames) } {
            out.truncate(old_len);
            return Err(err.into());
        }
        Ok(frames)
    }
}

pub(crate) struct EventHandle(HANDLE);

impl EventHandle {
    pub(crate) fn wait(&self, timeout_ms: u32) -> Result<(), WasapiError> {
        #[expect(
            unsafe_code,
            reason = "WaitForSingleObject has no safe wrapper in the windows crate"
        )]
        // SAFETY: `self.0` is a valid event handle owned by `self`.
        let status = unsafe { WaitForSingleObject(self.0, timeout_ms) };
        if status == WAIT_OBJECT_0 {
            Ok(())
        } else {
            Err(WasapiError::EventTimeout)
        }
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        #[expect(
            unsafe_code,
            reason = "CloseHandle has no safe wrapper in the windows crate"
        )]
        // SAFETY: `self.0` was created by `CreateEventW` and is closed exactly once here.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_format_builds_expected_extensible_descriptors() {
        let stereo = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2);
        assert_eq!(
            { stereo.wave_fmt.Format.wFormatTag },
            WAVE_FORMAT_EXTENSIBLE as u16
        );
        assert_eq!({ stereo.wave_fmt.Format.cbSize }, 22);
        assert_eq!(stereo.channels(), 2);
        assert_eq!(stereo.sample_rate(), 48_000);
        assert_eq!(stereo.bits_per_sample(), 32);
        assert_eq!(stereo.block_align(), 8);
        assert_eq!({ stereo.wave_fmt.Format.nAvgBytesPerSec }, 384_000);
        assert_eq!({ stereo.wave_fmt.dwChannelMask }, 0b11);
        assert_eq!(stereo.subformat().unwrap(), SampleType::Float);
        assert!(stereo.is_float32());

        let mono = WaveFormat::new(32, 32, SampleType::Float, 48_000, 1);
        assert_eq!(mono.block_align(), 4);
        assert_eq!({ mono.wave_fmt.Format.nAvgBytesPerSec }, 192_000);
        assert_eq!({ mono.wave_fmt.dwChannelMask }, 0b1);

        let pcm16 = WaveFormat::new(16, 16, SampleType::Int, 44_100, 2);
        assert_eq!(pcm16.block_align(), 4);
        assert_eq!(pcm16.subformat().unwrap(), SampleType::Int);
        assert!(!pcm16.is_float32());

        assert_eq!(default_channel_mask(0), 0);
        assert_eq!(default_channel_mask(18), (1 << 18) - 1);
        assert_eq!(default_channel_mask(19), 0);
    }

    #[test]
    fn parse_waveformatex_handles_pcm_float_extensible_and_rejects_invalid() {
        let pcm = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_PCM as u16,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 192_000,
            nBlockAlign: 4,
            wBitsPerSample: 16,
            cbSize: 0,
        };
        let parsed = WaveFormat::from_waveformatex(pcm).unwrap();
        assert_eq!(parsed.sample_rate(), 48_000);
        assert_eq!(parsed.channels(), 2);
        assert_eq!(parsed.bits_per_sample(), 16);
        assert_eq!(parsed.subformat().unwrap(), SampleType::Int);

        let float = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 384_000,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        let parsed_float = WaveFormat::from_waveformatex(float).unwrap();
        assert!(parsed_float.is_float32());

        let zero_channels = WAVEFORMATEX {
            nChannels: 0,
            ..pcm
        };
        assert!(matches!(
            WaveFormat::from_waveformatex(zero_channels),
            Err(WasapiError::UnsupportedFormat)
        ));

        let unknown_tag = WAVEFORMATEX {
            wFormatTag: 99,
            ..pcm
        };
        assert!(matches!(
            WaveFormat::from_waveformatex(unknown_tag),
            Err(WasapiError::UnsupportedFormat)
        ));

        let ext = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2);
        #[expect(
            unsafe_code,
            reason = "test inspects raw byte representation of packed WAVEFORMATEXTENSIBLE"
        )]
        // SAFETY: `ext.wave_fmt` is an initialized POD struct with no padding bytes (`packed(1)`).
        let raw_ext = unsafe {
            slice::from_raw_parts(
                ptr::from_ref(&ext.wave_fmt).cast::<u8>(),
                size_of::<WAVEFORMATEXTENSIBLE>(),
            )
        };
        let roundtrip = parse_waveformatex_bytes(raw_ext).unwrap();
        assert!(roundtrip.is_float32());
        assert_eq!(roundtrip.sample_rate(), 48_000);
        assert_eq!(roundtrip.channels(), 2);

        // Truncated extensible header must fail rather than read past buffer.
        assert!(matches!(
            parse_waveformatex_bytes(&raw_ext[..size_of::<WAVEFORMATEX>()]),
            Err(WasapiError::UnsupportedFormat)
        ));
        assert!(matches!(
            parse_waveformatex_bytes(&[0u8; 4]),
            Err(WasapiError::UnsupportedFormat)
        ));
    }

    #[test]
    fn compute_stream_flags_matches_shared_render_capture_and_loopback() {
        let autoconvert =
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

        assert_eq!(
            compute_stream_flags(
                Direction::Render,
                Direction::Render,
                StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: 600_000,
                },
            )
            .unwrap(),
            (autoconvert | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 600_000)
        );

        assert_eq!(
            compute_stream_flags(
                Direction::Capture,
                Direction::Capture,
                StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: 1_000_000,
                },
            )
            .unwrap(),
            (autoconvert | AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 1_000_000)
        );

        assert_eq!(
            compute_stream_flags(
                Direction::Render,
                Direction::Capture,
                StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: 0,
                },
            )
            .unwrap(),
            (
                AUDCLNT_STREAMFLAGS_LOOPBACK | autoconvert | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                0
            )
        );

        assert_eq!(
            compute_stream_flags(
                Direction::Render,
                Direction::Capture,
                StreamMode::PollingShared {
                    autoconvert: true,
                    buffer_duration_hns: 2_000_000,
                },
            )
            .unwrap(),
            (AUDCLNT_STREAMFLAGS_LOOPBACK | autoconvert, 2_000_000)
        );

        assert_eq!(
            compute_stream_flags(
                Direction::Render,
                Direction::Render,
                StreamMode::PollingShared {
                    autoconvert: false,
                    buffer_duration_hns: 1_000_000,
                },
            )
            .unwrap(),
            (0, 1_000_000)
        );

        assert!(matches!(
            compute_stream_flags(
                Direction::Capture,
                Direction::Render,
                StreamMode::EventsShared {
                    autoconvert: true,
                    buffer_duration_hns: 0,
                },
            ),
            Err(WasapiError::RenderToCaptureDevice)
        ));
    }

    #[test]
    fn process_loopback_params_switch_between_include_and_exclude_tree() {
        let include = build_process_loopback_params(4242, true);
        assert_eq!(
            include.ActivationType,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
        );
        #[expect(
            unsafe_code,
            reason = "test reads the ProcessLoopbackParams field of the activation union"
        )]
        // SAFETY: `include` was constructed with `ProcessLoopbackParams`.
        let include_params = unsafe { include.Anonymous.ProcessLoopbackParams };
        assert_eq!(include_params.TargetProcessId, 4242);
        assert_eq!(
            include_params.ProcessLoopbackMode,
            PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
        );

        let exclude = build_process_loopback_params(99, false);
        assert_eq!(
            exclude.ActivationType,
            AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK
        );
        #[expect(
            unsafe_code,
            reason = "test reads the ProcessLoopbackParams field of the activation union"
        )]
        // SAFETY: `exclude` was constructed with `ProcessLoopbackParams`.
        let exclude_params = unsafe { exclude.Anonymous.ProcessLoopbackParams };
        assert_eq!(exclude_params.TargetProcessId, 99);
        assert_eq!(
            exclude_params.ProcessLoopbackMode,
            PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
        );
    }

    #[test]
    fn validate_write_frames_checks_alignment_and_zero_frame_size() {
        assert_eq!(validate_write_frames(0, 8).unwrap(), 0);
        assert_eq!(validate_write_frames(32, 8).unwrap(), 4);
        assert!(matches!(
            validate_write_frames(30, 8),
            Err(WasapiError::DataLengthMismatch {
                received: 30,
                frame_bytes: 8
            })
        ));
        assert!(matches!(
            validate_write_frames(8, 0),
            Err(WasapiError::DataLengthMismatch {
                received: 8,
                frame_bytes: 0
            })
        ));
    }

    #[test]
    fn activation_handler_signals_completion_is_agile_and_releases_state() {
        let state = Arc::new((Mutex::new(false), Condvar::new()));
        let handler = activation_handler::into_interface(Arc::clone(&state));
        assert_eq!(Arc::strong_count(&state), 2);

        let agile: windows::Win32::System::Com::IAgileObject = handler.cast().unwrap();
        drop(agile);

        #[expect(
            unsafe_code,
            reason = "test invokes IActivateAudioInterfaceCompletionHandler::ActivateCompleted directly"
        )]
        // SAFETY: `handler` is a live COM object whose `ActivateCompleted` ignores the operation handle.
        unsafe {
            handler
                .ActivateCompleted(
                    None::<&windows::Win32::Media::Audio::IActivateAudioInterfaceAsyncOperation>,
                )
                .unwrap();
        }
        assert!(*state.0.lock().unwrap());

        drop(handler);
        assert_eq!(Arc::strong_count(&state), 1);
    }
}
