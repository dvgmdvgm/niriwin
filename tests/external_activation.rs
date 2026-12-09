//! External activation at the seam: the active monitor, and everything the
//! observed-focus event moves.
//!
//! Reality authors who holds the foreground. The model authors what the next keystroke
//! is counted from - and, since ticket 33, *which screen* it is counted on. The one new
//! piece of state is the **active monitor**, and it cannot be derived: the model does
//! not remember foreign windows, so it can never be asked which monitor one is on.
//!
//! Everything below is events in and intents out. No private field is read, nothing
//! sleeps, and no Win32 name appears.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::{Layout, Seat};
use niriwin::model::width::{AssignedWidth, WidthPreset};

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const ONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const TWO: Rect = Rect::new(2560.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
const WORK2: Rect = Rect::new(2560.0, 0.0, 2560.0, 1400.0);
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

/// A seat with no executable claim on it - the shape that says nothing about which
/// program owned the handle, and is therefore believed by whoever answers to it.
fn seat(id: u64, m: MonitorId, ws: usize, column: usize, entry_x: f64) -> Seat {
    Seat {
        window: WindowId(id),
        monitor: m,
        workspace: ws,
        column,
        entry_x,
        width: Some(AssignedWidth::Preset(WidthPreset::OneThird)),
        exe: None,
        fullscreen: false,
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    bindings: Bindings,
    clock: u64,
}

impl Bench {
    fn new() -> Bench {
        Bench::with_monitors(vec![monitor(MON, ONE, WORK, true)], ONE)
    }

    fn two_monitors() -> Bench {
        Bench::with_monitors(
            vec![
                monitor(MON, ONE, WORK, true),
                monitor(MON2, TWO, WORK2, false),
            ],
            BOTH,
        )
    }

    fn with_monitors(monitors: Vec<MonitorDesc>, desktop: Rect) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bindings: Bindings::new(),
            clock: 0,
        };
        b.feed(DomainEvent::Topology {
            monitors,
            desktop,
            at_ms: 0,
        });
        b
    }

    fn at(&mut self) -> u64 {
        self.clock += 1;
        self.clock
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

    /// **The end of the first full observation.** The startup rescan is a full pass
    /// that finishes by dispatching a tick, so this is that moment and no other.
    fn first_pass_over(&mut self) {
        let at_ms = self.at();
        self.feed(DomainEvent::Tick { at_ms });
    }

    fn born(&mut self, id: u64, x: f64, mon: MonitorId) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_THICKFRAME | WS_CAPTION), x, mon)
    }

    /// No thick frame: the predicate sends it to the floating layer.
    fn born_floating(&mut self, id: u64, x: f64, mon: MonitorId) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_CAPTION), x, mon)
    }

    fn observe(&mut self, a: WindowAttrs, x: f64, mon: MonitorId) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::WindowObserved {
            attrs: a,
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: mon,
            at_ms,
        })
    }

    /// The window arrives where it was asked to - what the shell reports back.
    fn lands(&mut self, id: u64) {
        let id = WindowId(id);
        let Some(target) = self.placed.get(&id).copied() else {
            return;
        };
        let frame = match target {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        let at_ms = self.at();
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    /// Reality gave this window the foreground.
    fn activate(&mut self, id: u64, mon: MonitorId) -> Vec<PlacementIntent> {
        self.activation(id, mon, false)
    }

    fn activation(&mut self, id: u64, mon: MonitorId, has_owner: bool) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: mon,
            has_owner,
            at_ms,
        })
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
        let at_ms = self.at();
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    fn target(&self, id: u64) -> Target {
        self.placed[&WindowId(id)]
    }

    fn parked(&self, id: u64) -> bool {
        matches!(self.placed.get(&WindowId(id)), Some(Target::MoveOnly { .. }))
    }

    /// Where this window sits, read the way the persistent strip reads it: monitor,
    /// workspace and column. The **only** way to ask "which workspace" and "which
    /// column" - every window of a hidden workspace is dead-parked at the same
    /// coordinate, and two windows of one column share a rectangle.
    fn place(&self, id: u64) -> Option<(MonitorId, usize, usize)> {
        self.layout
            .seats()
            .into_iter()
            .find(|s| s.window == WindowId(id))
            .map(|s| (s.monitor, s.workspace, s.column))
    }

    /// The strip's order, read off the desktop: the ids of the windows that are on
    /// screen, left to right. A column's place is the only thing under test here.
    fn order(&self) -> Vec<u64> {
        let mut on: Vec<(f64, u64)> = self
            .placed
            .iter()
            .filter_map(|(id, t)| match t {
                Target::MoveAndSize(r) => Some((r.x, id.0)),
                Target::MoveOnly { .. } => None,
            })
            .collect();
        on.sort_by(|a, b| a.0.total_cmp(&b.0));
        on.into_iter().map(|(_, id)| id).collect()
    }
}

