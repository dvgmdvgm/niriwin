//! **The crosshair** behind the Rules tab's Pick Window and its card (`configurator-port/11`).
//!
//! **Two doors, one answer.** With the mouse the gesture is the retired window's own:
//! press Pick Window, drag, let go over a window. The button held down is the
//! Slint window's drag - the system keeps sending that window the mouse until the release,
//! so no other program sees the button - and the window only says so; the release comes
//! here as [`here`], which reads the window under the pointer (spec-review follow-up,
//! 2026-09-25).
//!
//! From the keyboard (Space / Enter / a screen reader on the button) no button is held,
//! and `SetCapture` only reaches other programs' windows while one is. That door is
//! [`start`]: **one invisible window**, not the mouse hook (ticket 11, *Verify first*). A
//! borderless, topmost, layered popup the size of the virtual screen, at alpha 1 -
//! invisible, and still hit-tested (only a *zero* alpha or `WS_EX_TRANSPARENT` lets the
//! mouse through, see [`overlay`]). The next click lands on it because it is on top of
//! everything under the pointer, so no other program's window procedure ever sees the
//! button - neither the down nor the up. `WS_EX_NOACTIVATE` and `MA_NOACTIVATE` keep the
//! configurator the foreground window, so `Esc` still reaches the configurator, which is
//! where it is heard. The one crosshair cursor comes with it: the window answers
//! `WM_SETCURSOR`, which a hook cannot do for another program's window without replacing
//! the system cursor.
//!
//! It lives on the pump's thread, which is where the model's [`crate::model::configurator::Act`]
//! puts it up and takes it down, and where its window procedure runs. That procedure may not
//! reach the model: it reads the window under the pointer and queues what it found, then
//! rings the doorbell like every other input path ([`overlay::wake`]).
//!
//! **It cannot be left up.** A left click ends it (a click on the configurator itself, or
//! on nothing of another program, reports "nothing"), and so do `Esc` and every way the
//! configurator closes (the model asks for [`end`] then).

use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetCursorPos, GetSystemMetrics, LoadCursorW, SetCursor, SetLayeredWindowAttributes,
    SetWindowPos, ShowWindow, HWND_TOPMOST, IDC_CROSS, LWA_ALPHA, MA_NOACTIVATE, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SWP_SHOWWINDOW, SW_HIDE,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_SETCURSOR,
};

use crate::model::attrs::Identity;
use crate::shell::{overlay, win};

/// The crosshair window once made; made on first use, on the pump's thread, and kept.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// What the pick found, waiting for the pump: the identity of the window under the
/// pointer, `None` when it was no window of another program.
static OUTCOME: Mutex<Option<Option<Identity>>> = Mutex::new(None);

/// **Put the crosshair up** over every monitor. Called by the pump for `Act::Pick`.
/// Returns the window, `None` when it could not be made.
pub fn start() -> Option<HWND> {
    let hwnd = window()?;
    lock().take();
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        // Re-measured each time: a monitor may have come or gone since the last pick.
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        crosshair();
    }
    Some(hwnd)
}

/// **A held pick let go** (`Act::PickHere`): the window under the pointer now, queued for
/// the pump like the crosshair's own click.
pub fn here() {
    *lock() = Some(under_pointer());
    overlay::wake();
}

/// **Take the crosshair down** without a click (`Esc`, the window closing).
pub fn end() {
    if let Some(hwnd) = made() {
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// What the last pick found since the last call, for the pump.
pub fn outcome() -> Option<Option<Identity>> {
    lock().take()
}

fn under_pointer() -> Option<Identity> {
    let mut at = POINT::default();
    unsafe { GetCursorPos(&mut at) }.ok().and_then(|()| win::identity_at(at.x, at.y))
}

fn made() -> Option<HWND> {
    match WINDOW.load(Ordering::Relaxed) {
        0 => None,
        h => Some(HWND(h as *mut _)),
    }
}

fn window() -> Option<HWND> {
    if let Some(hwnd) = made() {
        return Some(hwnd);
    }
    let hwnd = overlay::open(
        w!("NiriWinPicker"),
        w!("NiriWin picker"),
        Some(proc),
        overlay::Brush::Solid(0),
        overlay::EX_TRANSLUCENT,
        (0, 0, 1, 1),
    )?;
    // Alpha 1, set before it is ever shown: invisible, and still hit by every click.
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
    }
    WINDOW.store(hwnd.0 as isize, Ordering::Relaxed);
    Some(hwnd)
}

fn crosshair() {
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, IDC_CROSS) {
            SetCursor(Some(cursor));
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_SETCURSOR => {
            crosshair();
            LRESULT(1)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // The down is held here so the up comes back here too, wherever it happens; the
        // pick is on the up, so neither half reaches the window underneath.
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            LRESULT(0)
        }
        // The window goes first, so what is under the pointer is what the person pointed at.
        WM_LBUTTONUP => {
            let _ = ReleaseCapture();
            let _ = ShowWindow(hwnd, SW_HIDE);
            here();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

fn lock() -> std::sync::MutexGuard<'static, Option<Option<Identity>>> {
    OUTCOME.lock().unwrap_or_else(|e| e.into_inner())
}
