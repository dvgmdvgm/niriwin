//! The reality resync at the seam: monitor topology, mixed DPI, and everything that
//! arrives as one `Topology` event - plug and unplug, a scale change, sleep and wake,
//! an RDP session coming back, a user switch.
//!
//! Monitor topology reaches the model as a **domain event**, which is what makes a
//! multi-monitor, mixed-DPI resync fully testable on a machine with one 96 dpi screen:
//! the synthetic topologies below are exactly what the shell would report. Everything
//! here is events in, intents out - no Win32, no sleeping, no private field.
//!
//! The load-bearing claim of the file is the **DPI order rule** (issue 13): a size
//! travels only with the call that brings a window into the viewport, and a parked
//! window is never given a size. Violating it divides a non-PMv2 window's size by the
//! scale ratio of the monitor it is parked behind, once per write, cumulatively - so
//! the test is not "the size is right" but "the size is right *again*, after the tenth
//! crossing".

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc, MouseButton, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::height::AssignedHeight;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const M1: MonitorId = MonitorId(1);
const M2: MonitorId = MonitorId(2);
const M3: MonitorId = MonitorId(3);

// One 100% monitor and one 150% monitor beside it. 1920 physical pixels at 150% are
// 1280 logical ones, which is the whole of what a scale means above the Win32 boundary.
const B1: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
const W1: Rect = Rect::new(0.0, 0.0, 1920.0, 1040.0);
const B2: Rect = Rect::new(1920.0, 0.0, 1280.0, 720.0);
const W2: Rect = Rect::new(1920.0, 0.0, 1280.0, 680.0);
const B3: Rect = Rect::new(3200.0, 0.0, 1280.0, 720.0);
const W3: Rect = Rect::new(3200.0, 0.0, 1280.0, 680.0);

const ONE: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);
const TWO: Rect = Rect::new(0.0, 0.0, 3200.0, 1080.0);
const THREE: Rect = Rect::new(0.0, 0.0, 4480.0, 1080.0);

/// A third of each monitor's work area - what the default preset resolves to there.
const THIRD1: f64 = (1.0 / 3.0) * 1920.0;
const THIRD2: f64 = (1.0 / 3.0) * 1280.0;

fn mon(id: MonitorId, bounds: Rect, work: Rect, scale: f64, primary: bool) -> MonitorDesc {
    MonitorDesc {
        id,
        bounds,
        work_area: work,
        scale,
        primary,
        key: None,
    }
}

fn one() -> Vec<MonitorDesc> {
    vec![mon(M1, B1, W1, 1.0, true)]
}

fn two() -> Vec<MonitorDesc> {
    vec![mon(M1, B1, W1, 1.0, true), mon(M2, B2, W2, 1.5, false)]
}

fn three() -> Vec<MonitorDesc> {
    vec![
        mon(M1, B1, W1, 1.0, true),
        mon(M2, B2, W2, 1.5, false),
        mon(M3, B3, W3, 1.0, false),
    ]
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
    /// The desktop as the intents describe it: what each window was last asked for.
    placed: BTreeMap<WindowId, Target>,
    /// **Every** target ever asked for, in order. The DPI order rule is a claim about
    /// a sequence, not about a final state, so the sequence is what is kept.
    history: Vec<(WindowId, Target)>,
    bindings: Bindings,
    desktop: Rect,
    clock: u64,
}

impl Bench {
    fn new(monitors: Vec<MonitorDesc>, desktop: Rect) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            history: Vec::new(),
            bindings: Bindings::new(),
            desktop,
            clock: 1_000,
        };
        b.resync(monitors, desktop);
        // **The startup pass is over before any of this file begins.** Nothing here is
        // about a program starting up: a plug, an unplug, a scale change, a wake and a
        // user switch all happen to a program that has long since seen the desktop
        // whole. The tick is that gate, and since ticket 35 the empty-workspace trim
        // keys off it - so a bench that never closed it would be measuring workspace
        // numbers that are still frozen for the seats of a persistent strip.
        b.clock += 1;
        let at_ms = b.clock;
        b.feed(DomainEvent::Tick { at_ms });
        b
    }

    /// One reality resync: exactly what the shell reports on a plug, an unplug, a scale
    /// change, a wake, an RDP return or a user switch. The model cannot tell them apart
    /// and must not.
    fn resync(&mut self, monitors: Vec<MonitorDesc>, desktop: Rect) -> Vec<PlacementIntent> {
        self.desktop = desktop;
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Topology {
            monitors,
            desktop,
            at_ms,
        })
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                    self.history.push((e.id, e.target));
                }
            }
        }
        out
    }

    fn born(&mut self, id: u64, x: f64, monitor: MonitorId) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor,
            at_ms,
        })
    }

    /// The window arrives exactly where it was asked to - what the shell reports back
    /// once the placement landed. Landing at the asked size leaves no floor behind,
    /// which is what makes a drifting width visible instead of absorbed.
    fn lands(&mut self, id: u64) {
        let id = WindowId(id);
        let Some(target) = self.placed.get(&id).copied() else {
            return;
        };
        let frame = match target {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn land_all(&mut self, ids: &[u64]) {
        for id in ids {
            self.lands(*id);
        }
    }

    fn focus(&mut self, id: u64) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: M1,
            has_owner: false,
            at_ms,
        });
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

    fn press(&mut self, action: Action) -> Vec<PlacementIntent> {
        let chord = self.chord_for(action);
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    fn point(&mut self, input: PointerInput) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Pointer { input, at_ms });
    }

    /// The `Mod`+right-button drag: the one door a **custom** width comes through.
    fn drag_width(&mut self, from_x: f64, to_x: f64) {
        self.point(PointerInput::Moved { x: from_x, y: 400.0 });
        self.point(PointerInput::Button {
            button: MouseButton::Right,
            down: true,
        });
        self.point(PointerInput::Moved { x: to_x, y: 400.0 });
        self.point(PointerInput::Button {
            button: MouseButton::Right,
            down: false,
        });
    }

    fn target(&self, id: u64) -> Target {
        self.placed[&WindowId(id)]
    }

    /// The rectangle a present window was asked for, or `None` while it is parked.
    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    fn parked(&self, id: u64) -> bool {
        matches!(self.placed.get(&WindowId(id)), Some(Target::MoveOnly { .. }))
    }

    /// Where each window's **column** sits, as the persistent strip describes it. The
    /// **only** way to ask "which workspace index" - every window of a hidden workspace
    /// is dead-parked at the same coordinate, so no observation can recover a number.
    ///
    /// A float has a seat too since ticket 35, carrying its workspace and nothing else -
    /// a width nobody assigned is exactly what tells the two apart, and `None` here still
    /// means "not on a strip".
    fn seat(&self, id: u64) -> Option<(MonitorId, usize)> {
        self.layout
            .seats()
            .into_iter()
            .find(|s| s.window == WindowId(id) && s.width.is_some())
            .map(|s| (s.monitor, s.workspace))
    }

    /// Every size this window was ever asked for, in order.
    fn sizes(&self, id: u64) -> Vec<(f64, f64)> {
        self.history
            .iter()
            .filter(|(w, _)| *w == WindowId(id))
            .filter_map(|(_, t)| match t {
                Target::MoveAndSize(r) => Some((r.w, r.h)),
                Target::MoveOnly { .. } => None,
            })
            .collect()
    }
}

