//! Animation at the seam: domain events in, curtain intents out.
//!
//! Only the model half is here, and only through the two enums that cross the seam.
//! Springs, thumbnails, knobs and the system's accessibility switch live in the shell
//! and no test in this file knows they exist - what the model owns is **where the
//! picture travels**, which is a rectangle and is therefore checkable.
//!
//! Three things are under test and nothing else: that the visual destination and the
//! window's real destination part company in exactly the two episodes they are supposed
//! to, that the movement's kind rides on the raise, and that switching a movement off
//! changes nothing at all on this side of the seam.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{Motion, Participant, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const ONE: Rect = Rect::new(0.0, 0.0, 1600.0, 1200.0);
const TWO: Rect = Rect::new(1600.0, 0.0, 1600.0, 1200.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1600.0, 1160.0);
const WORK2: Rect = Rect::new(1600.0, 0.0, 1600.0, 1160.0);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 3200.0, 1200.0);
/// A bare [`Layout::new`] has no margin, so the layout area is the work area.
const AREA_H: f64 = 1160.0;
/// How far a departing workspace travels: one work area and overview's gap between two
/// workspaces, so its wallpaper and the arriving one's slide with that gap between them.
const STEP: f64 = AREA_H * (1.0 + niriwin::model::overview::WORKSPACE_GAP);
const SETTLED: u64 = 1_000;

fn monitor(id: MonitorId, bounds: Rect, work: Rect, primary: bool) -> MonitorDesc {
    MonitorDesc {
        id,
        bounds,
        work_area: work,
        scale: 1.0,
        primary,
        key: None,
    }
}

fn attrs(id: u64) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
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
    bindings: Bindings,
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bindings: Bindings::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors: vec![
                monitor(MON, ONE, WORK, true),
                monitor(MON2, TWO, WORK2, false),
            ],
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

    fn born(&mut self, id: u64, x: f64, mon: MonitorId, at_ms: u64) {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: mon,
            at_ms,
        });
    }

    fn look_at(&mut self, id: u64, mon: MonitorId, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: mon,
            has_owner: false,
            at_ms,
        });
    }

    /// Everything arrives where it was asked to, so the desktop is at rest and the
    /// curtain's memory of where each stand-in starts from is up to date.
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

    fn chord_for(&self, action: Action) -> Chord {
        for m in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let c = Chord { vk, modifiers: m };
                if self.bindings.action(c) == Some(action) {
                    return c;
                }
            }
        }
        panic!("{action} is not in the default table");
    }

    fn press(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        let chord = self.chord_for(action);
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    fn target(&self, id: u64) -> Target {
        self.placed[&WindowId(id)]
    }

    /// **One screen and nothing beside it.** The strip's ends are the desktop's ends
    /// here, so a column scrolled off the left edge and one scrolled off the right park
    /// at the same point - which is exactly what makes the swap below invisible to
    /// targets. With a monitor next door the right-hand neighbour is clipped at the seam
    /// instead and the targets move after all.
    fn alone() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bindings: Bindings::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors: vec![monitor(MON, ONE, WORK, true)],
            desktop: ONE,
            at_ms: 0,
        });
        b
    }
}

/// Every raise in a batch of intents: the monitor, who stood in, and which movement.
fn raises(out: &[PlacementIntent]) -> Vec<(MonitorId, Vec<Participant>, Motion)> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain {
                monitor,
                participants,
                motion,
                ..
            } => Some((*monitor, participants.clone(), *motion)),
            _ => None,
        })
        .collect()
}

/// How far a window's destination moved, in pixels. The strip's arithmetic lands a
/// column that did not move on its old coordinate plus a few times ten-to-the-minus-
/// thirteen, so "unchanged" is a distance and not an equality.
fn moved_by(a: Target, b: Target) -> f64 {
    let point = |t: Target| match t {
        Target::MoveAndSize(r) => (r.x, r.y),
        Target::MoveOnly { x, y } => (x, y),
    };
    let ((ax, ay), (bx, by)) = (point(a), point(b));
    (ax - bx).abs().max((ay - by).abs())
}

