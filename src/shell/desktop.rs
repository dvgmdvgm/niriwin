//! Which native (Windows) virtual desktop we are on.
//!
//! The shell's own desktops are not ours to enumerate, create or switch: the public
//! API cannot do any of it, and `IVirtualDesktopManagerInternal` changes its IID
//! between builds (issue 04). So this module answers one question, and the model
//! decides what it means: **is the desktop we started on the one on screen now?**
//!
//! The answer is read off a **marker window of our own**, and the mechanism is the very
//! one issue 14 measured: a window on a foreign native desktop is cloaked
//! (`DWM_CLOAKED_SHELL`), our own overlays included. So "are we at home" is one
//! `DWMWA_CLOAKED` read on a window we own - about 1 us on the capture machine, cheap
//! enough to ask before every single event, which is what it takes to notice the switch
//! *before* the shell's cloak events for the real windows are processed.
//!
//! The marker's recipe is not decorative - each part was measured here:
//!
//! * it must **not** be `WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE` or `WS_EX_TRANSPARENT`:
//!   with any of those the shell never assigns the window to a desktop at all, and it
//!   then reports "on the current desktop" forever, whichever desktop that is;
//! * it must be **owned**, or a visible unowned window shows up in the taskbar and in
//!   Alt+Tab;
//! * it must be `WS_POPUP`. Without it the window is overlapped, and an overlapped
//!   window is given `WS_CAPTION` by the OS whether it was asked for or not - which
//!   walks it straight past our own "owned and captionless" refusal and into a column.
//!   Measured: it really did get adopted and tiled before this line existed.
//! * it is 1x1 and layered at alpha 0, so nothing of it is ever on screen.
//!
//! Our own selection predicate then refuses it for free (owned, no `WS_CAPTION`), and
//! the WinEvent hooks are `WINEVENT_SKIPOWNPROCESS`, so it is invisible to the rest of
//! the program as well as to the user.

use windows::core::{w, GUID};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SetLayeredWindowAttributes, ShowWindow, LWA_ALPHA, SW_SHOWNA,
    WINDOW_EX_STYLE, WINDOW_STYLE, WS_CLIPSIBLINGS, WS_EX_LAYERED, WS_POPUP, WS_VISIBLE,
};

use crate::shell::log;

/// What the program is bound to: the native desktop it started on.
pub struct Binding {
    /// The window whose cloak state answers "are we at home". `None` means the marker
    /// could not be created, and the program is then simply never dormant - the safe
    /// direction, because it is the one that keeps managing windows.
    marker: Option<HWND>,
    vdm: Option<IVirtualDesktopManager>,
    /// The GUID of the desktop we manage, once the shell has assigned one. It is
    /// wanted for the diagnostic line only; assignment is asynchronous, so it may take
    /// a poll or two to arrive.
    named: bool,
    ours: bool,
}

impl Binding {
    /// Binds to the desktop that is on screen right now. Must be called on the thread
    /// that owns the message loop - the marker is a window like any other.
    pub fn bind(log: &mut log::Log) -> Binding {
        // The apartment the marker's thread already is: it pumps messages. An
        // already-initialised apartment answers `RPC_E_CHANGED_MODE` and is fine.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok() };
        let vdm =
            unsafe { CoCreateInstance::<_, IVirtualDesktopManager>(&VirtualDesktopManager, None, CLSCTX_ALL) }
                .ok();
        let marker = create_marker();
        if marker.is_none() {
            log.line("desktop: the marker window could not be created; never dormant");
        }
        let mut b = Binding {
            marker,
            vdm,
            named: false,
            ours: true,
        };
        b.name_desktop(log);
        b
    }

    /// `Some(ours)` when the answer changed since the last call, `None` while it holds.
    ///
    /// Asked before every event, so it is deliberately one `DWMWA_CLOAKED` read and
    /// nothing else. A read that fails answers "ours": a marker we cannot see is not
    /// evidence that the user went somewhere.
    pub fn poll(&mut self, log: &mut log::Log) -> Option<bool> {
        let marker = self.marker?;
        let now = cloak(marker).is_none_or(|v| v == 0);
        if now == self.ours {
            return None;
        }
        self.ours = now;
        if now {
            // The desktop's GUID arrives asynchronously after the marker is created,
            // so a startup that was too quick for it gets its diagnostic here.
            self.name_desktop(log);
        }
        Some(now)
    }

    pub fn ours(&self) -> bool {
        self.ours
    }

    /// The "managing desktop N" line, written once, as soon as N is knowable. There is
    /// no ordinal to be had from the public API - enumerating desktops is exactly what
    /// it cannot do - so N is the desktop's GUID, which is what the probes speak in.
    fn name_desktop(&mut self, log: &mut log::Log) {
        if self.named {
            return;
        }
        let (Some(vdm), Some(marker)) = (&self.vdm, self.marker) else {
            return;
        };
        let Ok(id) = (unsafe { vdm.GetWindowDesktopId(marker) }) else {
            return;
        };
        if id == GUID::zeroed() {
            return;
        }
        log.line(&format!("desktop: managing native desktop {id:?}"));
        self.named = true;
    }
}

/// A 1x1 fully transparent window owned by a hidden one. See the module header for why
/// every flag here is the flag it is.
fn create_marker() -> Option<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        // The owner exists only to keep the marker out of the taskbar and Alt+Tab. It
        // is never shown, so nothing else in the system ever looks at it.
        let owner = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("NiriWinDesktopOwner"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        let marker = CreateWindowExW(
            WS_EX_LAYERED,
            w!("STATIC"),
            w!("NiriWinDesktopMarker"),
            WS_POPUP | WS_VISIBLE | WS_CLIPSIBLINGS,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        // Alpha 0: present to the shell, absent to the eye.
        let _ = SetLayeredWindowAttributes(marker, COLORREF(0), 0, LWA_ALPHA);
        let _ = ShowWindow(marker, SW_SHOWNA);
        Some(marker)
    }
}

/// `DWMWA_CLOAKED` for one window: 0 when it is on the desktop the user is looking at,
/// 2 (`DWM_CLOAKED_SHELL`) when its native desktop is not the current one.
pub(crate) fn cloak(hwnd: HWND) -> Option<u32> {
    let mut v: u32 = 0;
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut v as *mut u32 as *mut core::ffi::c_void,
            core::mem::size_of::<u32>() as u32,
        )
    }
    .ok()
    .map(|_| v)
}
