//! Safe Rust wrapper monitoring Windows foreground window changes for elevated processes.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_USER,
};
use windows::core::PWSTR;

const OBJID_WINDOW: i32 = 0;

/// Event emitted when the foreground window belongs to an elevated process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElevatedProcessEvent {
    pub pid: u32,
    pub exe_name: String,
}

struct HookContext {
    tx: Sender<ElevatedProcessEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    self_pid: u32,
}

thread_local! {
    static HOOK_CONTEXT: RefCell<Option<HookContext>> = const { RefCell::new(None) };
}

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    #[expect(
        unsafe_code,
        reason = "closes Win32 process or token handles on scope exit"
    )]
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: self.0 is an owned handle acquired from OpenProcess or OpenProcessToken.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct WinEventHookGuard(HWINEVENTHOOK);

impl Drop for WinEventHookGuard {
    #[expect(
        unsafe_code,
        reason = "unhooks WinEvent foreground listener on watcher shutdown"
    )]
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            // SAFETY: self.0 was registered by SetWinEventHook on the current thread and is still active.
            let _ = unsafe { UnhookWinEvent(self.0) };
        }
    }
}

/// Returns whether the current Zenha process is running with elevated privileges.
#[expect(
    unsafe_code,
    reason = "queries the current process token for TokenElevation"
)]
pub fn current_process_is_elevated() -> bool {
    let mut token = HANDLE::default();
    // SAFETY: GetCurrentProcess returns a pseudo-handle valid for the calling process and must not be closed.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: process is valid and token points to initialized stack storage for the output handle.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let _token_guard = HandleGuard(token);
    is_token_elevated(token)
}

/// Safe handle to a dedicated Win32 thread watching foreground changes for elevated processes.
pub struct ForegroundWatcher {
    thread_id: u32,
    events: Receiver<ElevatedProcessEvent>,
    thread: Option<JoinHandle<()>>,
}

impl ForegroundWatcher {
    /// Spawns the background message-loop thread and starts listening for elevated foreground windows.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<u32, String>>(1);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let self_pid = std::process::id();

        let thread = thread::Builder::new()
            .name("zenha-foreground-watch".into())
            .spawn(move || {
                run_foreground_thread(tx, wake, self_pid, ready_tx);
            })
            .map_err(|e| format!("failed to spawn foreground watcher thread: {e}"))?;

        let thread_id = ready_rx
            .recv()
            .map_err(|e| format!("foreground watcher thread exited during startup: {e}"))??;

        Ok(Self {
            thread_id,
            events: rx,
            thread: Some(thread),
        })
    }

    /// Drains all elevated foreground events queued since the last call.
    pub fn drain_events(&self) -> Vec<ElevatedProcessEvent> {
        self.events.try_iter().collect()
    }
}

impl Drop for ForegroundWatcher {
    #[expect(
        unsafe_code,
        reason = "posts WM_QUIT to exit the foreground watcher message loop"
    )]
    fn drop(&mut self) {
        // SAFETY: self.thread_id refers to the watcher thread whose message queue was created before ready_tx sent.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[expect(
    unsafe_code,
    reason = "installs SetWinEventHook and runs a Win32 message loop for foreground events"
)]
fn run_foreground_thread(
    tx: Sender<ElevatedProcessEvent>,
    wake: Arc<dyn Fn() + Send + Sync>,
    self_pid: u32,
    ready_tx: SyncSender<Result<u32, String>>,
) {
    let mut msg = MSG::default();
    // SAFETY: PeekMessageW with PM_NOREMOVE ensures the thread message queue exists before PostThreadMessageW.
    let _ = unsafe { PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE) };

    // SAFETY: out-of-context WinEvent hook delivers EVENT_SYSTEM_FOREGROUND on this thread's message loop.
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(foreground_hook_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_invalid() {
        let _ = ready_tx.send(Err("SetWinEventHook returned null handle".into()));
        return;
    }
    let _hook_guard = WinEventHookGuard(hook);

    // SAFETY: GetCurrentThreadId has no invariants beyond returning the OS thread identifier.
    let thread_id = unsafe { GetCurrentThreadId() };
    HOOK_CONTEXT.with(|slot| {
        *slot.borrow_mut() = Some(HookContext { tx, wake, self_pid });
    });

    if ready_tx.send(Ok(thread_id)).is_err() {
        HOOK_CONTEXT.with(|slot| {
            *slot.borrow_mut() = None;
        });
        return;
    }

    // SAFETY: GetForegroundWindow has no preconditions and returns a possibly-null HWND.
    let initial_hwnd = unsafe { GetForegroundWindow() };
    maybe_emit_elevated_hwnd(initial_hwnd);

    // SAFETY: standard Win32 message loop dispatching out-of-context WinEvent callbacks.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        // SAFETY: msg was populated by GetMessageW.
        let _ = unsafe { TranslateMessage(&msg) };
        // SAFETY: msg was populated by GetMessageW.
        let _ = unsafe { DispatchMessageW(&msg) };
    }

    HOOK_CONTEXT.with(|slot| {
        *slot.borrow_mut() = None;
    });
}

