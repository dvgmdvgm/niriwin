//! **The crosshair takes the click** (`configurator-port/11`, *Verify first*): with the
//! picker up, the point over another window hits the picker instead - so the system routes
//! the button there and the window underneath never sees it - and once the pick ends the
//! same point hits that window again.
//!
//! Run on a desktop of its own, created here and never switched to: the windows live on it,
//! no input is synthesised and nothing reaches the desktop the person is using. The routing
//! is asked of `WindowFromPoint`, the hit test the system routes a click by; the click
//! itself is the message that routing delivers, sent to the window it hit.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};

use niriwin::shell::overlay::{self, Brush};
use niriwin::model::attrs::Identity;
use niriwin::shell::picker;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetSystemMetrics, IsWindowVisible, SendMessageW, ShowWindow, WindowFromPoint,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNA, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_RBUTTONDOWN,
    WM_RBUTTONUP,
};

#[link(name = "user32")]
extern "system" {
    fn CreateDesktopW(
        name: *const u16,
        device: *const u16,
        mode: *const c_void,
        flags: u32,
        access: u32,
        attributes: *const c_void,
    ) -> isize;
    fn SetThreadDesktop(desktop: isize) -> i32;
    fn CloseDesktop(desktop: isize) -> i32;
}

const GENERIC_ALL: u32 = 0x1000_0000;

/// Every mouse button message the window underneath received.
static TARGET_BUTTONS: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn target_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if matches!(msg, WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP) {
        TARGET_BUTTONS.fetch_add(1, Ordering::SeqCst);
    }
    DefWindowProcW(hwnd, msg, w, l)
}

struct Seen {
    before: bool,
    during: bool,
    after: bool,
    hidden: bool,
    outcome: Option<Option<Identity>>,
}

#[test]
fn the_crosshair_takes_the_click_from_the_window_under_it_and_gives_the_point_back() {
    let name: Vec<u16> = format!("niriwin-picker-test-{}", std::process::id()).encode_utf16().chain([0]).collect();
    let desktop = unsafe { CreateDesktopW(name.as_ptr(), std::ptr::null(), std::ptr::null(), 0, GENERIC_ALL, std::ptr::null()) };
    assert_ne!(desktop, 0, "a private desktop");

    // A fresh thread: `SetThreadDesktop` refuses a thread that already owns a window.
    let seen = std::thread::spawn(move || unsafe {
        assert_ne!(SetThreadDesktop(desktop), 0, "the thread moves to the private desktop");
        // Another program's window, as tall an order as one gets: topmost itself.
        let target = overlay::open(
            w!("NiriWinPickerTestTarget"),
            w!("target"),
            Some(target_proc),
            Brush::Solid(0x00FF_FFFF),
            overlay::EX_CATCHING,
            (100, 100, 400, 300),
        )
        .expect("the target window");
        let _ = ShowWindow(target, SW_SHOWNA);
        let at = POINT { x: 250, y: 250 };
        let before = WindowFromPoint(at) == target;

        let crosshair = picker::start().expect("the crosshair window");
        let hit = WindowFromPoint(at);
        let during = hit == crosshair;
        // The release the system delivers to the window the point hit, in its client
        // coordinates (the crosshair's origin is the virtual screen's).
        let (ox, oy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let client = LPARAM(((((at.y - oy) as u16 as u32) << 16) | (at.x - ox) as u16 as u32) as isize);
        SendMessageW(hit, WM_LBUTTONUP, Some(WPARAM(0)), Some(client));

        Seen {
            before,
            during,
            after: WindowFromPoint(at) == target,
            hidden: !IsWindowVisible(crosshair).as_bool(),
            outcome: picker::outcome(),
        }
    })
    .join()
    .expect("the desktop thread");
    unsafe {
        CloseDesktop(desktop);
    }

    assert!(seen.before, "without the crosshair the point is the target's");
    assert!(seen.during, "with the crosshair up the point is the crosshair's, over a topmost window too");
    assert_eq!(TARGET_BUTTONS.load(Ordering::SeqCst), 0, "the window underneath saw no button");
    assert!(seen.hidden, "the click takes the crosshair down");
    assert!(seen.after, "and the point is the target's again");
    // The target is a window of this process, which a pick never reports.
    assert_eq!(seen.outcome, Some(None));
}