fn focused(intents: &[PlacementIntent]) -> Vec<u64> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Focus { id } => Some(id.0),
            _ => None,
        })
        .collect()
}

// ------------------------------------------------------------------ the active monitor

#[test]
fn an_activation_moves_the_active_monitor_and_the_next_verb_is_addressed_there() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON);
    b.born(2, 2560.0, MON2);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);

    // The user clicked the window on the second monitor. A verb that names no column -
    // switching workspaces - is addressed to the screen they are on, and to no other.
    b.activate(2, MON2);
    b.press(Action::WorkspaceDown);
    assert!(b.parked(2), "the second monitor's workspace switched");
    assert!(
        !b.parked(1),
        "and the first monitor's did not: the verb was addressed to one screen"
    );

    // Back the other way, with nothing but an activation to move it.
    b.activate(1, MON);
    b.press(Action::WorkspaceDown);
    assert!(b.parked(1), "the first monitor's workspace switched now");
}

#[test]
fn activating_a_dialog_moves_nothing() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON);
    b.born(2, 2560.0, MON2);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);
    b.activate(1, MON);

    // A message box the application centred on the second monitor. It has an owner, so
    // it is not where the user is working, and it drags neither the keyboard...
    b.activation(77, MON2, true);
    b.press(Action::WorkspaceDown);
    assert!(
        b.parked(1) && !b.parked(2),
        "the verb still went to the monitor the user was working on"
    );

    // ...nor the next new window.
    b.press(Action::WorkspaceUp);
    b.lands(1);
    b.born(3, 4000.0, MON2);
    b.lands(3);
    assert_eq!(
        b.order(),
        vec![1, 3, 2],
        "the newborn was born beside the active column, not beside the dialog"
    );
}

#[test]
fn activating_an_unmanaged_window_moves_the_monitor_while_the_column_stays() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.born(3, 2560.0, MON2);
    b.first_pass_over();
    for id in [1, 2, 3] {
        b.lands(id);
    }
    b.activate(2, MON);

    // A window the model has never seen - a console, an installer, anything refused.
    let out = b.activate(404, MON2);
    assert!(
        out.is_empty(),
        "nothing on the strip moved for a window that is not on it: {out:?}"
    );

    // The active monitor moved all the same: the verb lands on the second screen.
    b.press(Action::WorkspaceDown);
    assert!(b.parked(3), "the second monitor's workspace switched");
    assert!(!b.parked(2), "the first monitor's did not");

    // And the column did not move with it. Back on the first monitor, the verb that
    // does name a column still counts from the one the user left focus on.
    b.activate(2, MON);
    let out = b.press(Action::FocusColumnLeft);
    assert_eq!(focused(&out), vec![1], "focus was still on the second column");
}

// ------------------------------------------------------------------ brought into view

#[test]
fn an_activated_window_on_a_hidden_workspace_is_brought_into_view() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);
    b.activate(1, MON);

    // The first column goes to the workspace below and the viewport follows it there,
    // leaving the second window on a workspace nobody is looking at.
    b.press(Action::MoveWindowToWorkspaceDown);
    b.lands(1);
    b.lands(2);
    assert!(b.parked(2), "the workspace it was left on is hidden now");

    // `Alt+Tab` to it. Nothing else asked for the workspace to change - the window is
    // brought into view by the reason it was parked, not by a rule of its own.
    b.activate(2, MON);
    b.lands(1);
    b.lands(2);
    assert!(!b.parked(2), "the activated window is on screen");
    assert!(b.parked(1), "and the workspace it came from is hidden");

    // The keyboard counts from it, too: a verb naming no column finds the one here.
    let before = b.target(2);
    b.press(Action::WidthWider);
    b.lands(2);
    assert_ne!(
        b.target(2),
        before,
        "the verb addressed the column the user was brought to"
    );
}

