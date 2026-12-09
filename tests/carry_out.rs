//! **A carry-out ends** (`.scratch/shelf-panel/issues/01`): a press on one of our windows,
//! handed to `carry::start` the way the pump does it, must end its OLE drag when the button
//! comes up - otherwise the "carrying" flag stays set and drag and drop stops working
//! system-wide. Drives real mouse input (`SendInput`) for well under a second.

use std::time::{Duration, Instant};

use niriwin::model::events::{LoadItem, ShelfItem};
use niriwin::shell::carry;
use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, ReleaseCapture, SendInput, SetCapture, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEINPUT, MOUSE_EVENT_FLAGS, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::*;

fn click(flag: MOUSE_EVENT_FLAGS) {
    let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flag, ..Default::default() } } };
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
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

unsafe extern "system" fn proc(h: HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Press on a window of this thread, start the carry-out as the pump does, then `end` it;
/// true when the drag was over within 3 s. The button is always let go afterwards.
fn carry_ended_by(end: impl FnOnce()) -> bool {
    static ONE_MOUSE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE_MOUSE.lock().unwrap_or_else(|e| e.into_inner());
    // Another thread's window in the foreground, as in the product: the shelf never activates.
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let fg_stop = stop.clone();
    let fg = std::thread::spawn(move || unsafe {
        let hi = GetModuleHandleW(None).unwrap().into();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: w!("NiriWinCarryTestFg"), ..Default::default() };
        RegisterClassW(&class);
        let h = CreateWindowExW(WS_EX_TOPMOST, w!("NiriWinCarryTestFg"), w!("fg"), WS_POPUP | WS_VISIBLE, 400, 400, 100, 100, None, None, Some(hi), None).unwrap();
        pump(60_000, |_| fg_stop.load(std::sync::atomic::Ordering::Relaxed));
        let _ = DestroyWindow(h);
    });
    unsafe { SetCursorPos(450, 450).unwrap() };
    pump(200, |_| false);
    click(MOUSEEVENTF_LEFTDOWN);
    click(MOUSEEVENTF_LEFTUP);
    pump(300, |_| false);

    let hwnd: HWND = unsafe {
        let hi = GetModuleHandleW(None).unwrap().into();
        let class = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, lpszClassName: w!("NiriWinCarryTest"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_TOPMOST | WS_EX_NOACTIVATE, w!("NiriWinCarryTest"), w!("t"), WS_POPUP | WS_VISIBLE, 100, 100, 200, 200, None, None, Some(hi), None)
            .unwrap()
    };
    unsafe { SetCursorPos(150, 150).unwrap() };
    pump(100, |_| false);

    // The press, on a window of this (the pump) thread, which holds the capture.
    click(MOUSEEVENTF_LEFTDOWN);
    pump(1000, |m| m.message == WM_LBUTTONDOWN);
    unsafe { SetCapture(hwnd) };

    // The pump's CarryOut: let go of the capture, start the drag.
    let _ = unsafe { ReleaseCapture() };
    carry::start(&[ShelfItem { id: 1, load: LoadItem::Text("hello".into()) }], false, unsafe { windows::Win32::System::Threading::GetCurrentThreadId() });
    // The drag runs once DoDragDrop holds the capture (seen here: the queues are attached). Under a
    // loaded machine its thread takes seconds to get there; an end sent before is lost.
    pump(10_000, |_| !unsafe { GetCapture() }.is_invalid());
    unsafe { SetCursorPos(180, 180).unwrap() };
    pump(200, |_| false);

    end();
    pump(3000, |m| m.message == 0 && !carry::active());
    let ended = !carry::active();

    click(MOUSEEVENTF_LEFTUP);
    pump(100, |_| false);
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = fg.join();
    ended
}

#[test]
fn a_carry_out_ends_when_the_button_comes_up() {
    assert!(carry_ended_by(|| click(MOUSEEVENTF_LEFTUP)), "still running 3 s after the button came up");
}

#[test]
fn a_carry_out_ends_on_escape() {
    let key = |up: bool| {
        let f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_ESCAPE, dwFlags: f, ..Default::default() } } };
        unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
    };
    assert!(carry_ended_by(|| { key(false); pump(150, |_| false); key(true) }), "still running 3 s after Esc");
}
