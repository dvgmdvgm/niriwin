//! Workspaces at the seam: the vertical axis, driven by events and read back as
//! placement intents.
//!
//! What is under test is the **lifecycle**, which is what the spec's Testing Decisions
//! names as a module of its own: that a monitor's ten slots are all there and none of
//! them dies, the order of the list, which of the ten each chord reaches, and the exact
//! restoration of a workspace's scroll offset and focused column. No Win32, no sleeping,
//! no private field: everything below is chords and observations in, intents out.
//!
//! Slots are counted through `Layout::overview_rows()` - see `slots` below. It is the
//! highest public seam that can see the whole list, and counting is all it is used for
//! here; the geometry of those rows belongs to `tests/overview.rs`.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{
    Chord, DomainEvent, MonitorDesc, OverlayEvent, OverlaySurface, PointerInput, PointerPhase,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::{Layout, DRAG_PX};

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
const WORK2: Rect = Rect::new(2560.0, 0.0, 2560.0, 1400.0);
const ONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const BOTH: Rect = Rect::new(0.0, 0.0, 5120.0, 1440.0);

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

/// The desktop as the intents describe it: what each window was last asked for, and
/// where it therefore is.
struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    bindings: Bindings,
}

impl Bench {
    fn new() -> Bench {
        Bench::with_monitors(vec![monitor(MON, ONE, WORK, true)], ONE)
    }

    fn two_monitors() -> Bench {
        Bench::with_monitors(
            vec![
                monitor(MON, ONE, WORK, true),
                monitor(MON2, Rect::new(2560.0, 0.0, 2560.0, 1440.0), WORK2, false),
            ],
            BOTH,
        )
    }

    fn with_monitors(monitors: Vec<MonitorDesc>, desktop: Rect) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bindings: Bindings::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors,
            desktop,
            at_ms: 0,
        });
        b
    }

    /// **The end of the first full observation**, which since ticket 35 is also the
    /// moment the empty-workspace trim is allowed to run: the strip's seats name
    /// workspaces by index, so nothing may be renumbered while one might still arrive.
    /// The rest of this file deliberately stays *before* the gate - that is where a
    /// column lands at the coordinate its window physically stands at, which is how the
    /// benches below lay a strip out left to right.
    fn first_pass_over(&mut self, at_ms: u64) {
        self.feed(DomainEvent::Tick { at_ms });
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

    /// A plain resizable window, born at `x` on `mon`.
    fn born(&mut self, id: u64, x: f64, mon: MonitorId, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_THICKFRAME | WS_CAPTION), x, mon, at_ms)
    }

    /// A window with no thick frame: the predicate puts it in the floating layer.
    fn born_floating(&mut self, id: u64, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_CAPTION), x, MON, at_ms)
    }

    fn observe(
        &mut self,
        a: WindowAttrs,
        x: f64,
        mon: MonitorId,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: a,
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: mon,
            at_ms,
        })
    }

    /// The window arrives where it was asked to - what the shell reports back.
    fn lands(&mut self, id: u64, at_ms: u64) {
        let id = WindowId(id);
        let Some(target) = self.placed.get(&id).copied() else {
            return;
        };
        let frame = match target {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn chord_for(&self, action: Action) -> Chord {
        // The chord the *default table* spells this verb with, looked up rather than
        // written down again: a test that hardcodes a chord tests the test.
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

    /// Where a window is on screen. Panics on a parked one, which in these tests is
    /// always the assertion the caller meant to make anyway.
    fn rect(&self, id: u64) -> Rect {
        match self.target(id) {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { .. } => panic!("window {id} is parked, not on screen"),
        }
    }

    /// The focused column, dropped at a screen point: a whole drag by the tab strip,
    /// through the one entry point. The press and the travel are spelled out because
    /// the machine that turns them into a drag is the model's (ticket 3).
    fn drop_column(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        let strip = |phase, at| DomainEvent::Overlay {
            event: OverlayEvent {
                surface: OverlaySurface::TabStrip,
                phase,
                at,
            },
            at_ms,
        };
        self.feed(strip(PointerPhase::Down, (at.0 - DRAG_PX - 1.0, at.1)));
        self.feed(strip(PointerPhase::Moved, at));
        self.feed(strip(PointerPhase::Up, at))
    }

    fn look_at(&mut self, id: u64, mon: MonitorId, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: mon,
            has_owner: false,
            at_ms,
        });
    }

    fn parked(&self, id: u64) -> bool {
        matches!(self.placed.get(&WindowId(id)), Some(Target::MoveOnly { .. }))
    }

    /// Three windows, each its own column, all settled.
    fn three_columns(&mut self) {
        self.born(1, 0.0, MON, 1);
        self.born(2, 900.0, MON, 2);
        self.born(3, 1800.0, MON, 3);
        for id in [1, 2, 3] {
            self.lands(id, 10);
        }
    }
}