#[test]
fn an_activated_column_off_the_viewport_is_scrolled_to() {
    let mut b = Bench::new();
    // Five columns of a third on a viewport that holds three: the last two are parked
    // off the right-hand edge until something scrolls to them.
    for i in 0..5u64 {
        b.born(i + 1, i as f64 * 100.0, MON);
    }
    b.first_pass_over();
    for id in 1..=5 {
        b.lands(id);
    }
    assert!(b.parked(5), "the last column really did start off the edge");

    b.activate(5, MON);
    for id in 1..=5 {
        b.lands(id);
    }
    assert!(
        !b.parked(5),
        "the minimal scroll brought the activated column into view"
    );
}

#[test]
fn an_activated_tab_becomes_the_visible_one() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);
    b.activate(1, MON);
    // One column of two windows, shown as tabs: exactly one of them is on the desktop.
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight);
    b.press(Action::ConsumeOrExpelWindowLeft);
    b.press(Action::ToggleTabbed);
    for id in [1, 2] {
        b.lands(id);
    }
    assert!(
        b.parked(2) ^ b.parked(1),
        "a tabbed column shows exactly one of its windows"
    );

    let hidden = if b.parked(2) { 2 } else { 1 };
    b.activate(hidden, MON);
    for id in [1, 2] {
        b.lands(id);
    }
    assert!(
        !b.parked(hidden),
        "the activated tab is the visible one now - the reason it was parked, undone"
    );
}

// ---------------------------------------------------------------------- idempotence

#[test]
fn the_same_activation_replayed_produces_no_second_intent() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.born_floating(9, 300.0, MON);
    b.first_pass_over();
    for id in [1, 2, 9] {
        b.lands(id);
    }

    // A column: the first activation may move the strip, the second must be silent.
    let first = b.activate(2, MON);
    for id in [1, 2, 9] {
        b.lands(id);
    }
    let again = b.activate(2, MON);
    assert!(
        again.is_empty(),
        "the same activation said twice is not a second activation: {again:?}\n\
         (the first said {first:?})"
    );

    // A float raises the whole layer. Replaying that is silent too.
    b.activate(9, MON);
    let again = b.activate(9, MON);
    assert!(again.is_empty(), "and the layer was not raised twice: {again:?}");

    // And a window nobody manages, which never had anything to say.
    b.activate(404, MON);
    assert!(b.activate(404, MON).is_empty());
}

// ------------------------------------------------------------------------- overview

#[test]
fn inside_overview_an_activation_is_only_recorded() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON);
    b.born(2, 2560.0, MON2);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);
    b.activate(1, MON);
    b.press(Action::ToggleOverview);
    let before: Vec<Target> = [1, 2].iter().map(|id| b.target(*id)).collect();

    // A background application raised itself on the other monitor. Overview's contract
    // is that the strip stands still, and that a session is closed by the user only.
    let out = b.activate(2, MON2);
    assert!(
        out.is_empty(),
        "nothing moved and nothing closed inside overview: {out:?}"
    );
    assert!(b.layout.overview_open(), "the session is still up");
    let after: Vec<Target> = [1, 2].iter().map(|id| b.target(*id)).collect();
    assert_eq!(before, after, "no window was written to");

    // Recorded, though: it is the active monitor the moment the session ends.
    b.press(Action::ToggleOverview);
    for id in [1, 2] {
        b.lands(id);
    }
    b.press(Action::WorkspaceDown);
    assert!(b.parked(2), "the verb was addressed to the recorded monitor");
    assert!(!b.parked(1));
}

// ------------------------------------------------------ the first-full-observation gate

#[test]
fn before_the_gate_a_column_lands_where_its_window_physically_stands() {
    let mut b = Bench::new();
    // The startup rescan, in the order `EnumWindows` happens to return them - which is
    // not the order they sit on the desktop in.
    b.born(1, 1800.0, MON);
    b.born(2, 0.0, MON);
    b.born(3, 900.0, MON);
    for id in [1, 2, 3] {
        b.lands(id);
    }
    assert_eq!(
        b.order(),
        vec![2, 3, 1],
        "the strip's order is the desktop's own left-to-right order"
    );
}

