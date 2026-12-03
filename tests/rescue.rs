//! The rescue predicate and the rescue plan, at the seam: a list of windows the shell
//! just looked at goes in, the windows that must come back and where they go come out.
//!
//! The minimized cases are the point of this file. A minimized window lies outside the
//! virtual desktop by construction, so every one of them would be dragged out of the
//! taskbar by a coordinate test alone - the single most dangerous bug in this ticket.

use niriwin::model::events::MonitorDesc;
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Target;
use niriwin::model::rescue::{desktop_of, needs_rescue, plan, Candidate, CASCADE_STEP};

/// One 1920x1080 monitor with a 40 px taskbar, at 96 dpi.
fn one_monitor() -> Vec<MonitorDesc> {
    vec![MonitorDesc {
        id: MonitorId(1),
        bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0),
        work_area: Rect::new(0.0, 0.0, 1920.0, 1040.0),
        scale: 1.0,
        primary: true,
        key: None,
    }]
}

/// Two monitors side by side; the right one is the primary.
fn two_monitors() -> Vec<MonitorDesc> {
    vec![
        MonitorDesc {
            id: MonitorId(1),
            bounds: Rect::new(0.0, 0.0, 1920.0, 1080.0),
            work_area: Rect::new(0.0, 0.0, 1920.0, 1040.0),
            scale: 1.0,
            primary: false,
            key: None,
        },
        MonitorDesc {
            id: MonitorId(2),
            bounds: Rect::new(1920.0, 0.0, 1920.0, 1080.0),
            work_area: Rect::new(1920.0, 0.0, 1920.0, 1040.0),
            scale: 1.0,
            primary: true,
            key: None,
        },
    ]
}

fn desktop() -> Rect {
    desktop_of(&one_monitor())
}

fn window(id: u64, frame: Rect) -> Candidate {
    Candidate {
        id: WindowId(id),
        frame,
        minimized: false,
        monitor: MonitorId(1),
    }
}

// --- the predicate ---------------------------------------------------------

#[test]
fn a_window_on_the_desktop_is_not_rescued() {
    assert!(!needs_rescue(
        Rect::new(100.0, 100.0, 800.0, 600.0),
        false,
        desktop()
    ));
}

#[test]
fn a_parked_window_is_rescued() {
    // Where park_point puts it: the desktop's right edge plus the park margin.
    assert!(needs_rescue(
        Rect::new(1928.0, 200.0, 800.0, 600.0),
        false,
        desktop()
    ));
}

#[test]
fn one_pixel_on_the_desktop_is_enough_to_be_left_alone() {
    // Live parking and the peeking edge both look like this. Rescue is not the
    // inverse of parking and must not undo either.
    assert!(!needs_rescue(
        Rect::new(1919.0, 200.0, 800.0, 600.0),
        false,
        desktop()
    ));
    // Peeking past the bottom edge, under the taskbar: still on the desktop.
    assert!(!needs_rescue(
        Rect::new(100.0, 1000.0, 800.0, 600.0),
        false,
        desktop()
    ));
    // Touching edges do not intersect: one pixel further out and it is gone.
    assert!(needs_rescue(
        Rect::new(1920.0, 200.0, 800.0, 600.0),
        false,
        desktop()
    ));
}

#[test]
fn a_minimized_window_is_never_rescued_at_any_dpi() {
    // Measured in issue 11 on this machine, and again in issue 18: a minimized
    // window sits at (-32000,-32000) 160x24 at 96 dpi...
    assert!(needs_rescue(
        Rect::new(-32000.0, -32000.0, 160.0, 24.0),
        false,
        desktop()
    ));
    assert!(!needs_rescue(
        Rect::new(-32000.0, -32000.0, 160.0, 24.0),
        true,
        desktop()
    ));

    // ...and at (-49280,-48000) 240x36 when a non-PMv2 window is minimized under a
    // 150 % monitor (issue 18). The constant is not a constant - the flag is.
    assert!(!needs_rescue(
        Rect::new(-49280.0, -48000.0, 240.0, 36.0),
        true,
        desktop()
    ));

    // And the 146x24 shape of the issue 08 dump, which any size filter would drop.
    assert!(!needs_rescue(
        Rect::new(-32000.0, -32000.0, 146.0, 24.0),
        true,
        desktop()
    ));
}