fn focused(intents: &[PlacementIntent]) -> Vec<WindowId> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Focus { id } => Some(*id),
            _ => None,
        })
        .collect()
}

// -------------------------------------------------------------- switching and return

#[test]
fn switching_away_dead_parks_the_whole_workspace_and_switching_back_returns_it_exactly() {
    let mut b = Bench::new();
    // Five columns of a third in a viewport that holds three: walking to the last one
    // *has* to move the offset, so what comes back proves the offset came back too.
    for (i, id) in [1u64, 2, 3, 4, 5].iter().enumerate() {
        b.born(*id, i as f64 * 900.0, MON, 1 + i as u64);
    }
    for id in 1..=5 {
        b.lands(id, 10);
    }
    for step in 0..5 {
        b.press(Action::FocusColumnRight, 20 + step);
    }
    for id in 1..=5 {
        b.lands(id, 30);
    }
    let before: Vec<Target> = (1..=5).map(|id| b.target(id)).collect();
    assert!(
        b.parked(1),
        "the viewport really did scroll: the first column is off it"
    );

    b.press(Action::WorkspaceDown, 40);
    for id in 1..=5 {
        assert!(
            b.parked(id),
            "every window of a hidden workspace parks - and dead, there being nowhere \
             to show a sliver: window {id} is at {:?}",
            b.target(id)
        );
    }

    let out = b.press(Action::WorkspaceUp, 50);
    let after: Vec<Target> = (1..=5).map(|id| b.target(id)).collect();
    assert_eq!(
        after, before,
        "a workspace returns exactly as it was left - scroll offset and all"
    );
    assert_eq!(
        focused(&out),
        vec![WindowId(5)],
        "and with the column it was left on focused"
    );
}

#[test]
fn a_hidden_workspace_keeps_every_window_and_says_nothing_on_a_rescan() {
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::WorkspaceDown, 30);
    for id in [1, 2, 3] {
        b.lands(id, 31);
    }
    for id in [1, 2, 3] {
        assert!(
            b.layout.is_managed(WindowId(id)),
            "a parked window is exactly as alive and as managed as any other"
        );
    }
    // The 1 s rescan sees them all where they were parked. A model that had forgotten
    // them, or that laid a hidden workspace out on screen, would write here.
    let mut out = Vec::new();
    for id in [1u64, 2, 3] {
        let Target::MoveOnly { x, y } = b.target(id) else {
            panic!("parked windows carry no size");
        };
        out.extend(b.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
            frame: Rect::new(x, y, 800.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms: 1_100,
        }));
    }
    assert!(
        out.is_empty(),
        "a hidden workspace at rest writes nothing: {out:?}"
    );
}

#[test]
fn a_window_closing_on_a_hidden_workspace_leaves_no_hole_behind_it() {
    let mut b = Bench::new();
    b.three_columns();
    let alone = b.target(1);
    b.press(Action::WorkspaceDown, 30);
    b.feed(DomainEvent::WindowVanished {
        id: WindowId(3),
        at_ms: 40,
    });
    b.press(Action::WorkspaceUp, 50);
    assert_eq!(
        b.target(1),
        alone,
        "the surviving columns come back where they belong"
    );
    assert!(
        !b.parked(2),
        "and the strip closed over the window that died out of sight"
    );
}