#[test]
fn after_the_gate_a_newborn_lands_to_the_right_of_the_active_column() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);
    b.activate(1, MON);

    // Physically it opens at the far right of the desktop - which is exactly what the
    // rule the gate narrowed would have believed. The user is in column 1.
    b.born(3, 2400.0, MON);
    b.lands(3);
    assert_eq!(
        b.order(),
        vec![1, 3, 2],
        "the newborn appeared where the user is looking, not where it opened"
    );

    // Focus moves; the next newborn follows it, and no coordinate was consulted. The
    // strip is [1, 3, 4, 2] now, and four columns of a third do not fit a viewport that
    // holds three - so the one on the far side of the newborn is the one that parks.
    b.press(Action::FocusColumnRight);
    b.born(4, 0.0, MON);
    for id in [1, 2, 3, 4] {
        b.lands(id);
    }
    assert_eq!(b.order(), vec![1, 3, 4]);
    assert!(b.parked(2), "and column 2 is past the newborn, off the edge");
}

#[test]
fn after_the_gate_a_newborn_lands_on_the_active_monitor() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON);
    b.born(2, 2560.0, MON2);
    b.first_pass_over();
    b.lands(1);
    b.lands(2);
    b.activate(2, MON2);

    // The window opened on the primary monitor, as an application with a remembered
    // position does. The user is working on the second one.
    b.born(3, 100.0, MON);
    b.lands(3);
    let Target::MoveAndSize(r) = b.target(3) else {
        panic!("a newborn is placed, not parked");
    };
    assert!(
        r.x >= TWO.x,
        "the newborn was born on the monitor the user is working on, at {r:?}"
    );
}

/// `[layout] open-on-pointer-monitor`: a menu clicked on the second screen while focus
/// sits on the first opens its program where the pointer is. Off, focus decides as before.
#[test]
fn with_open_on_pointer_monitor_a_newborn_lands_under_the_pointer() {
    for (on, expect_two) in [(true, true), (false, false)] {
        let mut b = Bench::two_monitors();
        let cfg = niriwin::model::config::Config {
            open_on_pointer_monitor: on,
            ..Default::default()
        };
        b.layout.configure(&cfg, &[]);
        b.born(1, 0.0, MON);
        b.born(2, 2560.0, MON2);
        b.first_pass_over();
        b.lands(1);
        b.lands(2);
        b.activate(1, MON);
        b.layout.note_pointer_monitor(MON2);

        let out = b.born(3, 100.0, MON);
        b.lands(3);
        let Target::MoveAndSize(r) = b.target(3) else {
            panic!("a newborn is placed, not parked");
        };
        assert_eq!(r.x >= TWO.x, expect_two, "option {on}: newborn at {r:?}");
        // Windows does not always hand a newborn the foreground; one carried to the
        // pointer's screen is focused by us, or the keyboard stays on the first screen.
        let focused = out.iter().any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(3)));
        assert_eq!(focused, on, "option {on}: the newborn is asked for the foreground");
    }
}

#[test]
fn with_focus_off_the_strip_the_column_is_the_active_workspaces_own_remembered_focus() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.born(3, 1800.0, MON);
    b.first_pass_over();
    for id in [1, 2, 3] {
        b.lands(id);
    }
    // The user worked in the middle column and then clicked something the program does
    // not manage. Focus is nowhere on the strip now.
    b.activate(2, MON);
    b.activate(404, MON);

    b.born(4, 2400.0, MON);
    for id in [1, 2, 3, 4] {
        b.lands(id);
    }
    assert_eq!(
        b.order(),
        vec![1, 2, 4],
        "the column addressed is the one the workspace remembers, not column zero"
    );
    assert!(
        b.parked(3),
        "the fourth column of a third does not fit, and 3 is the one past the newborn"
    );
}

