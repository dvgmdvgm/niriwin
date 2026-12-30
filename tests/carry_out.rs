//! **A carry-out ends** (`.scratch/shelf-panel/issues/01`): a press on one of our windows,
//! handed to `carry::start` the way the pump does it, must end its OLE drag when the button
//! comes up - otherwise the "carrying" flag stays set and drag and drop stops working
//! system-wide. On the private desktop (`tests/headless`) no real input exists, so the press is
//! the key state of the pump's thread: the drag's thread sees it only once the two queues share
//! input state, which is what the carry-out has to arrange.

mod headless;

use std::time::{Duration, Instant};

use niriwin::model::events::{LoadItem, ShelfItem};
use niriwin::shell::carry;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture, SetKeyboardState, VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The left button as this thread's input state has it.
fn button(down: bool) {
    let mut keys = [0u8; 256];
    keys[VK_LBUTTON.0 as usize] = if down { 0x80 } else { 0 };
    unsafe { SetKeyboardState(&keys) }.unwrap();
}

/// A message to the window the running drag captured the mouse with.
fn tell_drag(m: u32, w: usize) {
    unsafe { PostMessageW(Some(GetCapture()), m, WPARAM(w), LPARAM(0)) }.unwrap();
}

/// Run this thread's messages for `ms`, or until `stop` says so.
fn pump(ms: u64, mut stop: impl FnMut(&MSG) -> bool) {
    let end = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < end {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            if stop(&m) {
                return;
            }
            unsafe {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        if stop(&MSG::default()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Press on a window of this thread, start the carry-out as the pump does, then `end` it;
/// true when the drag was over within 3 s. The button is always let go afterwards.
fn carry_ended_by(end: impl FnOnce()) -> bool {
    static ONE_MOUSE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_MOUSE.lock().unwrap_or_else(|e| e.into_inner());
    let hwnd: HWND = unsafe {
        let hi = GetModuleHandleW(None).unwrap().into();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: w!("NiriWinCarryTest"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("NiriWinCarryTest"), w!("t"), WS_POPUP | WS_VISIBLE, 100, 100, 200, 200, None, None, Some(hi), None)
            .unwrap()
    };
    // The press, on a window of this (the pump) thread, which holds the capture.
    button(true);
    unsafe { SetCapture(hwnd) };

    // The pump's CarryOut: let go of the capture, start the drag.
    let _ = unsafe { ReleaseCapture() };
    carry::start(&[ShelfItem { id: 1, load: LoadItem::Text("hello".into()) }], false, unsafe { windows::Win32::System::Threading::GetCurrentThreadId() });
    // The drag runs once DoDragDrop holds the capture (seen here: the queues are attached). Under a
    // loaded machine its thread takes seconds to get there; an end sent before is lost.
    pump(10_000, |_| !unsafe { GetCapture() }.is_invalid());
    pump(200, |_| false);
    assert!(carry::active(), "the drag must be running before it is ended");

    end();
    pump(3000, |m| m.message == 0 && !carry::active());
    let ended = !carry::active();

    button(false);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    ended
}

#[test]
fn a_carry_out_ends_when_the_button_comes_up() {
    let up = || {
        button(false);
        tell_drag(WM_LBUTTONUP, 0);
    };
    assert!(carry_ended_by(up), "still running 3 s after the button came up");
}

#[test]
fn a_carry_out_ends_on_escape() {
    assert!(carry_ended_by(|| tell_drag(WM_KEYDOWN, VK_ESCAPE.0 as usize)), "still running 3 s after Esc");
}