/// One monitor's participant list out of a batch of intents.
fn on(out: &[PlacementIntent], monitor: MonitorId) -> Vec<Participant> {
    raises(out)
        .into_iter()
        .find(|(m, _, _)| *m == monitor)
        .unwrap_or_else(|| panic!("no curtain went up on {monitor}"))
        .1
}

fn who(list: &[Participant], id: u64) -> Participant {
    *list
        .iter()
        .find(|p| p.id == WindowId(id))
        .unwrap_or_else(|| panic!("window {id} is not a participant: {list:?}"))
}

fn verifies(out: &[PlacementIntent]) -> Vec<WindowId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::VerifyFrame { id } => Some(*id),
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

/// Two columns on one monitor, the second focused and settled: the shortest desktop
/// that can lose a workspace and still have one left to arrive.
fn two_columns() -> Bench {
    let mut b = Bench::new();
    b.born(1, 0.0, MON, 0);
    b.born(2, 200.0, MON, 0);
    b.look_at(2, MON, 10);
    b.settle(SETTLED);
    b
}

// ---------------------------------------------------------------------------------------
// The visual destination is not the window's destination
// ---------------------------------------------------------------------------------------

#[test]
fn a_departing_workspace_leaves_as_a_block_while_its_windows_park_beside_their_monitor() {
    let mut b = two_columns();
    // Send the focused column down a workspace; the viewport follows it, so window 1 is
    // left behind on the workspace above.
    b.press(Action::MoveColumnToWorkspaceDown, SETTLED + 1);
    b.settle(SETTLED + 100);

    // Back up. The workspace being left is the one window 2 is on.
    let leaving = match b.target(2) {
        Target::MoveAndSize(r) => r,
        Target::MoveOnly { .. } => panic!("window 2 should be on screen before the switch"),
    };
    let out = b.press(Action::WorkspaceUp, SETTLED + 200);

    let participants = on(&out, MON);
    let departing = who(&participants, 2);
    assert_eq!(
        departing.from, leaving,
        "the picture starts where the window actually is"
    );
    assert_eq!(
        departing.to,
        leaving.translate(0.0, STEP),
        "and leaves through the bottom edge as a block, one work area and the gap"
    );

    // The real window did the horizontal thing it has always done. This is the whole of
    // the ticket in two assertions: same episode, same window, two destinations.
    match b.target(2) {
        Target::MoveOnly { x, y } => {
            assert!(x < DESKTOP.x, "the left monitor's window parks to the left, at {x}");
            assert_eq!(y, leaving.y, "parking does not move a window vertically");
        }
        t => panic!("a window of a hidden workspace parks: {t:?}"),
    }

    // And the arriving workspace comes in from the side the departing one left towards,
    // so the two read as one sheet sliding rather than as a replacement.
    let arriving = who(&participants, 1);
    assert_eq!(arriving.from, arriving.to.translate(0.0, -STEP));
}

#[test]
fn leaving_downwards_lifts_the_old_workspace_out_through_the_top() {
    let mut b = two_columns();
    b.press(Action::MoveColumnToWorkspaceDown, SETTLED + 1);
    b.settle(SETTLED + 100);
    b.press(Action::WorkspaceUp, SETTLED + 200);
    b.settle(SETTLED + 300);

    // Now down again: the workspace on screen has to rise, not fall.
    let leaving = match b.target(1) {
        Target::MoveAndSize(r) => r,
        Target::MoveOnly { .. } => panic!("window 1 should be on screen"),
    };
    let out = b.press(Action::WorkspaceDown, SETTLED + 400);
    let departing = who(&on(&out, MON), 1);
    assert_eq!(
        departing.to,
        leaving.translate(0.0, -STEP),
        "going down lifts the workspace being left out through the top edge"
    );
}

