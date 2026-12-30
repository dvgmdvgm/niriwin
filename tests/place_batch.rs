//! Audit 2026-11 (F-PERF-1): writing a placement batch must not cost the process a USER
//! object. `DeferWindowPos` refuses `SWP_NOSENDCHANGING` (NULL, error 1405), so every
//! batch NiriWin began was abandoned with its handle never ended - one USER object lost
//! per batch (measured live: 57 -> 124 over 66 relayouts) - and the windows were placed
//! by the per-window fallback anyway. Drives a real window of this process.

use niriwin::model::geom::Rect;
use niriwin::model::intents::{BatchEntry, PlacementBatch, Target};
use niriwin::shell::{place, win};
use windows::core::w;
use windows::Win32::Foundation::RECT;
use windows::Win32::System::Threading::GetCurrentProcess;
use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow, GetWindowRect, WINDOW_EX_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE};

#[link(name = "user32")]
unsafe extern "system" {
    fn GetGuiResources(process: *mut core::ffi::c_void, flags: u32) -> u32;
}

fn user_objects() -> u32 {
    // GR_USEROBJECTS = 1.
    unsafe { GetGuiResources(GetCurrentProcess().0, 1) }
}

#[test]
fn a_batch_places_its_windows_and_leaks_no_user_object() {
    // The count is the whole process's: not beside a test that opens windows on the card.
    let _one = crate::PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
    let hwnd = unsafe {
        CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!("place batch probe"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 300, 200, None, None, None, None)
    }
    .expect("a window");
    let id = win::window_id(hwnd);
    let before = user_objects();
    for i in 0..30 {
        let r = Rect::new(120.0 + i as f64, 130.0, 320.0, 240.0);
        let failed = place::apply_batch(&PlacementBatch::new(i, [BatchEntry { id, target: Target::MoveAndSize(r) }]));
        assert!(failed.is_empty(), "batch {i} failed to place the window");
    }
    let after = user_objects();
    let mut at = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut at).unwrap() };
    unsafe { DestroyWindow(hwnd).unwrap() };
    // One lost per batch is 30; the process's other tests and a first use cost a few.
    assert!(after < before + 15, "30 batches cost {} USER objects", after.saturating_sub(before));
    assert!((at.left - 149).abs() <= 8 && (at.right - at.left - 320).abs() <= 16, "the window was not placed: {at:?}");
}
