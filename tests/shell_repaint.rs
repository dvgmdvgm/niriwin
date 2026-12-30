//! **The shell repaints only what changed** (one-shell ticket 15): one paint per monitor per
//! render pass, no repaint for the same picture, presents and clears limited to the bands.

use niriwin::model::bar::BarSnapshot;
use niriwin::model::frame::Box2;
use niriwin::model::ids::MonitorId;
use niriwin::model::intents::Motion;
use niriwin::model::repaint::{one_pass, Footprints};
use niriwin::shell::frame::same_picture;

fn mon(n: u64) -> MonitorId {
    MonitorId(n)
}

#[test]
fn a_minute_cross_paints_each_monitor_once_though_the_bar_and_the_shell_both_ask() {
    // The bar's step wants every hosted monitor, the shell's step every marked one.
    let pass = one_pass(&[&[mon(1), mon(2)], &[mon(2), mon(1)]]);
    assert_eq!(pass, vec![mon(1), mon(2)]);
}

#[test]
fn a_repeated_identical_snapshot_is_the_same_picture_whatever_its_motion() {
    let a = BarSnapshot { monitor: mon(1), pills: vec![], floats: vec![], sunken: false, tasks: Default::default(), zones: vec![], shelf: None, motion: Motion::Strip };
    let b = BarSnapshot { motion: Motion::default(), ..a.clone() };
    assert!(same_picture(&a, &b));
    assert!(!same_picture(&a, &BarSnapshot { sunken: true, ..a.clone() }));
}

const BAND: Box2 = Box2 { l: 0.0, t: 0.0, r: 1920.0, b: 32.0 };

#[test]
fn a_band_only_repaint_clears_and_presents_the_band_not_the_monitor() {
    let mut fp = Footprints::default();
    for pass in 0..4 {
        let clear = fp.stale().to_vec();
        let present = fp.done(vec![BAND]);
        // Two buffers: the first two paints find nothing to clear, then it is the band alone.
        assert_eq!(clear, if pass < 2 { vec![] } else { vec![BAND] }, "pass {pass}");
        assert_eq!(present, vec![BAND], "pass {pass}");
    }
}

#[test]
fn a_vacated_drawer_is_presented_and_later_cleared_in_the_other_buffer() {
    let drawer = Box2::new(100.0, 32.0, 400.0, 300.0);
    let mut fp = Footprints::default();
    fp.done(vec![BAND, drawer]);
    // The drawer closes: the front still shows it, so it is dirty though no longer drawn.
    assert_eq!(fp.done(vec![BAND]), vec![BAND, drawer]);
    // The buffer that held the open drawer is cleared of it before the next paint.
    assert_eq!(fp.stale(), &[BAND, drawer]);
}

/// A real composition swap chain, as the live shell has one per monitor (needs a hardware
/// Direct3D device). Offscreen goldens never present, so only this reaches `Present1`.
fn live_surface(gpu: &niriwin::shell::gpu::Gpu, w: i32, h: i32) -> niriwin::shell::gpu::Surface {
    use windows::core::w;
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    let hwnd = unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("NiriWinRepaintTest"), ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP, w!("NiriWinRepaintTest"), w!("t"), WS_POPUP, 0, 0, w, h, None, None, None, None).unwrap()
    };
    gpu.surface(niriwin::shell::gpu::Kind::Frame, hwnd, w, h).expect("a surface")
}

/// The empty top bar: the first present of a new swap chain was a partial one, and the band's
/// footprint (flush with the top edge, grown by its slack) reached past the buffer - DXGI refuses
/// both, and the band was never shown.
#[test]
fn a_band_flush_with_the_edge_is_presented_from_the_first_frame_and_after_a_resize() {
    let gpu = niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device");
    let surface = live_surface(&gpu, 400, 300);
    let band = Box2 { l: 0.0, t: 0.0, r: 400.0, b: 30.0 }.grow(2.0);
    let mut fp = Footprints::default();
    for frame in 0..3 {
        let r = gpu.draw_partial(&surface, 96, &mut fp, |_| vec![band]);
        assert!(r.is_ok(), "frame {frame}: {r:?}");
    }
    surface.resize(500, 300).unwrap();
    let r = gpu.draw_partial(&surface, 96, &mut fp, |_| vec![band]);
    assert!(r.is_ok(), "after a resize: {r:?}");
}

/// The Workspaces page's window pictures stayed on screen after the dashboard closed: the one
/// shell path drew without `thumb::begin`/`end`, so a thumbnail no frame asked for any more was
/// never taken down.
#[test]
fn a_window_thumbnail_no_frame_asks_for_goes_with_the_next_frame() {
    let _one = crate::PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
    use niriwin::model::ids::MonitorId;
    use niriwin::shell::frame::{self, thumb, Mon};
    let gpu = niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("a hardware Direct3D device");
    let surface = live_surface(&gpu, 400, 300);
    let source = live_surface_window(200, 150);
    let dest = live_surface_window(400, 300);
    let monitor = MonitorId(7070);
    frame::set_hosting(true);
    {
        let mut st = frame::state();
        st.mons.clear();
        st.mons.push(Mon::offscreen(monitor, 400, 300, 1.0));
    }
    thumb::want(monitor, dest, source, Box2 { l: 0.0, t: 0.0, r: 100.0, b: 80.0 });
    assert_eq!(thumb::count(monitor), 1, "the thumbnail is up");
    frame::paint(&gpu, &surface, None, monitor);
    frame::set_hosting(false);
    assert_eq!(thumb::count(monitor), 0, "a frame that does not ask for it takes it down");
}

fn live_surface_window(w: i32, h: i32) -> isize {
    use windows::core::w;
    use windows::Win32::UI::WindowsAndMessaging::*;
    let _ = live_surface; // the class is registered there
    unsafe {
        let gpu_class = w!("NiriWinRepaintTest");
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), gpu_class, w!("s"), WS_POPUP | WS_VISIBLE, 0, 0, w, h, None, None, None, None).unwrap();
        hwnd.0 as isize
    }
}

#[test]
fn a_rectangle_inside_another_is_neither_cleared_nor_presented_by_itself() {
    let inside = Box2::new(10.0, 4.0, 60.0, 20.0);
    let beside = Box2::new(0.0, 40.0, 60.0, 90.0);
    let mut fp = Footprints::default();
    assert_eq!(fp.done(vec![inside, BAND, beside, BAND]), vec![BAND, beside], "the same one twice is once");
}