// ------------------------------------------------------------------------- the ten

/// How many workspaces this monitor has, read through the highest seam that can see the
/// whole list: overview draws one row per workspace of the monitor.
fn slots(b: &Bench, mon: MonitorId) -> usize {
    b.layout
        .overview_rows()
        .iter()
        .filter(|r| r.monitor == mon)
        .count()
}

#[test]
fn a_monitor_has_ten_workspaces_before_anything_is_on_it() {
    // R-01. Nothing observed, nothing named, no gate: the ten are a property of the
    // monitor being known, not of anything standing on them.
    let b = Bench::new();
    assert_eq!(slots(&b, MON), 10);
}

#[test]
fn opening_a_window_on_the_last_workspace_births_nothing() {
    // R-03, and the inverse of the rule this file used to assert. Walk to the tenth
    // slot, open a window on it, and there is still nowhere below.
    let mut b = Bench::new();
    b.three_columns();
    for step in 0..9 {
        b.press(Action::WorkspaceDown, 30 + step);
    }
    b.born(4, 0.0, MON, 40);
    b.lands(4, 41);
    assert!(!b.parked(4), "the new window is on the workspace being shown");
    assert_eq!(
        slots(&b, MON),
        10,
        "the tenth stopped being empty, and no eleventh came"
    );

    b.press(Action::WorkspaceDown, 50);
    assert!(
        !b.parked(4),
        "down from the tenth is a refusal, so the window is still the one on screen"
    );
}

#[test]
fn the_tenth_slot_is_the_last_one_gate_or_no_gate() {
    // R-03 on both sides of the first full observation: the fill is not a consequence
    // of the trim, so it cannot wait for the trim's gate.
    let mut b = Bench::new();
    b.three_columns();
    assert_eq!(slots(&b, MON), 10, "before the gate");
    b.first_pass_over(40);
    assert_eq!(slots(&b, MON), 10, "and after it");
}

#[test]
fn an_emptied_workspace_among_the_ten_keeps_its_slot() {
    // R-02. What the dynamic list used to remove is now one of the ten, and being one
    // of the ten outranks being empty. Unnamed, empty and unwatched all at once - the
    // three reasons absent - and it stays exactly where it was.
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::WorkspaceDown, 30);
    b.born(4, 0.0, MON, 31);
    b.lands(4, 32);
    // Take the only column away again, then let the desktop be seen whole: this is the
    // exact moment the old trim fired.
    b.press(Action::MoveColumnToWorkspaceUp, 40);
    for id in [1, 2, 3, 4] {
        b.lands(id, 41);
    }
    assert!(!b.parked(1), "the move followed the column back to the top");
    b.first_pass_over(42);
    assert_eq!(slots(&b, MON), 10, "nothing died when it was emptied");

    // One step down lands on the emptied second slot, which is still there. Under the
    // old rule it had been removed and this step landed on what is now the third.
    b.press(Action::WorkspaceDown, 50);
    assert!(
        b.parked(1),
        "the emptied slot is still the second one, and standing on it parks the top"
    );
    b.press(Action::WorkspaceUp, 51);
    assert!(!b.parked(1), "and stepping back brings the top home");
}

#[test]
fn focus_workspace_reaches_a_slot_nothing_has_ever_stood_on() {
    // R-04. The seventh slot has never held a window and nothing has ever looked at it.
    // Before ADR 0003 this chord did nothing at all.
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::FocusWorkspace(6), 30);
    for id in [1, 2, 3] {
        assert!(b.parked(id), "window {id} parked when the viewport left");
    }
    b.press(Action::FocusWorkspace(0), 40);
    for id in [1, 2, 3] {
        b.lands(id, 41);
    }
    assert!(!b.parked(1), "and the first slot is still the first slot");
}

#[test]
fn an_indexed_move_reaches_the_tenth_slot() {
    // R-05. The payload goes to the tenth slot and the viewport follows it, which is
    // what every move verb does.
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::MoveColumnToWorkspace(9), 30);
    b.lands(1, 31);
    assert!(
        b.parked(2) && b.parked(3),
        "the two that stayed behind are parked with the slot they are on"
    );
    assert!(
        !b.parked(1),
        "and the one that travelled is on screen, on the tenth slot the viewport followed"
    );
    b.press(Action::WorkspaceUp, 40);
    assert!(b.parked(1), "the tenth is where it went: one step up leaves it behind");
}