/// A window with no thick frame floats; `ex` adds e.g. the always-on-top bit (a pin = sticky).
fn born_float(b: &mut Bench, id: u64, ex: u32, at_ms: u64) -> Rect {
    let frame = Rect::new(300.0, 200.0, 500.0, 400.0);
    // Twice: the birth, then the 1 s rescan reading it where it stands.
    for at_ms in [at_ms, at_ms + 1] {
        b.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs { style: WS_CAPTION, ex_style: ex, ..attrs(id) },
            frame,
            minimized: false,
            monitor: MON,
            at_ms,
        });
    }
    frame
}

#[test]
fn a_float_slides_out_and_back_in_with_its_workspace() {
    let mut b = two_columns();
    let frame = born_float(&mut b, 9, 0, SETTLED + 1);
    b.settle(SETTLED + 2);
    // The viewport follows the column down; the float stays on the workspace above.
    let out = b.press(Action::MoveColumnToWorkspaceDown, SETTLED + 10);
    let leaving = who(&on(&out, MON), 9);
    assert_eq!((leaving.from, leaving.to), (frame, frame.translate(0.0, -STEP)), "leaves with its block");
    b.settle(SETTLED + 100);

    let out = b.press(Action::WorkspaceUp, SETTLED + 200);
    let arriving = who(&on(&out, MON), 9);
    assert_eq!((arriving.from, arriving.to), (frame.translate(0.0, -STEP), frame), "arrives with its block");
}

#[test]
fn a_sticky_float_stands_still_through_a_workspace_switch() {
    let mut b = two_columns();
    let frame = born_float(&mut b, 9, niriwin::model::attrs::WS_EX_TOPMOST, SETTLED + 1);
    b.settle(SETTLED + 2);
    let out = b.press(Action::MoveColumnToWorkspaceDown, SETTLED + 10);
    let still = who(&on(&out, MON), 9);
    assert_eq!((still.from, still.to), (frame, frame), "a sticky float rides along, in place");
    assert!(still.sticky, "and says so, so the shell draws it above the sliding blocks");
}

#[test]
fn a_window_sent_to_the_next_monitor_flies_toward_it_and_is_not_replayed_on_arrival() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON, 0);
    b.look_at(1, MON, 10);
    b.settle(SETTLED);
    let was = match b.target(1) {
        Target::MoveAndSize(r) => r,
        Target::MoveOnly { .. } => panic!("window 1 should be on screen"),
    };

    let out = b.press(Action::MoveColumnToMonitorRight, SETTLED + 1);

    // The screen it is leaving shows the flight, and it is the only screen that can:
    // the window is laid out on the neighbour from this pass onwards.
    let leaving = who(&on(&out, MON), 1);
    assert_eq!(leaving.from, was);
    assert!(
        leaving.to.x >= WORK.right(),
        "the picture travels toward the neighbour, not nowhere: {:?}",
        leaving.to
    );

    // And the neighbour does not play the same movement a second time.
    let arriving = who(&on(&out, MON2), 1);
    assert_eq!(
        arriving.from, arriving.to,
        "one movement reads as one movement"
    );
    assert!(arriving.to.x >= WORK2.x, "and it lands on the neighbour");
}

// ---------------------------------------------------------------------------------------
// The movement's kind, per episode
// ---------------------------------------------------------------------------------------

#[test]
fn the_raise_says_which_movement_it_is() {
    let mut b = two_columns();
    // Swapping two columns moves both of them, whatever the viewport is wide enough to
    // hold - so there is always a curtain to read the movement's kind off.
    let out = b.press(Action::MoveColumnLeft, SETTLED + 20);
    let (_, _, motion) = raises(&out)
        .into_iter()
        .find(|(m, _, _)| *m == MON)
        .expect("a column moving along the strip raises a curtain");
    assert_eq!(motion, Motion::Strip, "the strip is the default movement");

    let out = b.press(Action::MoveColumnToWorkspaceDown, SETTLED + 30);
    let (_, _, motion) = raises(&out)
        .into_iter()
        .find(|(m, _, _)| *m == MON)
        .expect("a workspace change raises a curtain");
    match motion {
        Motion::Workspace { dy } => assert_eq!(dy, -STEP),
        m => panic!("a workspace change is not {m:?}"),
    }
}