#[expect(
    unsafe_code,
    reason = "WinEvent callback signature requires unsafe extern \"system\" fn"
)]
unsafe extern "system" fn foreground_hook_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if event != EVENT_SYSTEM_FOREGROUND || id_object != OBJID_WINDOW {
        return;
    }
    maybe_emit_elevated_hwnd(hwnd);
}

fn maybe_emit_elevated_hwnd(hwnd: HWND) {
    let self_pid =
        HOOK_CONTEXT.with(|slot| slot.borrow().as_ref().map(|ctx| ctx.self_pid).unwrap_or(0));
    if self_pid == 0 {
        return;
    }
    let Some(event) = inspect_elevated_window(hwnd, self_pid) else {
        return;
    };
    let wake = HOOK_CONTEXT.with(|slot| {
        let borrow = slot.borrow();
        let ctx = borrow.as_ref()?;
        if ctx.tx.send(event).is_ok() {
            Some(Arc::clone(&ctx.wake))
        } else {
            None
        }
    });
    if let Some(wake) = wake {
        wake();
    }
}

#[expect(
    unsafe_code,
    reason = "queries process ID, elevation token and image name for a foreground HWND"
)]
fn inspect_elevated_window(hwnd: HWND, self_pid: u32) -> Option<ElevatedProcessEvent> {
    if hwnd.is_invalid() {
        return None;
    }
    let mut pid = 0_u32;
    // SAFETY: hwnd was checked non-null and pid points to stack-allocated storage.
    let _ = unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if pid == 0 || pid == self_pid {
        return None;
    }

    // SAFETY: OpenProcess with PROCESS_QUERY_LIMITED_INFORMATION succeeds across medium->high UIPI boundaries.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _process_guard = HandleGuard(process);

    let mut token = HANDLE::default();
    // SAFETY: process is an open handle from OpenProcess and token points to initialized stack storage.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let _token_guard = HandleGuard(token);

    if !is_token_elevated(token) {
        return None;
    }

    let exe_path = query_process_image_path(process)?;
    let exe_name = exe_stem_from_path(&exe_path);
    if exe_name.is_empty() {
        return None;
    }

    Some(ElevatedProcessEvent { pid, exe_name })
}

#[expect(
    unsafe_code,
    reason = "reads TokenElevation from an open Win32 token handle"
)]
fn is_token_elevated(token: HANDLE) -> bool {
    let Ok(info_len) = u32::try_from(size_of::<TOKEN_ELEVATION>()) else {
        return false;
    };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0_u32;
    // SAFETY: elevation holds info_len initialized bytes and returned receives the byte count written.
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast::<c_void>()),
            info_len,
            &mut returned,
        )
    };
    ok.is_ok() && elevation.TokenIsElevated != 0
}

#[expect(
    unsafe_code,
    reason = "queries full executable path from an open Win32 process handle"
)]
fn query_process_image_path(process: HANDLE) -> Option<String> {
    let mut buf = [0_u16; 1024];
    let mut len = u32::try_from(buf.len()).ok()?;
    // SAFETY: buf has len UTF-16 code units available and len receives the written code-unit count excluding NUL.
    unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    let written = usize::try_from(len).ok()?;
    let slice = buf.get(..written)?;
    Some(String::from_utf16_lossy(slice))
}

fn exe_stem_from_path(path: &str) -> String {
    let trimmed = path.trim();
    let file_name = trimmed.rsplit(['\\', '/']).next().unwrap_or(trimmed).trim();
    if file_name.is_empty() {
        return String::new();
    }
    if let Some(prefix_len) = file_name.len().checked_sub(4)
        && let Some(suffix) = file_name.get(prefix_len..)
        && suffix.eq_ignore_ascii_case(".exe")
    {
        return file_name.get(..prefix_len).unwrap_or(file_name).to_owned();
    }
    file_name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::{ForegroundWatcher, current_process_is_elevated, exe_stem_from_path};

    #[test]
    fn exe_stem_strips_directory_and_exe_suffix_case_insensitively() {
        assert_eq!(
            exe_stem_from_path(
                r"C:\Program Files (x86)\Steam\steamapps\common\Counter-Strike Global Offensive\game\bin\win64\cs2.exe"
            ),
            "cs2"
        );
        assert_eq!(exe_stem_from_path(r"C:\Tools\Game.EXE"), "Game");
        assert_eq!(exe_stem_from_path("gcac.Exe"), "gcac");
        assert_eq!(exe_stem_from_path("/usr/bin/my.game"), "my.game");
        assert_eq!(exe_stem_from_path("cs2.beta.exe"), "cs2.beta");
        assert_eq!(exe_stem_from_path(""), "");
        assert_eq!(exe_stem_from_path(r"C:\only\dir\"), "");
    }

    #[test]
    fn current_process_is_elevated_does_not_panic() {
        let _ = current_process_is_elevated();
    }

    #[test]
    fn foreground_watcher_starts_drains_and_shuts_down_cleanly() {
        let watcher = ForegroundWatcher::new(|| {}).expect("foreground watcher starts");
        let _ = watcher.drain_events();
        drop(watcher);
    }
}