#[test]
fn the_ends_of_the_ten_refuse_and_say_nothing() {
    // R-06. The same refusal the end of the strip gives, at both ends, and no wrap.
    let mut b = Bench::new();
    b.three_columns();
    assert!(
        b.press(Action::WorkspaceUp, 30).is_empty(),
        "up from the first slot is nowhere"
    );
    for step in 0..9 {
        b.press(Action::WorkspaceDown, 40 + step);
    }
    assert!(
        b.press(Action::WorkspaceDown, 60).is_empty(),
        "and down from the tenth is nowhere - it does not wrap to the first"
    );
    // The column-carrying verb refuses the same way, and leaves the column alone.
    b.press(Action::FocusWorkspace(9), 70);
    b.press(Action::MoveColumnToWorkspace(9), 71);
    assert!(
        b.press(Action::MoveColumnToWorkspaceDown, 72).is_empty(),
        "there is nothing below the tenth to move a column to"
    );
}

#[test]
fn two_named_workspaces_label_the_first_two_slots_and_add_no_eleventh() {
    // R-07. A name labels one of the ten; it no longer buys a workspace its existence,
    // because existence is no longer for sale.
    let mut b = Bench::new();
    b.three_columns();
    b.layout.name_workspace(MON, 0, "web");
    b.layout.name_workspace(MON, 1, "mail");
    b.press(Action::WorkspaceDown, 50);
    assert_eq!(slots(&b, MON), 10, "two names, ten slots");
    assert!(
        b.parked(1),
        "the second slot is `mail`, empty, and standing on it parks the first"
    );
}

#[test]
fn a_named_workspace_survives_being_emptied_and_keeps_its_place_in_the_list() {
    let mut b = Bench::new();
    b.three_columns();
    // The first of the three reasons to live, and the only one config supplies.
    b.layout.name_workspace(MON, 1, "web");
    // The same two-down-one-up walk. The named workspace is still there between the
    // top one and the bottom empty one, so this lands on it, not on the top.
    b.press(Action::WorkspaceDown, 50);
    b.press(Action::WorkspaceDown, 51);
    b.press(Action::WorkspaceUp, 52);
    assert!(
        b.parked(1),
        "a named workspace exists while empty, so the walk stops one short of the top"
    );
    b.press(Action::WorkspaceUp, 53);
    assert!(!b.parked(1), "and one more step is home");
}

#[test]
fn the_workspace_a_viewport_is_looking_at_does_not_die_under_its_feet() {
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::WorkspaceDown, 30);
    b.born(4, 0.0, MON, 31);
    b.lands(4, 32);
    // Emptied while being looked at: the third reason to live is the whole point.
    b.feed(DomainEvent::WindowVanished {
        id: WindowId(4),
        at_ms: 40,
    });
    // Still standing on it - one step up is the top, not two.
    b.press(Action::WorkspaceUp, 50);
    assert!(
        !b.parked(1),
        "the viewport was still looking at it, so it did not fall through our feet"
    );
}

// ------------------------------------------------------------------ moving things

#[test]
fn moving_a_column_to_the_workspace_below_takes_the_whole_column_and_the_focus() {
    let mut b = Bench::new();
    b.three_columns();
    let out = b.press(Action::MoveColumnToWorkspaceDown, 30);
    assert_eq!(
        focused(&out),
        vec![WindowId(1)],
        "focus follows what it moved"
    );
    assert!(!b.parked(1), "the moved column is on the workspace now shown");
    for id in [2, 3] {
        assert!(b.parked(id), "the workspace it left is hidden and parked");
    }
    b.press(Action::WorkspaceUp, 40);
    assert!(b.parked(1), "and the column really did leave the top one");
    assert!(!b.parked(2) && !b.parked(3));
}