#[test]
fn a_switch_between_two_empty_workspaces_still_slides_and_comes_down_on_the_settle() {
    // Nothing to stand in, but the desktop slides (the shell's wallpaper copies).
    let mut b = Bench::alone();
    let out = b.press(Action::FocusWorkspace(1), SETTLED);
    assert_eq!(raises(&out), vec![(MON, Vec::new(), Motion::Workspace { dy: -STEP })]);
    let out = b.feed(DomainEvent::CurtainSettled { monitor: MON, at_ms: SETTLED + 300 });
    assert_eq!(lowers(&out), vec![MON], "no frame to read, so the settle lowers it");
}

#[test]
fn the_kind_belongs_to_its_own_episode_and_not_to_the_next_one() {
    let mut b = two_columns();
    b.press(Action::MoveColumnToWorkspaceDown, SETTLED + 1);
    b.settle(SETTLED + 100);
    b.press(Action::WorkspaceUp, SETTLED + 200);
    b.settle(SETTLED + 300);

    // An ordinary movement along the strip after a workspace change is an ordinary
    // movement along the strip.
    b.born(3, 400.0, MON, SETTLED + 400);
    b.look_at(1, MON, SETTLED + 405);
    b.settle(SETTLED + 410);
    let out = b.press(Action::MoveColumnRight, SETTLED + 420);
    let (_, _, motion) = raises(&out)
        .into_iter()
        .find(|(m, _, _)| *m == MON)
        .expect("a column moving along the strip raises a curtain");
    assert_eq!(motion, Motion::Strip);
}

// ---------------------------------------------------------------------------------------
// "Off", which the model does not have a branch for
// ---------------------------------------------------------------------------------------

#[test]
fn a_movement_switched_off_still_raises_and_settles_in_the_same_turn() {
    // With a movement disabled the shell makes neither window nor swap chain and reports
    // the settle in the same turn. The model is not told, and this is what "not told"
    // has to mean: the raise is emitted exactly as it always is, and a settle arriving at
    // the very millisecond of the raise buys the frame-bounds verification and nothing
    // else - the curtain still comes down on the reads and not on the settle.
    let mut b = two_columns();

    let at = SETTLED + 20;
    let out = b.press(Action::MoveColumnLeft, at);
    let participants = on(&out, MON);
    assert!(!participants.is_empty(), "the raise is emitted either way");

    let out = b.feed(DomainEvent::CurtainSettled {
        monitor: MON,
        at_ms: at,
    });
    let mut asked = verifies(&out);
    asked.sort();
    let mut want: Vec<WindowId> = participants.iter().map(|p| p.id).collect();
    want.sort();
    assert_eq!(asked, want, "every participant's frame is still read");
    assert!(
        lowers(&out).is_empty(),
        "the verification is what lowers the curtain, settled or not"
    );

    let mut down = Vec::new();
    for id in want {
        let frame = match b.placed[&id] {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 400.0, 600.0),
        };
        down.extend(lowers(&b.feed(DomainEvent::WindowMoved {
            id,
            frame,
            at_ms: at + 1,
        })));
    }
    assert_eq!(down, vec![MON], "and it comes down on the last answer");
}

// ---------------------------------------------------------------------------------------
// A movement no target can see
// ---------------------------------------------------------------------------------------

