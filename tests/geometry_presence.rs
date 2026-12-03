//! Table tests for presence, the two kinds of edge, parking, coordinate clipping and
//! the DPI order rule.

use niriwin::model::geom::{clip_coord, ClipRect, Rect, Viewport, COORD_MAX, COORD_MIN};
use niriwin::model::intents::Target;
use niriwin::model::presence::{
    edge_verdict, park_point, presence, target_for, EdgeVerdict, ParkReason, Presence,
    PresenceInput,
};

/// Two 1920x1080 monitors side by side, a 40 px taskbar on each.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 3840.0, 1080.0);

fn left_monitor() -> Viewport {
    Viewport::new(
        Rect::new(0.0, 0.0, 1920.0, 1080.0),
        Rect::new(0.0, 0.0, 1920.0, 1040.0),
    )
}

fn right_monitor() -> Viewport {
    Viewport::new(
        Rect::new(1920.0, 0.0, 1920.0, 1080.0),
        Rect::new(1920.0, 0.0, 1920.0, 1040.0),
    )
}

fn shown(rect: Rect) -> PresenceInput {
    PresenceInput {
        rect,
        viewport: left_monitor().work_area,
        workspace_shown: true,
        hidden_tab: false,
    }
}

// --- the three reasons -----------------------------------------------------

#[test]
fn a_window_is_present_unless_one_of_exactly_three_facts_parks_it() {
    let inside = Rect::new(100.0, 100.0, 600.0, 400.0);

    let table: [(&str, PresenceInput, Presence); 9] = [
        ("wholly inside", shown(inside), Presence::Present),
        (
            "reason 1: its own rectangle misses the viewport entirely",
            shown(Rect::new(1920.0, 100.0, 600.0, 400.0)),
            Presence::Parked(ParkReason::OffViewport),
        ),
        (
            "reason 1 touching, not overlapping: a shared edge shows no pixel",
            shown(Rect::new(-600.0, 100.0, 600.0, 400.0)),
            Presence::Parked(ParkReason::OffViewport),
        ),
        (
            "reason 1 vertically: scrolled out of the bottom of an over-tall column",
            shown(Rect::new(100.0, 1040.0, 600.0, 400.0)),
            Presence::Parked(ParkReason::OffViewport),
        ),
        (
            "reason 2: its workspace is not the one the monitor is showing",
            PresenceInput {
                workspace_shown: false,
                ..shown(inside)
            },
            Presence::Parked(ParkReason::WorkspaceNotShown),
        ),
        (
            "reason 3: a non-visible tab of a tabbed column",
            PresenceInput {
                hidden_tab: true,
                ..shown(inside)
            },
            Presence::Parked(ParkReason::HiddenTab),
        ),
        (
            "a hidden workspace outranks a hidden tab: the rectangle says nothing",
            PresenceInput {
                workspace_shown: false,
                hidden_tab: true,
                ..shown(inside)
            },
            Presence::Parked(ParkReason::WorkspaceNotShown),
        ),
        (
            "a hidden tab sits under the visible one, where a rectangle test lies",
            PresenceInput {
                hidden_tab: true,
                ..shown(inside)
            },
            Presence::Parked(ParkReason::HiddenTab),
        ),
        (
            "partially over the outer edge: present, not parked - the peeking edge",
            shown(Rect::new(1700.0, 100.0, 600.0, 400.0)),
            Presence::Present,
        ),
    ];

    for (label, input, want) in table {
        assert_eq!(presence(&input), want, "{label}");
    }
}

#[test]
fn the_peeking_edge_works_downwards_too() {
    // A window whose lower part falls under the taskbar is present. What hides that
    // part is the panel, and the panel is not the model's business.
    let peeking = shown(Rect::new(100.0, 900.0, 600.0, 400.0));
    assert_eq!(presence(&peeking), Presence::Present);
}

// --- the two kinds of edge -------------------------------------------------

#[test]
fn the_outer_peeking_edge_is_not_the_internal_monitor_seam() {
    let table: [(&str, Viewport, Rect, EdgeVerdict); 8] = [
        (
            "wholly inside the work area",
            left_monitor(),
            Rect::new(100.0, 100.0, 600.0, 400.0),
            EdgeVerdict::Inside,
        ),
        (
            "over the left monitor's right edge: a real seam with the right monitor",
            left_monitor(),
            Rect::new(1700.0, 100.0, 600.0, 400.0),
            EdgeVerdict::CrossesSeam,
        ),
        (
            "over the left edge of the virtual desktop: peeking",
            left_monitor(),
            Rect::new(-100.0, 100.0, 600.0, 400.0),
            EdgeVerdict::Peeking,
        ),
        (
            "into the taskbar strip: a bottom peeking edge, not a seam",
            left_monitor(),
            Rect::new(100.0, 1000.0, 600.0, 60.0),
            EdgeVerdict::Peeking,
        ),
        (
            "past the bottom of the virtual desktop: still peeking",
            left_monitor(),
            Rect::new(100.0, 900.0, 600.0, 400.0),
            EdgeVerdict::Peeking,
        ),
        (
            "over the top of the virtual desktop: peeking on Y as on X",
            left_monitor(),
            Rect::new(100.0, -50.0, 600.0, 400.0),
            EdgeVerdict::Peeking,
        ),
        (
            "the right monitor's left edge is the same seam from the other side",
            right_monitor(),
            Rect::new(1800.0, 100.0, 600.0, 400.0),
            EdgeVerdict::CrossesSeam,
        ),
        (
            "the right monitor's right edge is the desktop's: peeking",
            right_monitor(),
            Rect::new(3600.0, 100.0, 600.0, 400.0),
            EdgeVerdict::Peeking,
        ),
    ];

    for (label, v, rect, want) in table {
        assert_eq!(edge_verdict(rect, &v, DESKTOP), want, "{label}");
    }
}

