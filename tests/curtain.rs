//! The curtain at the seam: domain events in, curtain intents out.
//!
//! Only the model half is tested here, and only through the two enums that cross the
//! seam. The renderer - devices, thumbnails, springs, window styles - is pinned by live
//! observation, exactly as the spec says, and no test in this file knows it exists.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::curtain::{RAISE_DEADLINE_MS, VERIFY_DEADLINE_MS};
use niriwin::model::events::{Chord, DomainEvent, DragEndCause, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::WIN;
use niriwin::model::intents::{OverlayHint, Participant, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const OTHER: MonitorId = MonitorId(2);
/// Two monitors side by side, the taskbar 40 px tall on the first.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 2048.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1024.0, 1400.0);
const BOUNDS_2: Rect = Rect::new(1024.0, 0.0, 1024.0, 1440.0);
const WORK_2: Rect = Rect::new(1024.0, 0.0, 1024.0, 1400.0);
const VK_RIGHT: u32 = 0x27;
const SETTLED: u64 = 1_000;

fn monitors() -> Vec<MonitorDesc> {
    vec![
        MonitorDesc {
            id: MON,
            bounds: Rect::new(0.0, 0.0, 1024.0, 1440.0),
            work_area: WORK,
            scale: 1.0,
            primary: true,
            key: None,
        },
        MonitorDesc {
            id: OTHER,
            bounds: BOUNDS_2,
            work_area: WORK_2,
            scale: 1.0,
            primary: false,
            key: None,
        },
    ]
}

fn attrs(id: u64, style: u32) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors: monitors(),
            desktop: DESKTOP,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
        out
    }

    /// A plain resizable window, born at `x` on `monitor`.
    fn born(&mut self, id: u64, x: f64, monitor: MonitorId, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_THICKFRAME | WS_CAPTION), x, monitor, at_ms)
    }

    fn observe(
        &mut self,
        a: WindowAttrs,
        x: f64,
        monitor: MonitorId,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: a,
            frame: Rect::new(x, 100.0, 400.0, 600.0),
            minimized: false,
            monitor,
            at_ms,
        })
    }

    /// Everything arrives where it was asked to, so the desktop is at rest.
    fn settle(&mut self, at_ms: u64) {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        for id in ids {
            let frame = match self.placed[&id] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 400.0, 600.0),
            };
            self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
        }
    }

    /// One window reports its frame - the answer to a frame-bounds verification.
    fn verify(&mut self, id: WindowId, at_ms: u64) -> Vec<PlacementIntent> {
        let frame = match self.placed.get(&id) {
            Some(Target::MoveAndSize(r)) => *r,
            Some(Target::MoveOnly { x, y }) => Rect::new(*x, *y, 400.0, 600.0),
            None => Rect::new(0.0, 0.0, 400.0, 600.0),
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms })
    }

    /// Focus the column to the right. From the last column that fits, this is a real
    /// scroll: the viewport follows focus and every column moves.
    fn scroll_right(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Key {
            chord: Chord {
                vk: VK_RIGHT,
                modifiers: WIN,
            },
            at_ms,
        })
    }

    /// Five 341 px columns on a 1024 px viewport: three fit, two are parked, and the
    /// focus sits on the last one that fits so the next keystroke scrolls.
    fn strip() -> Bench {
        let mut b = Bench::new();
        for (i, id) in [1u64, 2, 3, 4, 5].iter().enumerate() {
            b.born(*id, i as f64 * 100.0, MON, 0);
        }
        b.feed(DomainEvent::FocusObserved {
            id: WindowId(3),
            monitor: MON,
            has_owner: false,
            at_ms: 10,
        });
        b.settle(SETTLED);
        b
    }
}

fn raises(out: &[PlacementIntent]) -> Vec<(MonitorId, Vec<Participant>)> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain {
                monitor,
                participants,
                ..
            } => Some((*monitor, participants.clone())),
            _ => None,
        })
        .collect()
}

fn lowers(out: &[PlacementIntent]) -> Vec<MonitorId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::LowerCurtain { monitor } => Some(*monitor),
            _ => None,
        })
        .collect()
}