// ------------------------------------------------------------- workspace migration

#[test]
fn unplugging_a_monitor_migrates_its_workspaces_to_the_primary_as_wholes_and_in_order() {
    let mut b = Bench::new(two(), TWO);
    // Two columns on the primary's first workspace...
    b.born(1, 0.0, M1);
    b.born(2, 700.0, M1);
    // ...and two workspaces on the second monitor, one window each.
    b.born(3, 2000.0, M2);
    b.focus(3);
    b.press(Action::WorkspaceDown);
    b.born(4, 2100.0, M2);
    b.land_all(&[1, 2, 3, 4]);

    assert_eq!(b.seat(3), Some((M2, 0)));
    assert_eq!(b.seat(4), Some((M2, 1)));

    // Unplug. Not an exit, not a loss: a workspace move (CONTEXT.md).
    b.resync(one(), ONE);

    assert_eq!(
        b.seat(1),
        Some((M1, 0)),
        "the primary's own workspace was not renumbered by the arrival"
    );
    assert_eq!(b.seat(2), Some((M1, 0)));
    assert_eq!(
        (b.seat(3), b.seat(4)),
        (Some((M1, 1)), Some((M1, 2))),
        "the guests wait in the primary's first empty slots, in the order they had"
    );

    // As wholes: they did not merge into one workspace, and they did not join the
    // primary's strip. Walking down finds them one at a time, one press away.
    b.focus(1);
    b.press(Action::WorkspaceDown);
    b.land_all(&[1, 2, 3, 4]);
    assert!(b.rect(3).is_some(), "the first guest workspace is on screen");
    assert!(b.parked(4), "and the second is still a workspace of its own");
    assert!(b.parked(1) && b.parked(2), "the primary's own went away whole");

    b.press(Action::WorkspaceDown);
    b.land_all(&[1, 2, 3, 4]);
    assert!(b.rect(4).is_some());
    assert!(b.parked(3));
}

#[test]
fn a_migrating_workspace_renumbers_nothing_on_a_third_monitor() {
    let mut b = Bench::new(three(), THREE);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    // Two workspaces on the third monitor, so there is a number there to get wrong.
    b.born(3, 3300.0, M3);
    b.focus(3);
    b.press(Action::WorkspaceDown);
    b.born(4, 3400.0, M3);
    b.land_all(&[1, 2, 3, 4]);

    let before = (b.seat(3), b.seat(4), b.target(3), b.target(4));
    b.resync(
        vec![mon(M1, B1, W1, 1.0, true), mon(M3, B3, W3, 1.0, false)],
        THREE,
    );
    b.land_all(&[1, 2, 3, 4]);

    assert_eq!(
        (b.seat(3), b.seat(4)),
        (before.0, before.1),
        "numbering is per monitor: nothing that happens on M2 can reach M3's list"
    );
    assert_eq!(
        (b.target(3), b.target(4)),
        (before.2, before.3),
        "and nothing on M3 was even written to"
    );
    assert_eq!(
        b.seat(2),
        Some((M1, 1)),
        "the guest went to the *primary*, into its first empty slot"
    );
}

#[test]
fn replugging_the_monitor_takes_its_workspaces_back_and_shows_what_it_was_showing() {
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.focus(2);
    b.press(Action::WorkspaceDown);
    b.born(3, 2100.0, M2);
    b.land_all(&[1, 2, 3]);
    assert!(b.rect(3).is_some(), "M2 is looking at its second workspace");

    b.resync(one(), ONE);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(2), Some((M1, 1)));
    assert_eq!(b.seat(3), Some((M1, 2)));

    b.resync(two(), TWO);
    b.land_all(&[1, 2, 3]);
    assert_eq!(
        b.seat(2),
        Some((M2, 0)),
        "back where it came from - the slot, not merely the order"
    );
    assert_eq!(b.seat(3), Some((M2, 1)));
    assert_eq!(b.seat(1), Some((M1, 0)), "and the primary is as it was");
    assert!(
        b.rect(3).is_some_and(|r| r.x >= W2.x),
        "the monitor returned looking at the workspace it left off looking at: {:?}",
        b.target(3)
    );
}