#[test]
fn a_seam_outranks_a_peek_when_a_window_does_both() {
    // Hangs over the outer left edge *and* over the seam with the right monitor.
    // Fully inside or parked - so the seam decides.
    let rect = Rect::new(-100.0, 100.0, 2200.0, 400.0);
    assert_eq!(
        edge_verdict(rect, &left_monitor(), DESKTOP),
        EdgeVerdict::CrossesSeam
    );
}

// --- parking and the DPI order rule ----------------------------------------

#[test]
fn a_parked_window_is_never_given_a_size() {
    let rect = Rect::new(100.0, 200.0, 800.0, 600.0);
    let table = [
        (Presence::Present, true),
        (Presence::Parked(ParkReason::OffViewport), false),
        (Presence::Parked(ParkReason::WorkspaceNotShown), false),
        (Presence::Parked(ParkReason::HiddenTab), false),
    ];

    for (p, carries_size) in table {
        let target = target_for(p, rect, DESKTOP, DESKTOP);
        assert_eq!(
            target.carries_size(),
            carries_size,
            "{p:?} must {} carry a size",
            if carries_size { "" } else { "not" }
        );
    }

    // And the one that does carry a size carries exactly the rectangle asked for.
    assert_eq!(
        target_for(Presence::Present, rect, DESKTOP, DESKTOP),
        Target::MoveAndSize(rect)
    );
}

#[test]
fn parking_puts_the_whole_window_beyond_the_desktop_edge() {
    let rect = Rect::new(100.0, 200.0, 800.0, 600.0);
    let (x, y) = park_point(DESKTOP, DESKTOP, rect);
    assert!(x >= DESKTOP.right(), "no sliver may be left: {x}");
    assert_eq!(y, 200.0, "the y coordinate is kept, so it does not wander");

    // Not one pixel of it intersects the desktop: parking in v0 is always dead.
    let parked = Rect::new(x, y, rect.w, rect.h);
    assert!(!parked.intersects(&DESKTOP));
}

#[test]
fn parking_falls_to_the_other_side_when_the_right_would_leave_the_os_range() {
    let desktop = Rect::new(0.0, 0.0, 32700.0, 1080.0);
    let (x, y) = park_point(desktop, desktop, Rect::new(0.0, 0.0, 800.0, 600.0));
    assert!(x < desktop.x, "should have parked to the left: {x}");
    assert!(!Rect::new(x, y, 800.0, 600.0).intersects(&desktop));
}

// --- coordinate clipping ---------------------------------------------------

#[test]
fn coordinates_are_clipped_at_both_bounds() {
    let table = [
        (0.0, 0),
        (0.5, 1),
        (-0.5, -1),
        (1919.4, 1919),
        (32766.9, 32767),
        (32767.0, COORD_MAX),
        (40000.0, COORD_MAX),
        (1.0e9, COORD_MAX),
        (-32768.0, COORD_MIN),
        (-40000.0, COORD_MIN),
        (-1.0e9, COORD_MIN),
        (f64::INFINITY, COORD_MAX),
        (f64::NEG_INFINITY, COORD_MIN),
    ];
    for (input, want) in table {
        assert_eq!(clip_coord(input), want, "clip_coord({input})");
    }
}

#[test]
fn a_rectangle_beyond_both_bounds_clips_to_the_os_range() {
    let huge = Rect::from_edges(-40000.0, -50000.0, 40000.0, 50000.0);
    assert_eq!(
        huge.clip(),
        ClipRect {
            left: COORD_MIN,
            top: COORD_MIN,
            right: COORD_MAX,
            bottom: COORD_MAX,
        }
    );

    // And an ordinary rectangle passes through unchanged - the clip is a guard, not
    // a transform.
    let ordinary = Rect::new(100.0, 200.0, 800.0, 600.0);
    assert_eq!(
        ordinary.clip(),
        ClipRect {
            left: 100,
            top: 200,
            right: 900,
            bottom: 800,
        }
    );
    assert_eq!(ordinary.clip().width(), 800);
    assert_eq!(ordinary.clip().height(), 600);
}

/// The strip's rectangles are fractional. Rounding each edge on its own gave Telegram
/// 1693 px at x = 858.67 and 1694 at x = -842.67: every scroll resized it by a pixel,
/// and a resize makes the window repaint all over again.
#[test]
fn the_same_width_clips_to_the_same_width_wherever_it_lies() {
    for x in [858.666_666_666_667, -842.666_666_666_666, -417.333_333_333_333, 0.5, 1.5] {
        let c = Rect::new(x, 37.0, 1693.333_333_333_333, 1338.0).clip();
        assert_eq!(c.width(), 1693, "x = {x}");
        assert_eq!(c.left, x.round() as i32, "x = {x}");
    }
}

#[test]
fn a_park_point_past_the_low_bound_still_clips_into_range() {
    // A desktop with no room on any side: the fallback side is still clipped into range.
    let desktop = Rect::new(-32000.0, -32000.0, 64700.0, 64700.0);
    let (x, y) = park_point(desktop, desktop, Rect::new(0.0, 0.0, 800.0, 600.0));
    let clipped = Rect::new(x, y, 800.0, 600.0).clip();
    assert!(clipped.left >= COORD_MIN && clipped.right <= COORD_MAX);
    assert!(clipped.top >= COORD_MIN && clipped.bottom <= COORD_MAX);
}
