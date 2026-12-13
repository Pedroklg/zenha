//! Safe wrapper to hand the process's idle physical memory back to Windows.

use windows::Win32::System::Memory::{
    SETPROCESSWORKINGSETSIZEEX_FLAGS, SetProcessWorkingSetSizeEx,
};
use windows::Win32::System::Threading::GetCurrentProcess;

/// Trims the working set of the current process; pages are faulted back in on demand.
#[expect(
    unsafe_code,
    reason = "asks Windows to trim the working set of the current process"
)]
pub fn trim_working_set() -> Result<(), String> {
    // SAFETY: GetCurrentProcess returns a pseudo-handle valid for the calling process and must not be closed.
    let process = unsafe { GetCurrentProcess() };
    // SAFETY: process is a valid pseudo-handle; (usize::MAX, usize::MAX) is the documented request to empty the working set.
    unsafe {
        SetProcessWorkingSetSizeEx(
            process,
            usize::MAX,
            usize::MAX,
            SETPROCESSWORKINGSETSIZEEX_FLAGS::default(),
        )
    }
    .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trimming_the_working_set_of_the_test_process_succeeds() {
        assert_eq!(trim_working_set(), Ok(()));
    }
}