fn verifies(out: &[PlacementIntent]) -> Vec<WindowId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::VerifyFrame { id } => Some(*id),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Raising
// ---------------------------------------------------------------------------------------

#[test]
fn a_scroll_raises_one_curtain_carrying_every_window_of_that_monitor() {
    let mut b = Bench::strip();
    let out = b.scroll_right(SETTLED + 1);

    let r = raises(&out);
    assert_eq!(r.len(), 1, "one monitor moved, so one curtain: {out:?}");
    assert_eq!(r[0].0, MON);
    let ids: Vec<u64> = r[0].1.iter().map(|p| p.id.0).collect();
    assert_eq!(
        ids,
        vec![1, 2, 3, 4, 5],
        "every window of the monitor stands in, not only the ones that moved - \
         a curtain covering a window without standing in for it blinks it out"
    );
    // The stand-ins travel along the strip, not to the parking coordinate.
    for p in &r[0].1 {
        assert!(
            p.to.x.abs() < 4096.0,
            "a stand-in must travel the strip, not to the park point: {p:?}"
        );
    }
    assert!(r[0].1.iter().any(|p| p.from != p.to), "something must move");
}

#[test]
fn at_rest_nothing_is_raised_at_all() {
    let mut b = Bench::strip();
    // A rescan of a desktop that already matches: no target changes, no curtain.
    let out = b.verify(WindowId(1), SETTLED + 1);
    assert!(
        raises(&out).is_empty(),
        "at rest the desktop is exactly real windows: {out:?}"
    );
}

#[test]
fn monitors_never_share_a_curtain() {
    let mut b = Bench::strip();
    b.born(9, 1100.0, OTHER, SETTLED);
    b.settle(SETTLED + 1);
    let out = b.scroll_right(SETTLED + 2);

    let r = raises(&out);
    assert_eq!(r.len(), 1, "only the scrolled monitor: {out:?}");
    assert_eq!(r[0].0, MON);
    assert!(
        !r[0].1.iter().any(|p| p.id == WindowId(9)),
        "a window of the other monitor is not a participant here"
    );
}

#[test]
fn a_floating_window_is_a_participant_with_a_stationary_target() {
    let mut b = Bench::strip();
    // No WS_THICKFRAME: the placement predicate puts it in the floating layer, where
    // the model never touches its geometry.
    b.observe(attrs(9, WS_CAPTION), 200.0, MON, SETTLED);
    let out = b.scroll_right(SETTLED + 1);

    let r = raises(&out);
    let float = r[0]
        .1
        .iter()
        .find(|p| p.id == WindowId(9))
        .expect("the floating window stands in for itself");
    assert_eq!(
        float.from, float.to,
        "a floating participant has a stationary target"
    );
    assert_eq!(float.from, Rect::new(200.0, 100.0, 400.0, 600.0));
}

#[test]
fn the_dragged_window_is_never_a_participant() {
    let mut b = Bench::strip();
    b.feed(DomainEvent::DragStarted {
        id: WindowId(2),
        at_ms: SETTLED + 1,
    });
    let out = b.scroll_right(SETTLED + 2);

    let r = raises(&out);
    assert!(!r.is_empty(), "the neighbours still travel behind a curtain");
    assert!(
        !r[0].1.iter().any(|p| p.id == WindowId(2)),
        "the window the user is holding travels real: {:?}",
        r[0].1
    );
}

// ---------------------------------------------------------------------------------------
// Lowering: settle plus a one-shot frame-bounds verification
// ---------------------------------------------------------------------------------------

#[test]
fn the_spring_settling_buys_a_verification_and_not_the_lowering() {
    let mut b = Bench::strip();
    let raised = raises(&b.scroll_right(SETTLED + 1));
    let participants: Vec<WindowId> = raised[0].1.iter().map(|p| p.id).collect();

    let out = b.feed(DomainEvent::CurtainSettled {
        monitor: MON,
        at_ms: SETTLED + 100,
    });
    let mut asked = verifies(&out);
    asked.sort();
    let mut want = participants.clone();
    want.sort();
    assert_eq!(asked, want, "every participant's frame is read once");
    assert!(
        lowers(&out).is_empty(),
        "settling alone does not lower the curtain"
    );
    assert!(b.layout.curtain_up(MON));
}