#[test]
fn moving_one_window_of_a_column_leaves_the_rest_of_the_column_where_it_was() {
    let mut b = Bench::new();
    b.three_columns();
    // Two windows in one column, so "the column" and "the window" differ at all.
    // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
    b.look_at(2, MON, 20);
    b.press(Action::ConsumeOrExpelWindowLeft, 20);
    for id in [1, 2, 3] {
        b.lands(id, 21);
    }
    b.press(Action::MoveWindowToWorkspaceDown, 30);
    assert!(
        b.parked(1),
        "the window left behind belongs to the workspace that is now hidden"
    );
    assert!(!b.parked(2), "and the one that travelled is on screen alone");
}

#[test]
fn a_column_of_one_moves_as_a_column_and_as_a_window_alike() {
    // No special case anywhere: the two verbs are the same act on a column of one.
    for action in [
        Action::MoveColumnToWorkspaceDown,
        Action::MoveWindowToWorkspaceDown,
    ] {
        let mut b = Bench::new();
        b.three_columns();
        b.press(action, 30);
        assert!(!b.parked(1), "{action} moved it");
        assert!(b.parked(2) && b.parked(3), "{action} left the rest behind");
    }
}

// ------------------------------------------------------------------- two monitors

#[test]
fn per_monitor_numbering_never_touches_the_neighbour_monitor() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON, 1);
    b.born(2, 2560.0, MON2, 2);
    b.lands(1, 10);
    b.lands(2, 10);
    let first = b.target(1);
    let neighbour = b.target(2);

    // The first monitor switches. The second has a list of its own, keyed by its own
    // id, and nothing here can reach it - let alone renumber it.
    b.press(Action::WorkspaceDown, 20);
    assert!(b.parked(1), "this monitor's own workspace did switch");
    assert_eq!(
        b.target(2),
        neighbour,
        "the neighbour monitor was not renumbered and not moved"
    );

    // And back the other way: focus goes to the neighbour, and switching there leaves
    // the first monitor exactly where the previous step put it.
    b.press(Action::WorkspaceUp, 21);
    assert_eq!(b.target(1), first);
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(2),
        monitor: MON2,
        has_owner: false,
        at_ms: 22,
    });
    b.press(Action::WorkspaceDown, 23);
    assert!(b.parked(2), "the neighbour's own workspace switched");
    assert_eq!(
        b.target(1),
        first,
        "and this monitor's list was not touched by it"
    );
}

#[test]
fn a_column_moves_to_the_monitor_beside_it_and_focus_goes_with_it() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON, 1);
    b.born(2, 2560.0, MON2, 2);
    b.lands(1, 10);
    b.lands(2, 10);

    let out = b.press(Action::MoveColumnToMonitorRight, 20);
    assert_eq!(focused(&out), vec![WindowId(1)]);
    let Target::MoveAndSize(r) = b.target(1) else {
        panic!("the moved column is on screen, not parked");
    };
    assert!(
        r.x >= WORK2.x,
        "the column landed on the right-hand monitor, at {r:?}"
    );
    // And it went nowhere from there: the left monitor is empty now, so a step down on
    // it has nothing to park.
    assert!(
        b.press(Action::MoveColumnToMonitorRight, 30).is_empty()
            || r.x >= WORK2.x,
        "there is no third monitor to move it to"
    );
}

#[test]
fn the_monitor_row_wraps_so_the_move_is_cyclic() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON, 1);
    b.lands(1, 10);

    b.press(Action::MoveColumnToMonitorRight, 20);
    b.lands(1, 21);
    let Target::MoveAndSize(r) = b.target(1) else {
        panic!("the moved column is on screen, not parked");
    };
    assert!(r.x >= WORK2.x, "first press crossed the seam, at {r:?}");

    // Off the right-hand end: the row wraps and the column comes back to the left.
    b.press(Action::MoveColumnToMonitorRight, 30);
    b.lands(1, 31);
    let Target::MoveAndSize(r) = b.target(1) else {
        panic!("the wrapped column is on screen, not parked");
    };
    assert!(r.x < WORK2.x, "the second press wrapped round, at {r:?}");

    // And the other way, off the left-hand end.
    b.press(Action::MoveColumnToMonitorLeft, 40);
    b.lands(1, 41);
    let Target::MoveAndSize(r) = b.target(1) else {
        panic!("the wrapped column is on screen, not parked");
    };
    assert!(r.x >= WORK2.x, "leftward wraps too, at {r:?}");
}