#[test]
fn a_migrated_floating_window_is_moved_into_the_new_work_area_not_left_behind_it() {
    let mut b = Bench::new(two(), TWO);
    // A window with no thick frame: the predicate puts it in the floating layer, where
    // its rectangle is the one thing the model stores.
    b.feed(DomainEvent::WindowObserved {
        attrs: WindowAttrs {
            style: WS_CAPTION,
            ..attrs(1)
        },
        frame: Rect::new(2400.0, 200.0, 400.0, 300.0),
        minimized: false,
        monitor: M2,
        at_ms: 5,
    });
    assert_eq!(b.seat(1), None, "a float is not on a strip");

    b.resync(one(), ONE);
    // The float's workspace is a guest in the primary's first empty slot - never the one
    // being looked at - so it is parked until the viewport steps onto it, which is also
    // the only way to see what the courier wrote.
    assert!(b.parked(1), "a guest workspace is not the one being looked at");
    b.press(Action::WorkspaceDown);
    let r = b
        .rect(1)
        .expect("the float came back onto a desktop it can be seen on");
    assert!(
        W1.contains(&r),
        "the courier puts back what it wrote down, so what it wrote down has to be \
         somewhere visible: {r:?}"
    );
    assert_eq!((r.w, r.h), (400.0, 300.0), "moved, never resized");
}

#[test]
fn losing_every_monitor_is_a_resync_and_never_an_exit() {
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.land_all(&[1, 2]);
    let before = (b.target(1), b.target(2));

    // An RDP session with no display, or a machine mid-wake. There is nowhere to
    // migrate to, so nothing moves - and nothing is given up either.
    let out = b.resync(Vec::new(), Rect::new(0.0, 0.0, 0.0, 0.0));
    assert!(
        !out.iter().any(|i| matches!(i, PlacementIntent::Exit)),
        "an environment change is never an exit"
    );
    assert!(b.layout.is_managed(WindowId(1)) && b.layout.is_managed(WindowId(2)));
    assert_eq!((b.target(1), b.target(2)), before, "the strip was held, untouched");

    b.resync(two(), TWO);
    b.land_all(&[1, 2]);
    assert_eq!(
        (b.target(1), b.target(2)),
        before,
        "and the world coming back puts it back exactly"
    );
}

// ------------------------------------------------------------------- a scale change

#[test]
fn a_scale_change_recomputes_presets_and_carries_custom_widths_and_shares_over() {
    let mut b = Bench::new(one(), ONE);
    b.born(1, 0.0, M1);
    b.born(2, 700.0, M1);
    b.born(3, 1400.0, M1);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.rect(1).unwrap().w, THIRD1);

    // A custom width on window 2's column, from the only gesture that can set one.
    // The press lands on that window's own body, because the press point is what
    // picks the column now - focus only answers for a press that hit nothing - and on
    // the right half of it, which is the edge dragging right pulls.
    b.focus(2);
    let r2 = b.rect(2).unwrap();
    let on_2 = r2.x + r2.w - 10.0;
    b.drag_width(on_2, on_2 + 200.0);
    b.land_all(&[1, 2, 3]);
    let custom = b.rect(2).unwrap().w;
    assert!(custom > THIRD1, "the gesture really widened it: {custom}");

    // A fixed height share on the first column's window, a fraction of the viewport.
    let at_ms = b.clock + 1;
    b.clock = at_ms;
    let out = b
        .layout
        .set_window_height(WindowId(1), AssignedHeight::Share(0.25), at_ms);
    for i in &out {
        if let PlacementIntent::Batch(bt) = i {
            for e in bt.entries() {
                b.placed.insert(e.id, e.target);
                b.history.push((e.id, e.target));
            }
        }
    }
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.rect(1).unwrap().h, 0.25 * W1.h);

    // The `13` script's gesture, as the shell reports it: the same monitor, at 150%.
    // 1920 physical pixels are now 1280 logical ones.
    let scaled_bounds = Rect::new(0.0, 0.0, 1280.0, 720.0);
    let scaled_work = Rect::new(0.0, 0.0, 1280.0, 693.0);
    b.resync(
        vec![mon(M1, scaled_bounds, scaled_work, 1.5, true)],
        scaled_bounds,
    );
    b.land_all(&[1, 2, 3]);

    assert_eq!(
        b.rect(1).unwrap().w,
        THIRD2,
        "a preset is a fraction and recomputes"
    );
    assert_eq!(
        b.rect(2).unwrap().w,
        custom,
        "a custom width is a number and carries over"
    );
    assert_eq!(
        b.rect(1).unwrap().h,
        0.25 * 693.0,
        "a share is a fraction of the viewport's height and survives with nothing to \
         recompute"
    );

    // And back to 100%: nothing was lost on the way there.
    b.resync(one(), ONE);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.rect(1).unwrap().w, THIRD1);
    assert_eq!(b.rect(2).unwrap().w, custom);
    assert_eq!(b.rect(1).unwrap().h, 0.25 * W1.h);
}

#[test]
fn a_shrinking_viewport_re_parks_in_the_same_pass_and_leaves_over_wide_columns_legal() {
    let mut b = Bench::new(one(), ONE);
    b.born(1, 0.0, M1);
    b.born(2, 700.0, M1);
    b.born(3, 1400.0, M1);
    b.land_all(&[1, 2, 3]);
    assert!(!b.parked(1) && !b.parked(2) && !b.parked(3));

    // The first column dragged out to more than the *next* viewport will be wide,
    // grabbed by the right half of its own window's body - the press point picks the
    // column, and the half of it picks the edge.
    b.focus(1);
    let r1 = b.rect(1).unwrap();
    let on_1 = r1.x + r1.w - 10.0;
    b.drag_width(on_1, on_1 + 260.0);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.rect(1).unwrap().w, 900.0);

    // A much smaller monitor. One resync, one pass.
    let small = Rect::new(0.0, 0.0, 800.0, 600.0);
    let small_work = Rect::new(0.0, 0.0, 800.0, 560.0);
    let out = b.resync(vec![mon(M1, small, small_work, 1.0, true)], small);

    let r = b.rect(1).expect("an over-wide column is legal, not parked");
    assert_eq!(r.w, 900.0, "over-wide: the strip is infinite, so this is fine");
    assert!(
        b.parked(2) && b.parked(3),
        "and what no longer fits re-parked - in the same pass as the strip"
    );
    // The same pass, literally: one batch carried the parking and the placement, and
    // the parking half comes first.
    let batches: Vec<_> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Batch(b) => Some(b),
            _ => None,
        })
        .collect();
    assert_eq!(batches.len(), 1, "presence and the strip recompute together");
    let entries = batches[0].entries();
    let last_park = entries.iter().rposition(|e| !e.target.carries_size());
    let first_enter = entries.iter().position(|e| e.target.carries_size());
    if let (Some(p), Some(e)) = (last_park, first_enter) {
        assert!(p < e, "what leaves the viewport leaves before what enters it");
    }
}