#[test]
fn a_seat_is_consumed_before_the_gate_and_keeps_its_own_order() {
    let mut b = Bench::new();
    // The successor of an intentional restart. Every seat is consumed inside the very
    // pass that ends by closing the gate, so a seated window never meets the newborn
    // rule at all - which is why the seat's own coordinate still decides the order.
    b.layout.seed_handoff(
        vec![seat(7, MON, 0, 0, 0.0)],
        Vec::new(),
        Vec::new(),
    );
    b.born(1, 900.0, MON);
    b.born(7, 2400.0, MON);
    b.first_pass_over();
    b.lands(1);
    b.lands(7);
    assert_eq!(
        b.order(),
        vec![7, 1],
        "the seat's coordinate outranks where the window physically opened"
    );
}

#[test]
fn floats_are_not_affected_at_all() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.first_pass_over();
    b.lands(1);
    b.activate(1, MON);

    // A float is not placed by the model at all: it stays where its own application put
    // it, and neither the gate nor the active column has anything to say about it. The
    // proof is the absence of a call - the model is a courier here, not an author.
    let out = b.born_floating(9, 1234.0, MON);
    assert!(
        out.iter()
            .all(|i| !matches!(i, PlacementIntent::Batch(_))),
        "nothing was written to a newborn float: {out:?}"
    );
    assert!(
        !b.placed.contains_key(&WindowId(9)),
        "and no column arithmetic ever reached it"
    );
    // The strip is untouched by it too: one column, exactly where it already was.
    assert_eq!(b.order(), vec![1]);
}

// ---------------------------------------------------------------- the persistent strip

/// The window of a program, named. The executable is what a seat is checked against:
/// Windows recycles handles, and the seat has to survive the check to be believed.
fn from(id: u64, exe: &str) -> WindowAttrs {
    let mut a = attrs(id, WS_THICKFRAME | WS_CAPTION);
    a.identity.exe = Some(exe.to_string());
    a
}

fn seated(id: u64, m: MonitorId, ws: usize, column: usize, exe: Option<&str>) -> Seat {
    Seat {
        exe: exe.map(str::to_string),
        ..seat(id, m, ws, column, 0.0)
    }
}

#[test]
fn a_column_of_more_than_one_window_comes_back_as_one_column() {
    // The fact the file used to lose entirely: adoption puts every window in a column of
    // its own, so without the seat's column index a crash flattened every such column
    // into as many columns as it had windows.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![
            seated(1, MON, 0, 0, None),
            seated(2, MON, 0, 0, None),
            seated(3, MON, 0, 1, None),
        ],
        Vec::new(),
        Vec::new(),
    );
    b.born(1, 0.0, MON);
    b.born(2, 0.0, MON);
    b.born(3, 900.0, MON);
    b.first_pass_over();

    assert_eq!(b.place(1), Some((MON, 0, 0)));
    assert_eq!(b.place(2), Some((MON, 0, 0)), "the second window rejoined it");
    assert_eq!(b.place(3), Some((MON, 0, 1)), "and the next column is next");
}

#[test]
fn a_column_whose_first_window_never_came_back_is_still_rebuilt() {
    // The leader is dead - the program was closed while the manager was not running -
    // and the two survivors still find each other, because the column is searched for by
    // *window* and not by the index the file wrote.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![
            seated(1, MON, 0, 0, None),
            seated(2, MON, 0, 0, None),
            seated(3, MON, 0, 0, None),
        ],
        Vec::new(),
        Vec::new(),
    );
    b.born(2, 0.0, MON);
    b.born(3, 0.0, MON);
    b.first_pass_over();

    assert_eq!(b.place(2), Some((MON, 0, 0)));
    assert_eq!(b.place(3), Some((MON, 0, 0)));
}

#[test]
fn a_seat_naming_a_monitor_nobody_has_is_dropped_and_the_window_lands_where_it_opened() {
    // **Reality is checked line by line.** The file was believed whole - this seat
    // parsed - and it is dropped here, in silence, without costing the seats beside it.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![
            seated(1, MonitorId(4242), 3, 0, None),
            seated(2, MON, 0, 0, None),
        ],
        Vec::new(),
        Vec::new(),
    );
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.first_pass_over();

    assert_eq!(
        b.place(1),
        Some((MON, 0, 0)),
        "the unplugged monitor's seat bought nothing; the window is where it opened"
    );
    assert_eq!(b.place(2), Some((MON, 0, 1)), "and the seat beside it stood");
}