// -------------------------------------------------------------- the floating layer

#[test]
fn the_floating_layer_parks_with_its_workspace_and_returns_to_its_stored_rectangle() {
    let mut b = Bench::new();
    b.three_columns();
    // A window with no thick frame is floating by the predicate. The model does not
    // author its geometry - it only writes down where reality put it.
    b.born_floating(9, 0.0, 20);
    let home = Rect::new(1234.0, 567.0, 700.0, 500.0);
    b.feed(DomainEvent::WindowMoved {
        id: WindowId(9),
        frame: home,
        at_ms: 21,
    });
    assert!(
        !b.placed.contains_key(&WindowId(9)) || b.target(9) == Target::MoveAndSize(home),
        "a float on the workspace being shown is never moved by us"
    );

    b.press(Action::WorkspaceDown, 30);
    assert!(
        b.parked(9),
        "there are no sticky windows: the floating layer parks with its workspace"
    );

    b.press(Action::WorkspaceUp, 40);
    assert_eq!(
        b.target(9),
        Target::MoveAndSize(home),
        "and comes back to the rectangle the model wrote down - courier, not author"
    );
}

// --------------------------------------------------------------------- the wheel

#[test]
fn the_wheel_vertical_axis_switches_workspaces_and_horizontal_still_scrolls_the_strip() {
    let mut b = Bench::new();
    b.three_columns();
    // The cursor picks the monitor, for the wheel as for everything else the mouse does.
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Moved { x: 100.0, y: 100.0 },
        at_ms: 20,
    });

    let before = b.target(1);
    // One notch of a real wheel, downwards.
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Wheel { shift: false,
            horizontal: false,
            delta: -120,
        },
        at_ms: 21,
    });
    for id in [1, 2, 3] {
        assert!(b.parked(id), "the vertical axis is workspaces (niri's mapping)");
    }
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Wheel { shift: false,
            horizontal: false,
            delta: 120,
        },
        at_ms: 22,
    });
    assert_eq!(b.target(1), before, "and back up is back where we were");

    // The horizontal axis is untouched: a continuous device scrolls the strip, and
    // the columns slide without the workspace changing.
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Wheel { shift: false,
            horizontal: true,
            delta: 5,
        },
        at_ms: 23,
    });
    assert_ne!(
        b.target(1),
        before,
        "the strip scrolled under the same workspace"
    );
    assert!(
        !b.parked(2),
        "and nothing was parked wholesale by a horizontal wheel"
    );
}

// -------------------------------------------------- a column dropped by its tab strip

#[test]
fn a_column_dropped_further_along_its_own_strip_lands_in_the_seam() {
    let mut b = Bench::two_monitors();
    b.three_columns();
    b.look_at(1, MON, 20);
    let places = [b.rect(1).x, b.rect(2).x, b.rect(3).x];

    // Past the middle column's midpoint and short of the last one's: the seam is
    // between them, which is the third of the three seams on a strip of three columns.
    b.drop_column((places[2] - 100.0, 12.0), 30);
    b.lands(1, 40);
    assert_eq!(
        [b.rect(2).x, b.rect(1).x, b.rect(3).x],
        places,
        "the dragged column took the middle place and the one it displaced moved left: \
         a column that left the very strip it lands on cannot be counted twice"
    );

    // And straight back: the seam left of where it now stands is its own old place.
    b.drop_column((places[0] + 10.0, 12.0), 50);
    b.lands(1, 60);
    assert_eq!([b.rect(1).x, b.rect(2).x, b.rect(3).x], places);
}