#[test]
fn the_curtain_comes_down_when_the_last_verification_answers() {
    let mut b = Bench::strip();
    let raised = raises(&b.scroll_right(SETTLED + 1));
    let participants: Vec<WindowId> = raised[0].1.iter().map(|p| p.id).collect();
    b.feed(DomainEvent::CurtainSettled {
        monitor: MON,
        at_ms: SETTLED + 100,
    });

    let mut down = Vec::new();
    for (i, id) in participants.iter().enumerate() {
        let out = b.verify(*id, SETTLED + 110 + i as u64);
        down.extend(lowers(&out));
    }
    assert_eq!(down, vec![MON], "exactly one lowering, on the last answer");
    assert!(!b.layout.curtain_up(MON));
}

#[test]
fn with_no_events_at_all_the_deadline_still_lowers_the_curtain() {
    // The `Win+D` class of failure: the shell takes the desktop away and the trigger
    // "everybody reported in" can never fire. komorebi's open bug is exactly this.
    let mut b = Bench::strip();
    assert!(!raises(&b.scroll_right(SETTLED + 1)).is_empty());
    assert!(b.layout.curtain_up(MON));

    let out = b.feed(DomainEvent::Tick {
        at_ms: SETTLED + 1 + RAISE_DEADLINE_MS,
    });
    assert_eq!(lowers(&out), vec![MON], "a curtain always comes down");
    assert!(!b.layout.curtain_up(MON));
}

#[test]
fn a_verification_that_can_never_answer_expires_rather_than_hanging() {
    let mut b = Bench::strip();
    b.scroll_right(SETTLED + 1);
    b.feed(DomainEvent::CurtainSettled {
        monitor: MON,
        at_ms: SETTLED + 100,
    });
    let out = b.feed(DomainEvent::Tick {
        at_ms: SETTLED + 100 + VERIFY_DEADLINE_MS,
    });
    assert_eq!(lowers(&out), vec![MON]);
}

#[test]
fn a_participant_that_dies_does_not_hold_the_curtain_up() {
    let mut b = Bench::strip();
    let raised = raises(&b.scroll_right(SETTLED + 1));
    let participants: Vec<WindowId> = raised[0].1.iter().map(|p| p.id).collect();
    b.feed(DomainEvent::CurtainSettled {
        monitor: MON,
        at_ms: SETTLED + 100,
    });

    let mut down = Vec::new();
    for id in &participants[..participants.len() - 1] {
        down.extend(lowers(&b.verify(*id, SETTLED + 110)));
    }
    assert!(down.is_empty());
    let last = *participants.last().unwrap();
    let out = b.feed(DomainEvent::WindowVanished {
        id: last,
        at_ms: SETTLED + 120,
    });
    assert_eq!(
        lowers(&out),
        vec![MON],
        "the window can no longer answer, so it is no longer waited for"
    );
}

#[test]
fn a_second_scroll_mid_animation_retargets_rather_than_stacking_curtains() {
    let mut b = Bench::strip();
    b.scroll_right(SETTLED + 1);
    let out = b.scroll_right(SETTLED + 2);
    let r = raises(&out);
    assert_eq!(r.len(), 1, "one raise per monitor, always");
    assert!(
        lowers(&out).is_empty(),
        "the curtain is not dropped and re-raised between two keystrokes: {out:?}"
    );
    assert!(b.layout.curtain_up(MON));
}

// ---------------------------------------------------------------------------------------
// Mutual exclusion with overview
// ---------------------------------------------------------------------------------------

#[test]
fn opening_overview_mid_scroll_lowers_the_curtain_first() {
    let mut b = Bench::strip();
    b.scroll_right(SETTLED + 1);
    assert!(b.layout.curtain_up(MON));

    let out = b.layout.overview(MON, true);
    assert_eq!(lowers(&out), vec![MON]);
    assert_eq!(
        out.last(),
        Some(&PlacementIntent::Overview {
            monitor: MON,
            up: true
        }),
        "the curtain goes down before overview goes up"
    );
    assert!(!b.layout.curtain_up(MON));
}