#[test]
fn a_seat_whose_handle_now_belongs_to_another_program_is_dropped() {
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![seated(1, MON, 2, 0, Some(r"C:\notepad.exe"))],
        Vec::new(),
        Vec::new(),
    );
    // Windows handed the handle to somebody else while we were not running.
    b.observe(from(1, r"C:\calculator.exe"), 0.0, MON);
    b.first_pass_over();

    assert_eq!(
        b.place(1),
        Some((MON, 0, 0)),
        "a recycled handle is not the window the file was written about"
    );
}

#[test]
fn a_seat_whose_program_is_the_one_that_answers_is_believed() {
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![seated(1, MON, 2, 0, Some(r"C:\notepad.exe"))],
        Vec::new(),
        Vec::new(),
    );
    b.observe(from(1, r"C:\notepad.exe"), 0.0, MON);
    assert_eq!(b.place(1), Some((MON, 2, 0)), "the workspace the file named");
}

#[test]
fn a_seat_says_nothing_about_a_program_nobody_could_read_and_is_believed_anyway() {
    // An unreadable executable on either side is not a mismatch. The predicate's "an
    // unreadable property is a refusal, never a guess" cuts the other way here: dropping
    // a good seat costs the user a layout, and the handle is evidence of its own.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![seated(1, MON, 2, 0, Some(r"C:\notepad.exe"))],
        Vec::new(),
        Vec::new(),
    );
    b.born(1, 0.0, MON);
    assert_eq!(b.place(1), Some((MON, 2, 0)));
}

#[test]
fn a_floats_seat_puts_it_back_on_its_own_workspace_and_says_nothing_else() {
    // Manual floating is deliberately not preserved, so the seat carries no width and no
    // coordinate. Its whole job is the workspace: without it the floating layer of a
    // hidden workspace would come back on whichever one the user is looking at.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![Seat {
            width: None,
            ..seated(9, MON, 2, 0, None)
        }],
        Vec::new(),
        Vec::new(),
    );
    b.born_floating(9, 1234.0, MON);
    assert_eq!(b.place(9), Some((MON, 2, 0)));
    // ...and that is a workspace nobody is looking at, so it is parked with the rest of
    // it rather than left on screen. Which is the whole argument for the seat: without
    // one it would have joined the workspace the user *is* looking at, and a float from
    // a hidden workspace would be sitting on top of the visible one.
    assert!(b.parked(9), "a hidden workspace takes its floating layer with it");
}

#[test]
fn a_seat_with_no_width_is_tiled_at_the_ordinary_default_if_the_predicate_now_tiles_it() {
    // The window was floating when the file was written and is not any more - the
    // application grew a resizable frame, or the user's rule changed. There is no width
    // to restore, so it is a newcomer for that one purpose and a seated window for
    // everything else.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![Seat {
            width: None,
            ..seated(1, MON, 2, 0, None)
        }],
        Vec::new(),
        Vec::new(),
    );
    b.born(1, 0.0, MON);
    assert_eq!(b.place(1), Some((MON, 2, 0)), "the workspace still answered");
    assert!(
        b.layout
            .seats()
            .iter()
            .any(|s| s.window == WindowId(1) && s.width.is_some()),
        "and it is in a column now, at a width nobody had to record"
    );
}

#[test]
fn a_seat_nobody_ever_claims_no_longer_freezes_the_workspace_list_forever() {
    // **The trim gate keys off the first full observation** (ticket 35), and this is why
    // it had to. It used to key off "the file has been consumed", and a file naming a
    // window that never came back was never consumed - so the trim stayed suspended for
    // the whole life of the process.
    //
    // Since ADR 0003 what the gate protects is the **tail** above the tenth slot; the ten
    // themselves are never trimmed. So this test's subject is unchanged - a seat nobody
    // claims must not freeze the list forever - and its answer is the opposite one: the
    // fifth slot is one of the ten, so the index is believed before the gate and still
    // believed after it. R-09.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![seated(99, MON, 0, 0, None), seated(1, MON, 4, 0, None)],
        Vec::new(),
        Vec::new(),
    );
    // Window 99 is gone: it was closed while there was no manager running.
    b.born(1, 0.0, MON);
    assert_eq!(
        b.place(1),
        Some((MON, 4, 0)),
        "before the gate the seat's index is believed exactly as written"
    );

    b.first_pass_over();
    assert_eq!(
        b.place(1),
        Some((MON, 4, 0)),
        "and after it, because nothing among the ten is renumbered under a seat"
    );
}