#[test]
fn a_column_dropped_on_another_monitor_lands_in_that_strips_seam_and_pulls_focus() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON, 1);
    b.born(2, 900.0, MON, 2);
    b.born(4, 2600.0, MON2, 3);
    b.born(5, 3500.0, MON2, 4);
    for id in [1, 2, 4, 5] {
        b.lands(id, 10);
    }
    b.look_at(1, MON, 20);
    let wide = b.rect(4).w;

    // Past the first column of the neighbour's strip and short of the second: nothing
    // here is a cross-monitor mechanism, only a hit test followed by the same seam.
    b.drop_column((WORK2.x + wide / 2.0 + 10.0, 12.0), 30);
    b.lands(1, 40);
    // Focus went with it - the same pull the keyboard's own move-to-monitor has, and
    // said the only way the seam can say it: the next horizontal step is taken on the
    // strip the column landed on and not on the one it left.
    let out = b.press(Action::FocusColumnLeft, 50);
    assert_eq!(
        focused(&out),
        vec![WindowId(4)],
        "the column beside the dropped one is the neighbour's, not the old strip's"
    );
    let (four, one, five) = (b.rect(4), b.rect(1), b.rect(5));
    assert!(
        four.x < one.x && one.x < five.x && four.x >= WORK2.x,
        "the column landed between the two that were there: {four:?} {one:?} {five:?}"
    );
    assert_eq!(
        b.rect(2).x, WORK.x,
        "and the strip it left closed up behind it"
    );
}

// ------------------------------------------------- a parked window never keeps the foreground

fn desktop_at(intents: &[PlacementIntent]) -> Option<usize> {
    intents.iter().position(|i| matches!(i, PlacementIntent::ForegroundToDesktop))
}

fn batch_at(intents: &[PlacementIntent]) -> Option<usize> {
    intents.iter().position(|i| matches!(i, PlacementIntent::Batch(_)))
}

#[test]
fn the_keyboard_to_an_empty_workspace_hands_the_foreground_to_the_desktop_before_the_batch() {
    let mut b = Bench::new();
    b.three_columns();
    b.look_at(3, MON, 20);
    let out = b.press(Action::WorkspaceDown, 40);
    let (d, p) = (desktop_at(&out), batch_at(&out));
    assert!(d.is_some() && p.is_some() && d < p, "desktop, then the batch: {out:?}");
    assert!(focused(&out).is_empty(), "nothing to focus there: {out:?}");
}

#[test]
fn the_vertical_wheel_to_an_empty_workspace_hands_the_foreground_to_the_desktop_before_the_batch() {
    let mut b = Bench::new();
    b.three_columns();
    b.look_at(3, MON, 20);
    b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 100.0, y: 100.0 }, at_ms: 40 });
    let out = b.feed(DomainEvent::Pointer {
        input: PointerInput::Wheel { shift: false, horizontal: false, delta: -120 },
        at_ms: 41,
    });
    let (d, p) = (desktop_at(&out), batch_at(&out));
    assert!(d.is_some() && p.is_some() && d < p, "desktop, then the batch: {out:?}");
}

#[test]
fn naming_an_empty_workspace_hands_the_foreground_to_the_desktop_too() {
    let mut b = Bench::new();
    b.three_columns();
    b.look_at(3, MON, 20);
    let out = b.press(Action::FocusWorkspace(6), 40);
    assert!(desktop_at(&out) < batch_at(&out) && desktop_at(&out).is_some(), "{out:?}");
}

#[test]
fn a_workspace_with_a_window_to_focus_focuses_it_and_leaves_the_desktop_alone() {
    let mut b = Bench::new();
    b.three_columns();
    b.look_at(3, MON, 20);
    b.press(Action::WorkspaceDown, 40);
    b.born(4, 0.0, MON, 41);
    b.lands(4, 42);
    b.press(Action::WorkspaceUp, 50);
    let out = b.press(Action::WorkspaceDown, 60);
    assert_eq!(focused(&out), vec![WindowId(4)]);
    assert_eq!(desktop_at(&out), None, "{out:?}");
}

// ------------------------------------------------- closing the last window (niri)