#[test]
fn nothing_readable_means_nothing_moved() {
    // A degenerate frame is not evidence of being off the desktop.
    assert!(!needs_rescue(Rect::new(9999.0, 9999.0, 0.0, 0.0), false, desktop()));
    // No monitors at all: with no desktop to be outside of, every window would
    // qualify. None does.
    let nowhere = Rect::new(0.0, 0.0, 0.0, 0.0);
    assert!(!needs_rescue(Rect::new(9000.0, 0.0, 800.0, 600.0), false, nowhere));
    assert_eq!(desktop_of(&[]), nowhere);
}

// --- the plan --------------------------------------------------------------

#[test]
fn a_healthy_desktop_produces_an_empty_plan() {
    let live = vec![
        window(1, Rect::new(0.0, 0.0, 640.0, 480.0)),
        window(2, Rect::new(700.0, 100.0, 640.0, 480.0)),
    ];
    assert!(plan(&live, &one_monitor()).is_empty());
    // Idempotent by construction: running it again changes nothing either.
    assert!(plan(&live, &one_monitor()).is_empty());
}

#[test]
fn rescued_windows_cascade_and_never_carry_a_size() {
    let parked = vec![
        window(1, Rect::new(1928.0, 200.0, 800.0, 600.0)),
        window(2, Rect::new(1928.0, 300.0, 900.0, 600.0)),
        window(3, Rect::new(100.0, 100.0, 800.0, 600.0)), // on the desktop
    ];
    let out = plan(&parked, &one_monitor());
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].id, WindowId(1));
    assert_eq!(out[0].target, Target::MoveOnly { x: 0.0, y: 0.0 });
    assert_eq!(out[1].id, WindowId(2));
    assert_eq!(
        out[1].target,
        Target::MoveOnly {
            x: CASCADE_STEP,
            y: CASCADE_STEP
        }
    );
    // The DPI order rule: a rescue is a move, never a resize.
    assert!(out.iter().all(|e| !e.target.carries_size()));
}

#[test]
fn the_cascade_is_per_monitor() {
    let monitors = two_monitors();
    let mut a = window(1, Rect::new(3848.0, 200.0, 800.0, 600.0));
    let mut b = window(2, Rect::new(3848.0, 300.0, 800.0, 600.0));
    a.monitor = MonitorId(1);
    b.monitor = MonitorId(2);
    let out = plan(&[a, b], &monitors);

    // Each starts at its own monitor's work-area origin: two windows, two firsts.
    assert_eq!(out[0].target, Target::MoveOnly { x: 0.0, y: 0.0 });
    assert_eq!(out[1].target, Target::MoveOnly { x: 1920.0, y: 0.0 });
}

#[test]
fn a_window_whose_monitor_is_gone_lands_on_the_primary() {
    let mut orphan = window(1, Rect::new(3848.0, 200.0, 800.0, 600.0));
    orphan.monitor = MonitorId(99);
    let out = plan(&[orphan], &two_monitors());
    assert_eq!(out[0].target, Target::MoveOnly { x: 1920.0, y: 0.0 });
}

#[test]
fn a_minimized_window_never_enters_the_plan() {
    let mut iconic = window(1, Rect::new(-32000.0, -32000.0, 160.0, 24.0));
    iconic.minimized = true;
    let mut also_iconic = window(2, Rect::new(-49280.0, -48000.0, 240.0, 36.0));
    also_iconic.minimized = true;
    let parked = window(3, Rect::new(1928.0, 200.0, 800.0, 600.0));

    let out = plan(&[iconic, also_iconic, parked], &one_monitor());
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].id, WindowId(3));
}

#[test]
fn with_no_monitors_nothing_is_planned() {
    let parked = window(1, Rect::new(1928.0, 200.0, 800.0, 600.0));
    assert!(plan(&[parked], &[]).is_empty());
}

#[test]
fn a_window_parked_past_any_edge_is_rescued_and_comes_home() {
    // Parking is beside the window's own monitor: left, above or below as well as right.
    let monitors = two_monitors();
    for (x, y) in [(-808.0, 200.0), (2000.0, -608.0), (2000.0, 1088.0), (3848.0, 200.0)] {
        let out = plan(&[window(1, Rect::new(x, y, 800.0, 600.0))], &monitors);
        assert_eq!(out.len(), 1, "parked at ({x},{y})");
        assert!(!out[0].target.carries_size());
    }
}

