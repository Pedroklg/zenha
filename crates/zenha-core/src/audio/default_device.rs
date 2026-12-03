//! Windows default device ids ("console" role), in the format the WebRTC ADM lists them.
//!
//! Without an explicit choice, WebRTC uses the *communications* default, which may be a different device.

use std::thread;

use crate::audio::wasapi_sys::{ComGuard, Device, DeviceEnumerator, Direction, WasapiError};

/// Opens the chosen device, or the Windows default when it is `None` or no longer exists
/// (a saved device that was removed would otherwise fail on every retry).
pub(crate) fn device_or_default(
    enumerator: &DeviceEnumerator,
    device_id: Option<&str>,
    direction: Direction,
) -> Result<Device, WasapiError> {
    if let Some(id) = device_id {
        match enumerator.device_by_id(id) {
            Ok(device) => return Ok(device),
            Err(err) => {
                tracing::warn!(%err, device_id = id, "saved audio device not found, using the windows default");
            }
        }
    }
    enumerator.default_device(direction)
}

pub(crate) fn default_input_id() -> Option<String> {
    default_id(false)
}

pub(crate) fn default_output_id() -> Option<String> {
    default_id(true)
}

/// COM is initialised on a fresh thread so no apartment state leaks into the caller.
fn default_id(render: bool) -> Option<String> {
    thread::spawn(move || {
        let _com = ComGuard::enter_mta().ok()?;
        let direction = if render {
            Direction::Render
        } else {
            Direction::Capture
        };
        DeviceEnumerator::new()
            .and_then(|enumerator| enumerator.default_device(direction))
            .and_then(|device| device.id())
            .ok()
    })
    .join()
    .ok()
    .flatten()
}