#[test]
fn a_full_width_column_swapping_places_is_still_shown_moving() {
    let mut b = Bench::alone();
    b.born(1, 0.0, MON, 0);
    b.born(2, 100.0, MON, 0);
    // Both columns up the width cycle to its top rung: each *is* the viewport, so
    // whichever one is focused fills the screen and the other is parked off the edge.
    for (i, id) in [2u64, 1].iter().enumerate() {
        b.look_at(*id, MON, SETTLED + i as u64 * 10);
        for t in 0..3 {
            b.press(Action::WidthWider, SETTLED + i as u64 * 10 + t + 1);
        }
    }
    b.settle(SETTLED + 100);
    let (was_1, was_2) = (b.target(1), b.target(2));

    let out = b.press(Action::MoveColumnRight, SETTLED + 200);

    // **Not one target moves.** The full-width column lands on the rectangle it already
    // had, and its neighbour is parked on both sides of the swap - same width, same
    // height, so the same park point. On changed targets alone the desktop would sit
    // perfectly still while the strip reordered underneath it, and the only thing that
    // moved anywhere would be the icon in the top bar.
    // **Neither target moves a pixel.** The full-width column lands on the rectangle it
    // already had, and its neighbour is parked on both sides of the swap - same width,
    // same height, so the same park point. On changed targets alone the desktop would
    // sit perfectly still while the strip reordered underneath it, and the only thing
    // that moved anywhere would be the icon in the top bar.
    assert!(
        moved_by(was_1, b.target(1)) < 1.0,
        "the full-width column is where it was: {was_1:?} -> {:?}",
        b.target(1)
    );
    assert!(
        moved_by(was_2, b.target(2)) < 1.0,
        "and its neighbour parks where it parked: {was_2:?} -> {:?}",
        b.target(2)
    );

    let neighbour = on(&out, MON)
        .into_iter()
        .find(|p| p.id == WindowId(2))
        .expect("the column that crosses the screen stands in for itself");
    assert!(
        neighbour.from.x > 0.0 && neighbour.to.x < 0.0,
        "its picture sweeps the screen from the right edge to the left: {neighbour:?}"
    );
}

// Ticket overview-niri-motion/03: the spring starts and retargets with a velocity.
#[test]
fn a_spring_started_with_a_velocity_does_not_overshoot_keeps_it_through_a_retarget_and_settles() {
    use niriwin::model::spring::{tuning, Spring};
    let t = tuning(1.0, 0.0);
    let mut s = Spring::with_velocity([0.0], [100.0], [800.0], t);
    let mut peak = 0.0f32;
    for _ in 0..300 {
        s.step(1.0 / 120.0);
        peak = peak.max(s.pos()[0]);
    }
    assert!(peak <= 100.5, "critically damped, even thrown at the target: {peak}");
    assert!(s.settled(), "and it settles");
    // A retarget carries what is left of the velocity.
    let mut s = Spring::with_velocity([0.0], [100.0], [800.0], t);
    s.step(1.0 / 120.0);
    let v = s.velocity()[0];
    s.retarget([200.0], t);
    assert_eq!(s.velocity()[0], v, "a retarget keeps the velocity");
    for _ in 0..600 {
        s.step(1.0 / 120.0);
    }
    assert!(s.settled() && (s.pos()[0] - 200.0).abs() < 0.5);
}

/// Audit 2026-11 (F-ANIM-1): a spring that has settled stands exactly on its target. It
/// used to stop anywhere within half a pixel, so a stand-in drawn from it could rest one
/// pixel off the rectangle the model placed the real window at.
#[test]
fn a_settled_spring_stands_exactly_on_its_target() {
    use niriwin::model::spring::Spring;
    let to = [100.4, 37.6, 801.5, 600.5];
    for tuning in [(1.0, 0.0), (1.2, 0.6), (0.5, 1.0)] {
        let mut s = Spring::new([0.0, 0.0, 400.0, 300.0], to, niriwin::model::spring::tuning(tuning.0, tuning.1));
        let mut n = 0;
        while !s.settled() && n < 2_000 {
            s.step(1.0 / 240.0);
            n += 1;
        }
        assert!(s.settled(), "never settled under {tuning:?}");
        assert_eq!(s.pos(), to, "settled off target under {tuning:?}");
    }
}