#[test]
fn a_seat_naming_an_index_past_the_ten_is_believed_then_trimmed() {
    // R-08. The tail is where the gate still earns its keep: an index a seat names above
    // the tenth slot must be believed until the desktop has been seen whole, and what
    // nothing is keeping alive up there must go once it has.
    let mut b = Bench::new();
    b.layout.seed_handoff(
        vec![seated(99, MON, 12, 0, None), seated(1, MON, 11, 0, None)],
        Vec::new(),
        Vec::new(),
    );
    // Window 1 arrives on the twelfth slot, which the handoff grew the list to reach.
    // Window 99 never does.
    b.born(1, 0.0, MON);
    assert_eq!(
        b.place(1),
        Some((MON, 11, 0)),
        "before the gate a high index is believed exactly as written"
    );

    // The desktop has been seen whole, so the tail may go - all of it except what
    // something is keeping alive. Two empty slots are trimmed, the eleventh and the
    // thirteenth, and the workspace holding window 1 slides down into the first free
    // place above the ten. **The tail is not slot-stable and does not pretend to be**:
    // its guarantee is that nothing standing on it is lost, which is all a consumed seat
    // or a returning exile needs (an exile's own slot travels in `Workspace::origin`,
    // not in its tail position).
    b.first_pass_over();
    assert_eq!(
        b.place(1),
        Some((MON, 10, 0)),
        "still in the tail, still its own column, nothing lost from under it"
    );
    let rows = b
        .layout
        .overview_rows()
        .iter()
        .filter(|r| r.monitor == MON)
        .count();
    assert_eq!(
        rows, 11,
        "the ten, plus the one slot window 1 is standing on - the two empty tail slots \
         that only a never-arriving seat was holding are gone"
    );
}

#[test]
fn the_ten_are_never_trimmed_gate_or_no_gate() {
    // R-08's other half, on the bench that drives the gate.
    let mut b = Bench::new();
    let rows = |b: &Bench| {
        b.layout
            .overview_rows()
            .iter()
            .filter(|r| r.monitor == MON)
            .count()
    };
    b.born(1, 0.0, MON);
    assert_eq!(rows(&b), 10, "before the gate");
    b.first_pass_over();
    assert_eq!(rows(&b), 10, "and after it");
}

// ------------------------------------------------- a verb-fullscreen column and a restart

fn fullscreen_seats(b: &Bench) -> Vec<(u64, bool)> {
    b.layout.seats().into_iter().map(|s| (s.window.0, s.fullscreen)).collect()
}

#[test]
fn a_verb_fullscreen_column_is_written_and_comes_back_fullscreen_at_its_own_width() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.born(2, 900.0, MON);
    b.first_pass_over();
    b.activate(2, MON);
    b.press(Action::FullscreenWindow);
    let written = b.layout.seats();
    assert_eq!(fullscreen_seats(&b), vec![(1, false), (2, true)]);

    let mut next = Bench::new();
    next.layout.seed_handoff(written.clone(), Vec::new(), Vec::new());
    next.born(1, 0.0, MON);
    next.born(2, 900.0, MON);
    next.first_pass_over();
    assert_eq!(fullscreen_seats(&next), vec![(1, false), (2, true)]);
    // The width it returns to is the column's own, not the monitor's.
    let cols = |v: Vec<Seat>| v.into_iter().map(|s| (s.column, s.width, s.fullscreen)).collect::<Vec<_>>();
    assert_eq!(cols(next.layout.seats()), cols(written));
}

#[test]
fn an_app_fullscreen_column_is_not_written() {
    let mut b = Bench::new();
    b.born(1, 0.0, MON);
    b.first_pass_over();
    let at_ms = b.at();
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(1, WS_THICKFRAME | WS_CAPTION),
        frame: ONE,
        minimized: false,
        monitor: MON,
        at_ms,
    });
    assert_eq!(fullscreen_seats(&b), vec![(1, false)]);
}