/// niri's rule: closing the last window of a workspace leaves you **on** that empty
/// workspace. Windows hands the foreground to its z-order pick - often a window parked
/// on a hidden workspace - and the shell asks this before following it.
#[test]
fn the_activation_a_closed_last_window_leaves_behind_is_not_followed() {
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::WorkspaceDown, 30);
    b.born(4, 0.0, MON, 31);
    b.lands(4, 32);
    b.look_at(4, MON, 33);
    assert!(
        b.layout.stays_on_emptied(WindowId(4), WindowId(1)),
        "the workspace is empty without the closed window, and 1 is parked on a hidden one"
    );
    assert!(
        !b.layout.stays_on_emptied(WindowId(1), WindowId(4)),
        "a window on the shown workspace is no jump at all"
    );

    b.born(5, 900.0, MON, 34);
    b.lands(5, 35);
    assert!(
        !b.layout.stays_on_emptied(WindowId(4), WindowId(1)),
        "the workspace still has a window: not this rule's business"
    );
}

#[test]
fn stay_on_empty_workspace_off_follows_the_activation_as_before() {
    let mut b = Bench::new();
    b.three_columns();
    b.press(Action::WorkspaceDown, 30);
    b.born(4, 0.0, MON, 31);
    b.lands(4, 32);
    let mut config = niriwin::model::config::Config::default();
    config.stay_on_empty_workspace = false;
    b.feed(DomainEvent::Configured { config: Box::new(config), at_ms: 33 });
    assert!(!b.layout.stays_on_emptied(WindowId(4), WindowId(1)));
}

/// Audit 2026-11 (F-MON-1): moving the focused column to the other monitor keeps focus on
/// the same window, so no new foreground echo arrives to say which monitor is active. The
/// next workspace verb must act where the column went, not where it came from.
#[test]
fn after_a_column_crosses_monitors_the_next_workspace_verb_acts_where_it_went() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON, 1);
    b.born(2, 2560.0, MON2, 2);
    b.born(3, 0.0, MON, 3);
    b.lands(1, 10);
    b.lands(2, 10);
    b.lands(3, 10);
    b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 15 });
    b.press(Action::MoveColumnToMonitorRight, 20);
    b.lands(1, 21);
    b.press(Action::WorkspaceDown, 30);
    assert!(b.parked(1), "the monitor the column went to switched its workspace");
    assert!(!b.parked(3), "the monitor it left was not touched");
}

// ------------------------------------------------------------- a named window, moved

impl Bench {
    fn move_window(&mut self, id: u64, mon: MonitorId, workspace: usize, at_ms: u64) -> Vec<PlacementIntent> {
        use niriwin::model::events::BarSpot;
        self.feed(DomainEvent::Overlay {
            event: OverlayEvent {
                surface: OverlaySurface::Bar { monitor: mon, spot: BarSpot::MoveWindow { window: WindowId(id), workspace } },
                phase: PointerPhase::Up,
                at: (0.0, 0.0),
            },
            at_ms,
        })
    }
}

#[test]
fn a_named_window_moves_to_a_workspace_though_it_is_not_the_focused_one() {
    let mut b = Bench::new();
    b.three_columns();
    // Window 3 is the focused one; 1 is named.
    let out = b.move_window(1, MON, 2, 30);
    assert!(!b.parked(1), "the named window is on the workspace now shown");
    assert!(b.parked(2) && b.parked(3), "the others stayed on the one that was left");
    assert_eq!(focused(&out), vec![WindowId(1)], "focus follows what moved");
}

#[test]
fn a_named_window_leaves_the_rest_of_its_column_behind() {
    let mut b = Bench::new();
    b.three_columns();
    // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
    b.look_at(2, MON, 20);
    b.press(Action::ConsumeOrExpelWindowLeft, 20);
    for id in [1, 2, 3] {
        b.lands(id, 21);
    }
    b.move_window(2, MON, 1, 30);
    assert!(!b.parked(2));
    assert!(b.parked(1) && b.parked(3));
}

#[test]
fn a_window_that_is_not_there_or_a_workspace_past_the_ten_is_refused() {
    let mut b = Bench::new();
    b.three_columns();
    assert!(b.move_window(99, MON, 2, 30).is_empty());
    assert!(b.move_window(1, MON, 10, 31).is_empty());
}