// -------------------------------------------------------------- the DPI order rule

/// The rule, as a property of the whole intent stream: a size travels **only** with a
/// call that lands inside the desktop. If any `MoveAndSize` ever addressed a rectangle
/// outside it, that is a resize of a parked window - the one write that divides a
/// non-PMv2 window's size by the scale ratio, cumulatively (issue 13 §3).
fn no_size_was_ever_sent_to_a_parked_window(b: &Bench, desktops: &[Rect]) {
    for (id, target) in &b.history {
        if let Target::MoveAndSize(r) = target {
            assert!(
                desktops.iter().any(|d| r.intersects(d)),
                "{id} was given a size at {r:?}, which is on no desktop - that is a \
                 resize of a parked window"
            );
        }
    }
}

#[test]
fn a_window_crossing_between_a_100_and_a_150_percent_monitor_never_drifts() {
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.land_all(&[1]);
    b.focus(1);

    let home = b.rect(1).unwrap();
    assert_eq!(home.w, THIRD1);

    // Ten crossings. A cumulative shrink of even 1% per crossing would be visible by
    // the third; the assertion is exact equality, which is what "no drift" means.
    for round in 0..10 {
        b.press(Action::MoveColumnToMonitorRight);
        b.land_all(&[1]);
        let away = b.rect(1).expect("arrived on the 150% monitor, present");
        assert_eq!(
            away.w, THIRD2,
            "round {round}: a third of the *destination's* work area, every time"
        );
        assert!(W2.contains(&away), "round {round}: and inside it: {away:?}");

        b.press(Action::MoveColumnToMonitorLeft);
        b.land_all(&[1]);
        assert_eq!(
            b.rect(1).unwrap(),
            home,
            "round {round}: home again, to the pixel"
        );
    }

    no_size_was_ever_sent_to_a_parked_window(&b, &[TWO]);
}

#[test]
fn crossing_by_way_of_parking_and_back_drifts_no_more_than_crossing_directly() {
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.land_all(&[1, 2]);
    b.focus(1);
    let home = b.rect(1).unwrap();

    for round in 0..5 {
        // Away: the whole workspace is hidden, so the window is dead-parked - reason 2.
        b.press(Action::WorkspaceDown);
        b.land_all(&[1, 2]);
        assert!(b.parked(1), "round {round}: hidden means parked");

        // While it is parked the world changes underneath it, twice. Every one of these
        // is a resync, and not one of them may write a size to a parked window.
        b.resync(one(), ONE);
        b.resync(
            vec![mon(M1, B1, W1, 1.0, true), mon(M2, B2, W2, 2.0, false)],
            TWO,
        );
        b.resync(two(), TWO);
        b.land_all(&[1, 2]);
        assert!(b.parked(1), "round {round}: still parked through all of it");

        // Back.
        b.press(Action::WorkspaceUp);
        b.land_all(&[1, 2]);
        assert_eq!(
            b.rect(1),
            Some(home),
            "round {round}: unparking is the call that carries the size, and it is right"
        );
    }

    no_size_was_ever_sent_to_a_parked_window(&b, &[TWO, ONE]);
}

#[test]
fn a_window_parked_across_a_resync_is_only_ever_moved_never_sized() {
    let mut b = Bench::new(two(), TWO);
    // Four columns of a third on the 150% monitor: only three fit, so the fourth is
    // parked by reason 1 while its workspace is the one on screen.
    for (i, id) in [1u64, 2, 3, 4].iter().enumerate() {
        b.born(*id, 1950.0 + i as f64 * 10.0, M2);
    }
    b.land_all(&[1, 2, 3, 4]);
    let parked: Vec<u64> = [1u64, 2, 3, 4].into_iter().filter(|id| b.parked(*id)).collect();
    assert!(!parked.is_empty(), "a fourth third does not fit");

    let mark = b.history.len();
    // Every environment change there is, one after another, with nothing else between.
    b.resync(
        vec![mon(M1, B1, W1, 1.0, true), mon(M2, B2, W2, 2.0, false)],
        TWO,
    );
    b.resync(one(), ONE);
    b.resync(two(), TWO);
    b.resync(three(), THREE);
    b.resync(two(), TWO);

    for id in &parked {
        let sizes = b
            .history
            .iter()
            .skip(mark)
            .filter(|(w, _)| *w == WindowId(*id))
            .filter(|(_, t)| t.carries_size())
            .count();
        assert_eq!(
            sizes, 0,
            "window {id} was parked throughout and must never have been sized"
        );
    }
    no_size_was_ever_sent_to_a_parked_window(&b, &[TWO, ONE, THREE]);
}