// ---- seam-edge/05: windows carrying a NiriWin region ----

#[test]
fn a_recorded_window_is_put_back_and_a_vanished_one_is_harmless() {
    use niriwin::model::rescue::{render_cut_record, uncut_plan};
    let record = render_cut_record(&[(WindowId(7), 70), (WindowId(9), 90)]);
    let plan = uncut_plan(&record, |id, _| id == WindowId(7));
    assert_eq!(plan, vec![WindowId(7)]);
    assert!(uncut_plan("garbage\n\n", |_, _| true).is_empty());
    // A handle recycled by another process after a crash is not ours to touch.
    assert!(uncut_plan(&record, |_, pid| pid == 1).is_empty());
    assert_eq!(uncut_plan(&record, |_, pid| pid == 90), vec![WindowId(9)]);
    // An old record without a process names nothing.
    assert!(uncut_plan("7\n", |_, pid| pid != 0).is_empty());
}

/// Audit 2026-11 (F-MON-7): on a desk whose monitors do not fill their bounding box (a
/// shorter monitor beside a taller one), a window wholly in the hole is on no screen.
/// The bounding box called it "on the desktop" and left it there.
#[test]
fn a_window_in_the_hole_of_an_l_shaped_desk_is_rescued() {
    let mut desk = two_monitors();
    desk[1].bounds = Rect::new(1920.0, 0.0, 1280.0, 720.0);
    desk[1].work_area = Rect::new(1920.0, 0.0, 1280.0, 680.0);
    let lost = window(7, Rect::new(2000.0, 800.0, 300.0, 200.0));
    let out = plan(&[lost], &desk);
    assert_eq!(out.len(), 1, "the window in the hole was not rescued");
    // One pixel on a real monitor is still enough to be left alone.
    let edge = window(8, Rect::new(2000.0, 719.0, 300.0, 200.0));
    assert!(plan(&[edge], &desk).is_empty());
}

// --- the candidate rule: a parked fullscreen window comes back ---------------

mod candidate_rule {
    use super::*;
    use niriwin::model::attrs::WindowAttrs;
    use niriwin::model::rescue::is_candidate;

    const WS_CAPTION: u32 = 0x00C0_0000;
    const WS_THICKFRAME: u32 = 0x0004_0000;
    const WS_EX_TOOLWINDOW: u32 = 0x80;

    fn attrs(style: u32, ex_style: u32, has_owner: bool) -> WindowAttrs {
        WindowAttrs {
            id: WindowId(1),
            readable: true,
            is_window: true,
            is_shell_window: false,
            style,
            ex_style,
            has_owner,
            visible: true,
            cloaked: false,
            target_elevated: false,
            self_elevated: false,
            identity: Default::default(),
        }
    }

    /// Dead-parked past the desktop's right edge, size kept.
    fn parked(w: f64, h: f64) -> Rect {
        Rect::new(5000.0, 0.0, w, h)
    }

    #[test]
    fn a_borderless_monitor_sized_window_is_a_candidate_at_no_other_size() {
        let a = attrs(0, 0, false);
        let m = two_monitors();
        assert!(is_candidate(&a, parked(1920.0, 1080.0), &m));
        assert!(!is_candidate(&a, parked(1900.0, 1080.0), &m));
        assert!(!is_candidate(&a, parked(800.0, 600.0), &m));
    }

    #[test]
    fn a_thick_framed_window_is_a_candidate_at_any_size() {
        let a = attrs(WS_THICKFRAME | WS_CAPTION, 0, false);
        assert!(is_candidate(&a, parked(800.0, 600.0), &one_monitor()));
    }

    #[test]
    fn owned_and_tool_windows_are_never_candidates() {
        let m = one_monitor();
        let f = parked(1920.0, 1080.0);
        assert!(!is_candidate(&attrs(0, 0, true), f, &m));
        assert!(!is_candidate(&attrs(0, WS_EX_TOOLWINDOW, false), f, &m));
    }
}
