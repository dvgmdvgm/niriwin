//! One named mutex. Two live NiriWins are a guaranteed fight over placement, and the
//! same mutex is what tells the watchdog that a successor is already running
//! (issue 11).

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;

/// Per-session, not machine-wide: two users may each run their own NiriWin.
const NAME: windows::core::PCWSTR = w!("Local\\NiriWin-SingleInstance");

/// Holds the mutex for as long as it lives.
pub struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// `None` when another instance already holds it.
pub fn acquire() -> Option<InstanceGuard> {
    unsafe {
        let handle = CreateMutexW(None, true, NAME).ok()?;
        if windows::Win32::Foundation::GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return None;
        }
        Some(InstanceGuard(handle))
    }
}

/// Is an instance running right now? The watchdog asks this before rescuing.
pub fn taken() -> bool {
    acquire().is_none()
}