#[test]
fn a_window_that_migrated_with_its_monitor_arrives_at_the_new_monitors_size() {
    let mut b = Bench::new(two(), TWO);
    // The primary is busy - it has a workspace of its own that the guest lands under.
    b.born(9, 0.0, M1);
    b.born(1, 2000.0, M2);
    b.land_all(&[9, 1]);
    assert_eq!(b.rect(1).unwrap().w, THIRD2);
    let asked = b.sizes(1).len();

    // The monitor is unplugged; the workspace lands under the primary's own, which is
    // the one being looked at - so the window stays parked, and stays unsized.
    b.resync(one(), ONE);
    b.land_all(&[9, 1]);
    assert!(b.parked(1), "a migrated workspace is not the one being looked at");
    assert_eq!(
        b.sizes(1).len(),
        asked,
        "and a parked window is never given a size, migration or not"
    );

    // Walking down to it is the call that brings it into the viewport, and that call
    // carries the size - the primary's third, not the monitor's it came from. One
    // press: the guest waits in the primary's first empty slot.
    b.focus(9);
    b.press(Action::WorkspaceDown);
    b.land_all(&[9, 1]);
    assert_eq!(b.rect(1).unwrap().w, THIRD1);
    no_size_was_ever_sent_to_a_parked_window(&b, &[TWO, ONE]);
}

// ------------------------------------------------------------------- the fixed slots

#[test]
fn a_workspace_comes_back_to_the_slot_it_left() {
    // R-10. The slots are fixed, so "back where it came from" has to mean the slot and
    // not merely the order: before ADR 0003 the guests were laid out from the top of a
    // list the unplug had emptied, and a window on the fifth slot came back on the first.
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.focus(2);
    // Walk M2 down to its fifth slot and open a window there.
    for _ in 0..4 {
        b.press(Action::WorkspaceDown);
    }
    b.born(3, 2100.0, M2);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(3), Some((M2, 4)), "the fifth slot of M2");

    b.resync(one(), ONE);
    b.land_all(&[1, 2, 3]);
    b.resync(two(), TWO);
    b.land_all(&[1, 2, 3]);

    assert_eq!(
        b.seat(3),
        Some((M2, 4)),
        "and the fifth slot of M2 again, not the first"
    );
    assert_eq!(b.seat(2), Some((M2, 0)), "the one that was on the first is on the first");
    assert_eq!(b.seat(1), Some((M1, 0)), "and the primary is as it was");
}

#[test]
fn an_exile_with_nothing_on_it_costs_the_primary_nothing() {
    // The nine empty slots of a vanished monitor cost the primary nothing, and the one
    // with a window waits in an empty slot among the ten.
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.land_all(&[1, 2]);

    b.resync(one(), ONE);
    b.land_all(&[1, 2]);
    let rows = b
        .layout
        .overview_rows()
        .iter()
        .filter(|r| r.monitor == M1)
        .count();
    assert_eq!(
        rows, 10,
        "the primary's own ten and nothing more"
    );
    assert_eq!(b.seat(2), Some((M1, 1)), "the guest is in the first empty slot");
}

#[test]
fn undock_then_redock_in_any_order_lands_right() {
    // The `get_or_insert` rule, now carrying a slot: a workspace exiled twice still
    // belongs to the monitor and the slot it started on.
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.focus(2);
    for _ in 0..2 {
        b.press(Action::WorkspaceDown);
    }
    b.born(3, 2100.0, M2);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(3), Some((M2, 2)));

    // M2 goes, so its slots are tagged and parked on M1. Then M1 goes too, which
    // re-exiles the guests onto whatever is left - without retagging them.
    b.resync(one(), ONE);
    b.resync(vec![mon(M3, B3, W3, 1.0, true)], THREE);
    b.land_all(&[1, 2, 3]);
    // Both come back.
    b.resync(two(), TWO);
    b.land_all(&[1, 2, 3]);

    assert_eq!(b.seat(1), Some((M1, 0)), "the primary's own, on its own slot");
    assert_eq!(b.seat(2), Some((M2, 0)));
    assert_eq!(b.seat(3), Some((M2, 2)), "and the third slot is still the third");
}

#[test]
fn a_guest_gets_its_own_slot_back_even_when_its_host_moved_in_on_top_of_it() {
    // The nastiest ordering `migrate` can be handed: the monitor *hosting* the exiles is
    // itself absorbed onto the returning monitor, in one `Topology`. The `gone` loop runs
    // before the `returned` loop, so M1's whole list arrives on M2 before M2's own exile
    // is reinstated into the slot it left.
    //
    // Both want slot 0, and the guest must win it: slot 0 of M2 is M2's own, and `absorb`
    // creates those ten before appending anything, so the stranger is in the tail from
    // the moment it arrives. This is the test that would have caught the `or_default()`
    // defect from the other side - before the fix the stranger held slot 0 and the guest
    // was displaced into the tail, which is exactly backwards.
    // Both monitors have something on their *first* slot, so the collision needs no
    // workspace walking to arrange - slot 0 is the slot both want.
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.land_all(&[1, 2]);
    assert_eq!(b.seat(1), Some((M1, 0)));
    assert_eq!(b.seat(2), Some((M2, 0)));

    // M2 goes: its occupied workspace is tagged and waits in M1's first empty slot.
    b.resync(one(), ONE);
    b.land_all(&[1, 2]);
    assert_eq!(b.seat(2), Some((M1, 1)), "the guest is in M1's first empty slot");

    // Now M1 goes and M2 comes back, as primary, in one event. `migrate`'s `gone` loop
    // runs first, so M1's whole list - window 1 on its slot 0 - is absorbed onto M2
    // before M2's own exile is reinstated into the slot 0 it left.
    b.resync(vec![mon(M2, B2, W2, 1.5, true)], TWO);
    b.land_all(&[1, 2]);

    // **Nothing is lost.** That is the whole of what the guard buys: not that the slot
    // number is honoured in a collision, but that a strip full of windows is never
    // silently overwritten by one arriving on top of it.
    for id in [1, 2] {
        assert!(
            b.seat(id).is_some(),
            "window {id} has no seat: a workspace was overwritten, not displaced"
        );
    }
    assert_ne!(
        b.seat(1),
        b.seat(2),
        "the guest and the stranger cannot both hold the same slot"
    );
    assert_eq!(
        b.seat(2),
        Some((M2, 0)),
        "the guest is back on its own first slot"
    );
    assert!(
        b.seat(1).is_some_and(|(m, ws)| m == M2 && ws != 0 && ws < 10),
        "and the stranger waits in one of M2's empty slots, not on M2's own: {:?}",
        b.seat(1)
    );
}