#[test]
fn while_overview_is_up_nothing_raises_a_curtain_on_that_monitor() {
    let mut b = Bench::strip();
    b.layout.overview(MON, true);
    let out = b.scroll_right(SETTLED + 1);
    assert!(
        raises(&out).is_empty(),
        "inside overview nothing is moving, so there is nothing to stand in for"
    );
    assert!(!b.layout.curtain_up(MON));

    b.layout.overview(MON, false);
    let out = b.scroll_right(SETTLED + 2);
    assert_eq!(raises(&out).len(), 1, "and it comes back afterwards");
}

#[test]
fn overview_is_per_monitor_and_leaves_the_other_one_alone() {
    let mut b = Bench::strip();
    b.layout.overview(OTHER, true);
    let out = b.scroll_right(SETTLED + 1);
    assert_eq!(raises(&out).len(), 1, "the first monitor is unaffected");
}

// ---------------------------------------------------------------------------------------
// The second overlay
// ---------------------------------------------------------------------------------------

#[test]
fn the_seam_hint_lives_only_while_the_gesture_does() {
    let mut b = Bench::strip();
    b.feed(DomainEvent::DragStarted {
        id: WindowId(2),
        at_ms: SETTLED + 1,
    });
    // The dragged window reports itself somewhere new - the only position stream a
    // native title-bar drag has.
    let out = b.feed(DomainEvent::WindowObserved {
        attrs: attrs(2, WS_THICKFRAME | WS_CAPTION),
        frame: Rect::new(700.0, 100.0, 341.0, 1400.0),
        minimized: false,
        monitor: MON,
        at_ms: SETTLED + 2,
    });
    let hints: Vec<Vec<OverlayHint>> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(hints.len(), 1, "one hint while the frame is open: {out:?}");
    // The lifted window's drag thumbnail rides in the same list; the seam is what this test is about.
    assert!(hints[0].iter().any(|h| matches!(h, OverlayHint::InsertionSeam { .. })));
    assert!(hints[0].iter().all(|h| matches!(h, OverlayHint::InsertionSeam { .. } | OverlayHint::DragThumbnail { .. })));

    let out = b.feed(DomainEvent::DragEnded {
        id: WindowId(2),
        cause: DragEndCause::MoveSizeEnd,
        drop_point: (700.0, 300.0),
        at_ms: SETTLED + 3,
    });
    // The drop flies the thumbnail into its slot; the seam is gone and the flight is what is left,
    // until the shell reports it landed.
    assert!(out.iter().any(|i| {
        matches!(i, PlacementIntent::Overlay { hints, .. } if matches!(hints.as_slice(), [OverlayHint::DragFlight { .. }]))
    }), "{out:?}");
    let out = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: SETTLED + 4 });
    let cleared = out.iter().any(|i| {
        matches!(i, PlacementIntent::Overlay { hints, .. } if hints.is_empty())
    });
    assert!(
        cleared,
        "the second overlay has no at-rest content and therefore no at-rest existence: {out:?}"
    );
}

#[test]
fn the_seam_is_the_column_boundary_the_drop_has_not_passed() {
    // Three 341 px columns; a drop at 700 has passed column 0 and column 1's midpoint
    // (341 + 170 = 511) but not column 2's (682 + 170 = 852), so the seam is at 682.
    let widths = [341.0, 341.0, 341.0];
    let xs = [0.0, 341.0, 682.0];
    assert_eq!(niriwin::model::curtain::seam_at(&widths, &xs, 700.0), 682.0);
    assert_eq!(niriwin::model::curtain::seam_at(&widths, &xs, 10.0), 0.0);
    assert_eq!(
        niriwin::model::curtain::seam_at(&widths, &xs, 1000.0),
        1023.0,
        "past the last midpoint the seam is the end of the strip"
    );
}