#[test]
fn a_guest_lands_past_its_hosts_ten_even_when_the_host_has_no_list_yet() {
    // R-10, and the defect a review caught after everything was green.
    //
    // `absorb` appends "below the monitor's own" - but it reached for the list with
    // `entry(m).or_default()`, and a monitor whose key is absent has *no* own. The
    // guests then landed on slots 0..9 of the host, the host's own ten were never
    // created (the list was already ten long, so the `Topology` arm's `list_mut` added
    // nothing), and every one of the host's own workspaces came back shifted.
    //
    // Measured before the fix: a window on M1's fifth slot came back on the **third**.
    // `undock_then_redock_in_any_order_lands_right` ran this exact path and passed
    // anyway, because its windows sat on slots 0 and 2 where the shift happened to
    // cancel - which is precisely how a green suite stands over a live defect.
    let mut b = Bench::new(two(), TWO);
    // Order matters here, and it is the order `a_workspace_comes_back_to_the_slot_it_left`
    // uses: a new window lands on the **focused** monitor's active workspace, not on the
    // monitor it was physically observed on (CONTEXT.md, § Workspace). So M2's window is
    // born while M2 is the monitor focus can be resolved to, and only then is focus taken
    // back to M1 to walk M1's own viewport down.
    b.born(1, 0.0, M1);
    b.born(3, 2000.0, M2);
    b.focus(1);
    for _ in 0..4 {
        b.press(Action::WorkspaceDown);
    }
    b.born(2, 100.0, M1);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(1), Some((M1, 0)), "M1's first slot");
    assert_eq!(b.seat(2), Some((M1, 4)), "M1's fifth slot");
    assert_eq!(b.seat(3), Some((M2, 0)), "M2's first slot");

    // M2 goes first, so its workspaces are guests in M1's tail.
    b.resync(one(), ONE);
    b.land_all(&[1, 2, 3]);
    // Then M1 goes too, onto a monitor that has never held a workspace: M3 has no list
    // at all, which is the case `or_default()` got wrong.
    b.resync(vec![mon(M3, B3, W3, 1.0, true)], THREE);
    b.land_all(&[1, 2, 3]);
    // Among M3's ten, each in an empty slot of its own and none on the one M3 looks at.
    // Before the fix M1's fifth slot landed on M3's *fifth*, on top of M3's own ten.
    let seats: Vec<_> = [1, 2, 3].map(|id| b.seat(id)).to_vec();
    for s in &seats {
        assert!(
            s.is_some_and(|(m, ws)| m == M3 && (1..10).contains(&ws)),
            "every guest waits in an empty slot of M3's ten: {seats:?}"
        );
    }
    assert!(
        seats[0] != seats[1] && seats[1] != seats[2] && seats[0] != seats[2],
        "and no two share one: {seats:?}"
    );

    // Everyone comes home.
    b.resync(two(), TWO);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(1), Some((M1, 0)), "M1's first slot again");
    assert_eq!(b.seat(2), Some((M1, 4)), "and M1's fifth slot is still the fifth");
    assert_eq!(b.seat(3), Some((M2, 0)), "M2's own is back on its own slot too");
}

#[test]
fn a_monitor_that_wakes_under_a_new_handle_is_the_same_monitor_and_grows_no_tail() {
    // Windows hands every monitor a **new HMONITOR** across a display sleep, and the
    // shell's `MonitorId` is that handle. Measured in the live log: `0x303B5` went to
    // sleep with its neighbour, one monitor woke as `0x96A014D`, then two as `0x68BA11D3`
    // and `0x96B014D`. Taken at face value every wake is an unplug of the old ids and a
    // plug of strangers, so the old workspaces are exiled into the tail and never come
    // back - which is how a user with ten fixed slots grew an eleventh and a twelfth.
    //
    // A newcomer standing exactly where a vanished monitor stood is that monitor.
    const A1: MonitorId = MonitorId(101);
    const A2: MonitorId = MonitorId(102);
    const A3: MonitorId = MonitorId(103);
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.focus(2);
    for _ in 0..4 {
        b.press(Action::WorkspaceDown);
    }
    b.born(3, 2100.0, M2);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(3), Some((M2, 4)));

    // Sleep: one monitor reports, under a new handle, where M1 stood.
    b.resync(vec![mon(A1, B1, W1, 1.0, true)], ONE);
    b.land_all(&[1, 2, 3]);
    // Wake: both, under new handles again.
    b.resync(
        vec![mon(A2, B1, W1, 1.0, true), mon(A3, B2, W2, 1.5, false)],
        TWO,
    );
    b.land_all(&[1, 2, 3]);

    assert_eq!(b.seat(1), Some((A2, 0)), "M1's first slot, under its new name");
    assert_eq!(b.seat(2), Some((A3, 0)), "M2's first slot, under its new name");
    assert_eq!(b.seat(3), Some((A3, 4)), "and M2's fifth is still the fifth");
    for m in [A2, A3] {
        let rows = b
            .layout
            .overview_rows()
            .iter()
            .filter(|r| r.monitor == m)
            .count();
        assert_eq!(rows, 10, "{m} has exactly its ten, no tail");
    }
}

fn keyed(mut m: MonitorDesc, key: &str) -> MonitorDesc {
    m.key = Some(key.into());
    m
}

#[test]
fn a_monitor_returning_under_a_new_id_at_other_bounds_gets_its_workspaces_back_by_key() {
    const A3: MonitorId = MonitorId(103);
    let mut b = Bench::new(
        vec![keyed(mon(M1, B1, W1, 1.0, true), "K1"), keyed(mon(M2, B2, W2, 1.5, false), "K2")],
        TWO,
    );
    b.born(2, 2000.0, M2);
    b.focus(2);
    for _ in 0..4 {
        b.press(Action::WorkspaceDown);
    }
    b.born(3, 2100.0, M2);
    b.land_all(&[2, 3]);
    assert_eq!(b.seat(3), Some((M2, 4)));

    b.resync(vec![keyed(mon(M1, B1, W1, 1.0, true), "K1")], ONE);
    b.land_all(&[2, 3]);
    // Back, re-arranged in Windows settings: other handle, other place.
    let moved_b = Rect::new(0.0, 1080.0, 1280.0, 720.0);
    let moved_w = Rect::new(0.0, 1080.0, 1280.0, 680.0);
    b.resync(
        vec![
            keyed(mon(M1, B1, W1, 1.0, true), "K1"),
            keyed(mon(A3, moved_b, moved_w, 1.5, false), "K2"),
        ],
        Rect::new(0.0, 0.0, 1920.0, 1800.0),
    );
    b.land_all(&[2, 3]);
    assert_eq!(b.seat(2), Some((A3, 0)));
    assert_eq!(b.seat(3), Some((A3, 4)), "its fifth slot, under its new handle");
}

#[test]
fn two_monitors_swapping_ids_on_wake_each_keep_their_own_workspaces() {
    const A1: MonitorId = MonitorId(101);
    const A2: MonitorId = MonitorId(102);
    let mut b = Bench::new(
        vec![keyed(mon(M1, B1, W1, 1.0, true), "K1"), keyed(mon(M2, B2, W2, 1.5, false), "K2")],
        TWO,
    );
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.land_all(&[1, 2]);
    b.resync(vec![], TWO);
    // Each new handle stands where the *other* one stood.
    b.resync(
        vec![keyed(mon(A1, B2, W2, 1.5, false), "K1"), keyed(mon(A2, B1, W1, 1.0, true), "K2")],
        TWO,
    );
    b.land_all(&[1, 2]);
    assert_eq!(b.seat(1), Some((A1, 0)), "K1's window follows K1, not the bounds");
    assert_eq!(b.seat(2), Some((A2, 0)), "K2's window follows K2");
}

#[test]
fn an_unplugged_monitors_workspaces_wait_in_the_primarys_empty_slots_not_past_its_ten() {
    // The owner's call after the tail grew an eleventh and a twelfth: while a monitor is
    // away its occupied workspaces sit in the primary's first **empty** slots, so the
    // primary keeps exactly ten and every guest is one `Alt+digit` away. The slot being
    // looked at is skipped - a guest never lands under the user's feet - and the tail is
    // only for when the ten are full.
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.focus(2);
    for _ in 0..4 {
        b.press(Action::WorkspaceDown);
    }
    b.born(3, 2100.0, M2);
    b.land_all(&[1, 2, 3]);
    assert_eq!(b.seat(3), Some((M2, 4)));

    b.resync(one(), ONE);
    b.land_all(&[1, 2, 3]);
    let rows = |b: &Bench, m| {
        b.layout
            .overview_rows()
            .iter()
            .filter(|r| r.monitor == m)
            .count()
    };
    assert_eq!(rows(&b, M1), 10, "the primary keeps exactly its ten");
    assert_eq!(b.seat(1), Some((M1, 0)), "the primary's own is untouched");
    assert_eq!(b.seat(2), Some((M1, 1)), "the first guest in the first empty slot");
    assert_eq!(b.seat(3), Some((M1, 2)), "the second in the next, in order");

    // A window of the primary's own lands on a slot below a guest...
    b.focus(1);
    for _ in 0..5 {
        b.press(Action::WorkspaceDown);
    }
    b.born(4, 100.0, M1);
    b.land_all(&[1, 2, 3, 4]);
    assert_eq!(b.seat(4), Some((M1, 5)));

    // ...and the guests leaving must not renumber it.
    b.resync(two(), TWO);
    b.land_all(&[1, 2, 3, 4]);
    assert_eq!(b.seat(2), Some((M2, 0)), "home, on its own slot");
    assert_eq!(b.seat(3), Some((M2, 4)), "and the fifth is still the fifth");
    assert_eq!(b.seat(4), Some((M1, 5)), "the primary's sixth did not slide up");
    assert_eq!((rows(&b, M1), rows(&b, M2)), (10, 10));
}

// ------------------------------------------------- audit 2026-11: a monitor shrinks under a float

fn shrunk() -> Vec<MonitorDesc> {
    // M2 keeps its handle and its place, at a lower resolution: 1280x720 becomes 800x600.
    vec![
        mon(M1, B1, W1, 1.0, true),
        mon(M2, Rect::new(1920.0, 0.0, 800.0, 600.0), Rect::new(1920.0, 0.0, 800.0, 560.0), 1.0, false),
    ]
}

fn float_on_m2(b: &mut Bench, id: u64) {
    b.feed(DomainEvent::WindowObserved {
        attrs: WindowAttrs { style: WS_CAPTION, ..attrs(id) },
        frame: Rect::new(2900.0, 300.0, 250.0, 200.0),
        minimized: false,
        monitor: M2,
        at_ms: 5,
    });
}

/// F-MON-2: a float parked with a hidden workspace is not moved by Windows when its
/// monitor's resolution drops; the model must fit what it will put back.
#[test]
fn a_float_on_a_hidden_workspace_of_a_shrunk_monitor_comes_back_on_it() {
    let mut b = Bench::new(two(), TWO);
    b.born(2, 2000.0, M2);
    b.lands(2);
    b.focus(2);
    float_on_m2(&mut b, 1);
    b.focus(2);
    b.press(Action::WorkspaceDown);
    b.resync(shrunk(), Rect::new(0.0, 0.0, 2720.0, 1080.0));
    b.press(Action::WorkspaceUp);
    let w2 = Rect::new(1920.0, 0.0, 800.0, 560.0);
    let r = b.rect(1).expect("the float is shown again");
    assert!(w2.contains(&r), "the float came back outside its shrunken monitor: {r:?}");
}

/// F-SHELL-6: a shown float standing where a bar now reserves the top (same monitor, same
/// bounds, a smaller work area) is moved inside the new work area, not left under the bar.
#[test]
fn a_shown_float_is_moved_out_from_under_a_band_that_now_reserves_its_place() {
    let mut b = Bench::new(two(), TWO);
    b.feed(DomainEvent::WindowObserved {
        attrs: WindowAttrs { style: WS_CAPTION, ..attrs(1) },
        frame: Rect::new(2100.0, 0.0, 250.0, 200.0),
        minimized: false,
        monitor: M2,
        at_ms: 5,
    });
    let banded = Rect::new(1920.0, 40.0, 1280.0, 640.0);
    b.resync(vec![mon(M1, B1, W1, 1.0, true), mon(M2, B2, banded, 1.0, false)], TWO);
    let r = b.rect(1).expect("the float is placed again");
    assert!(banded.contains(&r), "the float stayed under the band: {r:?}");
}

/// F-MON-3: the active monitor is per-monitor state too. A wake that hands M2 a new handle
/// must carry "the user is working on M2" over to the new name, or the next workspace verb
/// lands on the other monitor.
#[test]
fn the_active_monitor_follows_its_monitor_across_a_new_handle() {
    const N2: MonitorId = MonitorId(202);
    let mut b = Bench::new(two(), TWO);
    b.born(1, 0.0, M1);
    b.born(2, 2000.0, M2);
    b.land_all(&[1, 2]);
    b.focus(1);
    // The user clicks on M2's desktop: an unmanaged activation there moves the active monitor.
    b.feed(DomainEvent::FocusObserved { id: WindowId(99), monitor: M2, has_owner: false, at_ms: 50 });
    b.resync(vec![mon(M1, B1, W1, 1.0, true), mon(N2, B2, W2, 1.0, false)], TWO);
    b.land_all(&[1, 2]);
    b.press(Action::WorkspaceDown);
    assert!(b.parked(2), "M2 (now N2) switched its workspace");
    assert!(!b.parked(1), "M1 was not touched");
}

/// F-MON-5: a named workspace bound with `open-on-output` to a monitor that was not
/// connected at startup waits on the primary - and goes to its own monitor once that
/// monitor is plugged in (config.rs: "placed as they will be when it is").
#[test]
fn a_named_workspace_moves_to_its_monitor_when_that_monitor_arrives() {
    use niriwin::model::config::{Config, Output};
    let out = |id: MonitorId, key: &str, primary: bool| Output { name: format!("DISPLAY{}", id.0), id, primary, key: Some(key.into()), label: None };
    let mut b = Bench::new(one(), ONE);
    let cfg = Config::parse("[[workspace]]\nname = \"web\"\nopen-on-output = \"KEY-B\"\n");
    b.layout.configure(&cfg, &[out(M1, "KEY-A", true)]);
    let named_on = |b: &Bench, m| b.layout.overview_rows().iter().any(|r| r.monitor == m && r.name.as_deref() == Some("web"));
    assert!(named_on(&b, M1), "while KEY-B is absent, `web` waits on the primary");
    b.layout.set_outputs(&[out(M1, "KEY-A", true), out(M2, "KEY-B", false)]);
    b.resync(vec![keyed(mon(M1, B1, W1, 1.0, true), "KEY-A"), keyed(mon(M2, B2, W2, 1.0, false), "KEY-B")], TWO);
    assert!(named_on(&b, M2), "KEY-B arrived: `web` is on it");
    assert!(!named_on(&b, M1), "and no longer on the primary");
}

/// Live log, 2026-12-04 boot: both monitors got new handles five seconds in, and a window
/// was observed on the new handle before the `Topology` that named it. With all ten slots
/// named on both monitors that left an unnamed "11" on the bar.
#[test]
fn a_window_seen_on_a_handle_before_its_topology_grows_no_tail() {
    use niriwin::model::config::{Config, Output};
    const A1: MonitorId = MonitorId(101);
    const A2: MonitorId = MonitorId(102);
    let out = |id: MonitorId, key: &str, primary: bool| Output { name: format!("DISPLAY{}", id.0), id, primary, key: Some(key.into()), label: None };
    let mut toml = String::new();
    for key in ["KEY-A", "KEY-B"] {
        for s in 1..=10 {
            toml.push_str(&format!("[[workspace]]\nname = \"w{s}\"\nslot = {s}\nopen-on-output = \"{key}\"\n"));
        }
    }
    let mut b = Bench::new(vec![keyed(mon(M1, B1, W1, 1.0, true), "KEY-A"), keyed(mon(M2, B2, W2, 1.0, false), "KEY-B")], TWO);
    b.layout.configure(&Config::parse(&toml), &[out(M1, "KEY-A", true), out(M2, "KEY-B", false)]);
    b.born(1, 2100.0, A2);
    b.layout.set_outputs(&[out(A1, "KEY-A", true), out(A2, "KEY-B", false)]);
    b.resync(vec![keyed(mon(A1, B1, W1, 1.0, true), "KEY-A"), keyed(mon(A2, B2, W2, 1.0, false), "KEY-B")], TWO);
    b.land_all(&[1]);
    for m in [A1, A2] {
        let rows = b.layout.overview_rows().iter().filter(|r| r.monitor == m).count();
        assert_eq!(rows, 10, "{m} has exactly its ten, no tail");
    }
    let seat = b.seat(1).expect("the window is on a strip");
    assert!(seat.1 < 10, "the window is within the ten: {seat:?}");
}
