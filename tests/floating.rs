//! The floating layer at the seam: who is in it, where it sits in the stack, and the
//! one gesture that moves it.
//!
//! Everything below is events in and intents out - no Win32, no sleeping, no private
//! field. Z-order itself is never observed here (nothing at the seam reports it); what
//! is asserted is what the model *asks* for, which is the whole of what it authors.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const ONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
const WORK2: Rect = Rect::new(2560.0, 0.0, 2560.0, 1400.0);
const BOTH: Rect = Rect::new(0.0, 0.0, 5120.0, 1440.0);
const THIRD: f64 = (1.0 / 3.0) * 2560.0;
/// Past the 500 ms grace every adopted window gets.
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

fn attrs(id: u64, style: u32, ex_style: u32) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style,
        ex_style,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

/// One stacking order the model asked for.
#[derive(Debug, PartialEq)]
struct Stack {
    monitor: MonitorId,
    floats: Vec<u64>,
    sunken: bool,
}

fn stacks(intents: &[PlacementIntent]) -> Vec<Stack> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::FloatingLayer {
                monitor,
                floats,
                sunken,
            } => Some(Stack {
                monitor: *monitor,
                floats: floats.iter().map(|w| w.0).collect(),
                sunken: *sunken,
            }),
            _ => None,
        })
        .collect()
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

fn sunken_lines(intents: &[PlacementIntent]) -> Vec<MonitorId> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Diagnostic(Diagnostic::FloatingLayerSunken { monitor }) => {
                Some(*monitor)
            }
            _ => None,
        })
        .collect()
}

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

    /// A plain resizable window: a column by the predicate.
    fn born(&mut self, id: u64, x: f64, mon: MonitorId, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX, 0), x, mon, at_ms)
    }

    /// No thick frame: the floating layer by the predicate.
    fn born_floating(&mut self, id: u64, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(attrs(id, WS_CAPTION, 0), x, MON, at_ms)
    }

    /// A resizable window the user pinned above everything. The same style tier that
    /// catches a missing thick frame catches this one.
    fn born_topmost(&mut self, id: u64, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(
            attrs(id, WS_THICKFRAME | WS_CAPTION, WS_EX_TOPMOST),
            x,
            MON,
            at_ms,
        )
    }

    fn observe(
        &mut self,
        a: WindowAttrs,
        x: f64,
        mon: MonitorId,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        self.observe_frame(a, Rect::new(x, 100.0, 800.0, 600.0), mon, at_ms)
    }

    fn observe_frame(
        &mut self,
        a: WindowAttrs,
        frame: Rect,
        mon: MonitorId,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: a,
            frame,
            minimized: false,
            monitor: mon,
            at_ms,
        })
    }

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

    fn focus(&mut self, id: u64, at_ms: u64) -> Vec<PlacementIntent> {
        self.focus_on(id, MON, at_ms)
    }

    fn focus_on(&mut self, id: u64, monitor: MonitorId, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor,
            has_owner: false,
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

    fn press(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        let chord = self.chord_for(action);
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    fn target(&self, id: u64) -> Target {
        self.placed[&WindowId(id)]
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

// ------------------------------------------------------------------- above the strip

#[test]
fn a_float_joining_the_layer_puts_the_whole_layer_above_the_strip() {
    let mut b = Bench::new();
    b.three_columns();

    let out = b.born_floating(9, 0.0, 20);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![9],
            sunken: false,
        }],
        "the layer is raised - above the strip - from the moment it has a member"
    );

    // A second float joins: the layer is asked for as a whole, not one window at a time.
    let out = b.born_floating(8, 100.0, 21);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![8, 9],
            sunken: false,
        }]
    );

    // And a desktop at rest says nothing: the layer is asserted on the events that mean
    // something, never on a clock. A tick that wrote z-order would be a fight with the
    // OS over the active window, and that fight cannot be won (measured - see
    // `shell::zorder`).
    let quiet = b.feed(DomainEvent::Tick { at_ms: 30 });
    assert!(stacks(&quiet).is_empty(), "nothing moved, nothing said");
}

#[test]
fn focusing_a_float_raises_the_whole_layer_and_never_one_window_of_it() {
    let mut b = Bench::new();
    b.three_columns();
    b.born_floating(9, 0.0, 20);
    b.born_floating(8, 100.0, 21);

    let out = b.press(Action::ToggleFloatingLayer, 30);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![8, 9],
            sunken: true,
        }]
    );

    // Windows raises whatever it activates; the layer follows it up entirely, because
    // there is no arrangement where one float is up and the rest of its layer is down.
    let out = b.focus(9, 40);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![8, 9],
            sunken: false,
        }],
        "the whole layer came up, not only the window that was focused"
    );
}

#[test]
fn activating_a_column_puts_the_layer_back_above_it_unless_it_was_sunk() {
    let mut b = Bench::new();
    b.three_columns();
    b.born_floating(9, 0.0, 20);

    // Windows raises whatever it activates. Floats above strip windows is not a state
    // one click on a column is allowed to undo - measured on the live desktop, where
    // restoring a minimized window put it over the layer.
    let out = b.focus(1, 21);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![9],
            sunken: false,
        }],
        "the layer is put back on top of the column that was just activated"
    );

    // Sunken is where the user put it, and a click is not the gesture that undoes it.
    b.press(Action::ToggleFloatingLayer, 30);
    let out = b.focus(2, 31);
    assert!(
        stacks(&out).is_empty(),
        "a sunken layer stays down: {out:?}"
    );
}

// ------------------------------------------------------------------ the sink toggle

#[test]
fn the_sink_toggle_is_per_monitor_and_every_layer_starts_raised() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, MON, 1);
    b.born(2, 2560.0, MON2, 2);
    b.lands(1, 10);
    b.lands(2, 10);
    // One float on each monitor's shown workspace.
    let first = b.born_floating(9, 0.0, 20);
    let second = b.observe(attrs(8, WS_CAPTION, 0), 2600.0, MON2, 21);
    for s in [&first, &second] {
        assert!(
            stacks(s).iter().all(|s| !s.sunken),
            "a layer is raised at startup, always - there is no stored bit to restore"
        );
    }

    // The gesture is aimed at the monitor focus is on, and reaches no other.
    b.focus_on(2, MON2, 30);
    let out = b.press(Action::ToggleFloatingLayer, 31);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON2,
            floats: vec![8],
            sunken: true,
        }],
        "only the monitor the user was looking at sank"
    );

    b.focus(1, 40);
    let out = b.press(Action::ToggleFloatingLayer, 41);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![9],
            sunken: true,
        }]
    );
    // And the toggle is a toggle: the second press raises the same layer back.
    let out = b.press(Action::ToggleFloatingLayer, 42);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![9],
            sunken: false,
        }]
    );
}

#[test]
fn leaving_a_layer_sunken_writes_a_diagnostic_line() {
    let mut b = Bench::new();
    b.three_columns();
    b.born_floating(9, 0.0, 20);

    let out = b.press(Action::ToggleFloatingLayer, 30);
    assert_eq!(
        sunken_lines(&out),
        vec![MON],
        "sunken is invisible in v0 and looks exactly like windows gone missing"
    );
    let out = b.press(Action::ToggleFloatingLayer, 31);
    assert!(
        sunken_lines(&out).is_empty(),
        "raising it again is the ordinary state and says nothing"
    );
}

#[test]
fn sinking_while_the_foreground_is_a_float_hands_the_foreground_to_the_column() {
    let mut b = Bench::new();
    b.three_columns();
    b.born_floating(9, 0.0, 20);
    b.focus(9, 21);

    // "Get out of my sight" must not leave in sight the very window it was aimed at.
    let out = b.press(Action::ToggleFloatingLayer, 30);
    assert!(
        stacks(&out).iter().all(|s| s.sunken),
        "the layer went under the columns"
    );
    assert_eq!(
        focused(&out).len(),
        1,
        "and the foreground moved off it, onto a column: {out:?}"
    );
}

#[test]
fn raising_a_sunken_layer_hands_the_foreground_to_a_float_before_restacking() {
    let mut b = Bench::new();
    b.three_columns();
    b.born_floating(9, 0.0, 20);
    b.press(Action::ToggleFloatingLayer, 30);

    // Windows puts nothing above the active window, and the sink left a column active:
    // without the foreground the raise lands under that column (measured on the desktop).
    let out = b.press(Action::ToggleFloatingLayer, 31);
    assert_eq!(focused(&out), vec![WindowId(9)], "the layer comes up through one of its own: {out:?}");
    let focus_at = out.iter().position(|i| matches!(i, PlacementIntent::Focus { .. }));
    let stack_at = out.iter().position(|i| matches!(i, PlacementIntent::FloatingLayer { .. }));
    assert!(focus_at < stack_at, "focus first, so the restack anchors on the float: {out:?}");
}

// --------------------------------------------------------------- the pinned window

#[test]
fn a_pinned_window_floats_by_itself_keeps_its_bit_and_is_never_sunk() {
    let mut b = Bench::new();
    b.three_columns();
    // Resizable and thick-framed: the only thing keeping it off the strip is the pin.
    b.born_topmost(7, 500.0, 20);
    assert!(
        !b.placed.contains_key(&WindowId(7)),
        "the program does not tile what the user asked to stay on top"
    );
    // An ordinary float, to prove the layer is being written at all.
    b.born_floating(9, 0.0, 21);

    let out = b.press(Action::ToggleFloatingLayer, 30);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![9],
            sunken: true,
        }],
        "the pinned window is in no stacking list: sinking it would strip its topmost \
         bit, and nobody could put that back"
    );

    let out = b.press(Action::ToggleFloatingLayer, 31);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![9],
            sunken: false,
        }],
        "and raising the layer does not name it either - it is already on top"
    );
}

#[test]
fn a_pinned_float_stays_on_screen_across_a_workspace_switch() {
    // This test used to pin the opposite as an accepted defect: the pinned float parked
    // with its workspace and, being above the curtain, was seen crossing the screen on
    // the way out. A pinned window is sticky now (CONTEXT.md, *Sticky*), which removes
    // the defect rather than accepting it.
    let mut b = Bench::new();
    b.three_columns();
    b.born_topmost(7, 500.0, 20);

    b.press(Action::WorkspaceDown, 30);
    assert!(
        !matches!(b.placed.get(&WindowId(7)), Some(Target::MoveOnly { .. })),
        "the pinned float rides along to the workspace now on screen and is never parked"
    );
    assert!(
        matches!(b.target(1), Target::MoveOnly { .. }),
        "while the strip it stood over did park"
    );
}

// ------------------------------------------------------------------ no special tier

#[test]
fn a_struck_out_window_is_a_float_like_any_other() {
    let mut b = Bench::new();
    b.three_columns();
    b.born_floating(9, 0.0, 20);

    // Three refusals inside one episode. The window is given up to the layer.
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    let mut out = Vec::new();
    for step in 0..3 {
        out = b.feed(DomainEvent::WindowMoved {
            id: WindowId(3),
            frame: renegade,
            at_ms: SETTLED + step,
        });
    }
    assert!(
        out.iter().any(|i| matches!(
            i,
            PlacementIntent::Diagnostic(Diagnostic::StruckOut { .. })
        )),
        "the window ran out of strikes"
    );
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![3, 9],
            sunken: false,
        }],
        "it joins the one layer, in the one list - giving up on a window's geometry \
         buys it no tier of its own"
    );
}

#[test]
fn the_manual_toggle_brings_a_struck_out_window_back_and_actually_writes_it() {
    let mut b = Bench::new();
    b.three_columns();

    // Three refusals inside one episode: the automaton gives window 3 up to the layer.
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    for step in 0..3 {
        b.feed(DomainEvent::WindowMoved {
            id: WindowId(3),
            frame: renegade,
            at_ms: SETTLED + step,
        });
    }
    b.focus(3, SETTLED + 10);

    // `Floating --explicit user command--> Placing (S=0)`, the one row of the table
    // that outranks every automatic. A column slot nothing is ever written into is a
    // permanent hole in the strip: the neighbours lay out around a window that never
    // moves again.
    let out = b.press(Action::ToggleWindowFloating, SETTLED + 11);
    let mut written: Vec<(WindowId, Target)> = Vec::new();
    for i in &out {
        if let PlacementIntent::Batch(batch) = i {
            for e in batch.entries() {
                written.push((e.id, e.target));
            }
        }
    }
    assert!(
        written.iter().any(|(id, t)| *id == WindowId(3)
            && matches!(t, Target::MoveAndSize(r) if (r.w - THIRD).abs() < 0.5)),
        "the window the command put back on the strip must be written there: {written:?}"
    );
}

// ------------------------------------------------- the model never fights its own float

/// Every target the model asked one window for, across all the batches of one answer.
fn written_for(intents: &[PlacementIntent], id: WindowId) -> Vec<Target> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Batch(b) => Some(b.entries()),
            _ => None,
        })
        .flatten()
        .filter(|e| e.id == id)
        .map(|e| e.target)
        .collect()
}

#[test]
fn a_window_the_manual_toggle_floated_is_never_written_its_dead_column_rectangle() {
    let mut b = Bench::new();
    b.three_columns();
    let column = b.target(1);

    b.focus(1, SETTLED);
    b.press(Action::ToggleWindowFloating, SETTLED + 1);

    // The user drags their float where they want it. A float's geometry is the user's:
    // the model is a **courier** for it, not its author (CONTEXT.md), and a window it
    // has itself declared not its own is not one it may fight.
    let out = b.feed(DomainEvent::WindowMoved {
        id: WindowId(1),
        frame: Rect::new(700.0, 300.0, 640.0, 480.0),
        at_ms: SETTLED + 2,
    });
    assert_eq!(
        written_for(&out, WindowId(1)),
        Vec::new(),
        "the column {column:?} died when the command took the window off the strip; \
         nothing may ever be written to that rectangle again"
    );
}

#[test]
fn a_window_the_predicate_floated_is_never_written_its_dead_column_rectangle() {
    let mut b = Bench::new();
    b.three_columns();
    let column = b.target(2);

    // Reality's own verdict change: the user pins the window above everything, and the
    // predicate's style tier sends it to the layer (`Column -> Floating`). The very
    // observation that carries the new style carries a frame, so the fight - if there
    // is one - starts here.
    let out = b.observe(
        attrs(2, WS_THICKFRAME | WS_CAPTION, WS_EX_TOPMOST),
        900.0,
        MON,
        SETTLED,
    );
    assert_eq!(
        written_for(&out, WindowId(2)),
        Vec::new(),
        "the column {column:?} is dead the moment the verdict changed"
    );

    // And it stays dead however much the window moves afterwards.
    let out = b.feed(DomainEvent::WindowMoved {
        id: WindowId(2),
        frame: Rect::new(120.0, 340.0, 500.0, 400.0),
        at_ms: SETTLED + 1,
    });
    assert_eq!(written_for(&out, WindowId(2)), Vec::new());
}

#[test]
fn a_window_that_went_fullscreen_and_back_returns_to_its_own_column_slot() {
    let mut b = Bench::new();
    b.three_columns();
    b.born(4, 2400.0, MON, 20);
    b.lands(4, 30);
    // The desktop has been seen: new columns now open beside the focused one.
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(2, SETTLED);
    b.press(Action::WidthWider, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    let slot = |b: &Bench| {
        let s = b.layout.seats();
        let s = s.iter().find(|s| s.window == WindowId(2)).unwrap();
        (s.column, s.width)
    };
    let before = slot(&b);

    // Fullscreen strips the frame and covers the monitor: the window stays in its
    // column, which now covers the monitor. The user clicks the neighbour.
    b.observe_frame(attrs(2, 0, 0), ONE, MON, SETTLED + 3);
    assert!(covers_monitor(b.target(2)), "{:?}", b.target(2));
    assert_eq!(slot(&b), before, "fullscreen never leaves the slot");
    b.focus(4, SETTLED + 4);

    // Out of fullscreen, the frame comes back: the column is where it was, at the
    // width it had - not beside whatever happens to be focused now.
    b.observe(attrs(2, WS_THICKFRAME | WS_CAPTION, 0), 0.0, MON, SETTLED + 5);
    assert_eq!(slot(&b), before);
}

#[test]
fn a_topmost_window_still_floats_and_returns_to_its_slot() {
    let mut b = Bench::new();
    b.three_columns();
    b.born(4, 2400.0, MON, 20);
    b.lands(4, 30);
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(2, SETTLED);
    let slot = |b: &Bench| {
        let s = b.layout.seats();
        let s = s.iter().find(|s| s.window == WindowId(2)).unwrap();
        (s.column, s.width)
    };
    let before = slot(&b);

    b.observe(attrs(2, WS_THICKFRAME | WS_CAPTION, WS_EX_TOPMOST), 0.0, MON, SETTLED + 3);
    b.focus(4, SETTLED + 4);
    b.observe(attrs(2, WS_THICKFRAME | WS_CAPTION, 0), 0.0, MON, SETTLED + 5);
    assert_eq!(slot(&b), before);
}

/// The target is the monitor's bounds, to the float arithmetic's last digit.
fn covers_monitor(t: Target) -> bool {
    matches!(t, Target::MoveAndSize(r) if r.approx_eq(&ONE, 0.001))
}

/// A borderless window that covers the whole monitor: what an application's own
/// fullscreen looks like from outside.
fn go_fullscreen(b: &mut Bench, id: u64, at_ms: u64) -> Vec<PlacementIntent> {
    b.observe_frame(attrs(id, 0, 0), ONE, MON, at_ms)
}

fn has_ring(intents: &[PlacementIntent]) -> bool {
    use niriwin::model::intents::OverlayHint;
    intents.iter().any(|i| match i {
        PlacementIntent::Overlay { hints, .. } => {
            hints.iter().any(|h| matches!(h, OverlayHint::FocusRing { .. }))
        }
        _ => false,
    })
}

#[test]
fn an_application_fullscreen_column_covers_its_monitor_and_scrolls_with_the_strip() {
    let mut b = Bench::new();
    b.layout
        .configure(&niriwin::model::config::Config::default(), &[]);
    b.three_columns();
    b.focus(3, SETTLED);
    for k in 0..3 {
        b.press(Action::WidthWider, SETTLED + 1 + k);
    }
    b.lands(3, SETTLED + 4);
    let out = b.focus(2, SETTLED + 3);
    assert!(has_ring(&out), "the ring is drawn round an ordinary column");

    let out = go_fullscreen(&mut b, 2, SETTLED + 5);
    assert!(covers_monitor(b.target(2)), "{:?}", b.target(2));
    assert!(!has_ring(&out), "nothing is drawn over a fullscreen column's edges");
    b.lands(2, SETTLED + 6);

    // The viewport follows the neighbour; the fullscreen column goes with the strip.
    b.press(Action::FocusColumnRight, SETTLED + 7);
    assert!(matches!(b.target(2), Target::MoveOnly { .. }), "{:?}", b.target(2));
    assert!(matches!(b.target(3), Target::MoveAndSize(_)));

    // And back: flush on the monitor, nothing else on it.
    b.press(Action::FocusColumnLeft, SETTLED + 8);
    assert!(covers_monitor(b.target(2)), "{:?}", b.target(2));
    assert!(matches!(b.target(1), Target::MoveOnly { .. }));
    assert!(matches!(b.target(3), Target::MoveOnly { .. }));
}

#[test]
fn a_fullscreen_column_is_carried_part_way_off_the_monitor_by_the_scroll() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(2, SETTLED);
    go_fullscreen(&mut b, 2, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    b.press(Action::FocusColumnRight, SETTLED + 3);
    let Target::MoveAndSize(r) = b.target(2) else {
        panic!("a column still partly in view is placed, not parked");
    };
    assert!(r.x < 0.0 && r.right() > 0.0, "{r:?}");
    assert_eq!((r.y, r.w, r.h), (0.0, 2560.0, 1440.0));
}

#[test]
fn leaving_fullscreen_gives_the_column_its_width_and_slot_back() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(2, SETTLED);
    b.press(Action::WidthWider, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    let slot = |b: &Bench| {
        let s = b.layout.seats();
        let s = s.iter().find(|s| s.window == WindowId(2)).unwrap();
        (s.column, s.width)
    };
    let before = slot(&b);

    go_fullscreen(&mut b, 2, SETTLED + 3);
    b.lands(2, SETTLED + 4);
    assert_eq!(slot(&b), before);
    // Kept while the size equals the monitor's, wherever the strip put it.
    b.observe_frame(attrs(2, 0, 0), Rect::new(-500.0, 0.0, 2560.0, 1440.0), MON, SETTLED + 5);
    assert_ne!(b.target(2), Target::MoveAndSize(Rect::new(0.0, 100.0, 800.0, 600.0)));
    // Left when the observed size differs.
    b.observe_frame(
        attrs(2, WS_THICKFRAME | WS_CAPTION, 0),
        Rect::new(100.0, 100.0, 1200.0, 900.0),
        MON,
        SETTLED + 6,
    );
    assert_eq!(slot(&b), before);
    let Target::MoveAndSize(r) = b.target(2) else { panic!() };
    assert!(r.w < 2560.0 && r.h < 1440.0, "back in the ordinary column: {r:?}");
}

fn has_tab_strip(intents: &[PlacementIntent]) -> bool {
    use niriwin::model::intents::OverlayHint;
    intents.iter().any(|i| match i {
        PlacementIntent::Overlay { hints, .. } => {
            hints.iter().any(|h| matches!(h, OverlayHint::TabStrip { .. }))
        }
        _ => false,
    })
}

/// Windows 2 and 3 in one column (3 focused), 1 beside it.
fn stacked_pair(b: &mut Bench) {
    b.three_columns();
    b.focus(2, SETTLED);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, SETTLED + 1);
    b.press(Action::ConsumeOrExpelWindowLeft, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    b.lands(3, SETTLED + 2);
}

fn leave_fullscreen(b: &mut Bench, id: u64, at_ms: u64) {
    b.observe_frame(
        attrs(id, WS_THICKFRAME | WS_CAPTION, 0),
        Rect::new(100.0, 100.0, 1200.0, 900.0),
        MON,
        at_ms,
    );
}

#[test]
fn the_peers_of_a_fullscreen_window_are_parked_and_come_back_with_it() {
    let mut b = Bench::new();
    stacked_pair(&mut b);
    let seats = |b: &Bench| {
        let mut s: Vec<_> = b.layout.seats().iter().map(|s| (s.window, s.column, s.width)).collect();
        s.sort_by_key(|s| s.0);
        s
    };
    let before = seats(&b);
    let (top, bottom) = (b.target(2), b.target(3));

    go_fullscreen(&mut b, 3, SETTLED + 3);
    assert!(covers_monitor(b.target(3)), "{:?}", b.target(3));
    assert!(matches!(b.target(2), Target::MoveOnly { .. }), "{:?}", b.target(2));
    assert_eq!(seats(&b), before, "the peer keeps its seat");
    // The parked peer is observed at its own size: that says nothing about the other.
    b.observe_frame(attrs(2, WS_THICKFRAME | WS_CAPTION, 0), ONE, MON, SETTLED + 4);
    assert!(covers_monitor(b.target(3)), "{:?}", b.target(3));

    leave_fullscreen(&mut b, 3, SETTLED + 5);
    // The viewport followed the fullscreen column and stays; the column itself is whole.
    let (Target::MoveAndSize(t), Target::MoveAndSize(u)) = (b.target(2), b.target(3)) else {
        panic!("both peers are placed again");
    };
    let (Target::MoveAndSize(t0), Target::MoveAndSize(u0)) = (top, bottom) else { panic!() };
    assert_eq!((t.y, t.w, t.h, u.y, u.w, u.h), (t0.y, t0.w, t0.h, u0.y, u0.w, u0.h));
    assert_eq!(seats(&b), before);
}

#[test]
fn a_fullscreen_tab_fills_the_monitor_with_no_strip_and_the_column_stays_tabbed() {
    let mut b = Bench::new();
    b.layout
        .configure(&niriwin::model::config::Config::default(), &[]);
    stacked_pair(&mut b);
    let out = b.press(Action::ToggleTabbed, SETTLED + 3);
    assert!(has_tab_strip(&out), "the strip is drawn over an ordinary tabbed column");
    let shown = b.target(3);
    assert!(matches!(b.target(2), Target::MoveOnly { .. }));

    // The hidden tab goes fullscreen: it is the one shown, and nothing is drawn over it.
    let out = go_fullscreen(&mut b, 2, SETTLED + 4);
    // (The viewport follows only the focused window, so the column may be scrolled.)
    let Target::MoveAndSize(r) = b.target(2) else { panic!("{:?}", b.target(2)) };
    assert_eq!((r.y, r.w, r.h), (0.0, 2560.0, 1440.0), "no strip band reserved");
    assert!(matches!(b.target(3), Target::MoveOnly { .. }), "{:?}", b.target(3));
    assert!(!has_tab_strip(&out));

    leave_fullscreen(&mut b, 2, SETTLED + 5);
    assert_eq!(b.target(3), shown, "the same tab shows again");
    assert!(matches!(b.target(2), Target::MoveOnly { .. }), "still tabbed: {:?}", b.target(2));
}

#[test]
fn a_natively_maximized_window_is_not_fullscreen() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(2, SETTLED);
    b.observe_frame(
        attrs(2, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX, 0),
        WORK,
        MON,
        SETTLED + 1,
    );
    assert!(!covers_monitor(b.target(2)));
}

#[test]
fn a_float_of_a_hidden_workspace_parks_beyond_the_edge_nearest_its_own_monitor() {
    // A borderless fullscreen game re-homes itself onto whichever display its window
    // is nearest (SDL does, measured in the log: cs2 parked at x=5128 came back on the
    // right-hand monitor). Parked past the far edge, "nearest" is the other monitor.
    let mut b = Bench::two_monitors();
    b.born(1, 100.0, MON, 1);
    b.lands(1, 10);
    b.born_floating(9, 0.0, 20);
    b.born(2, 2700.0, MON2, 30);
    b.lands(2, 40);
    b.born_floating(8, 3000.0, 50);
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });

    b.focus(1, SETTLED);
    b.press(Action::FocusWorkspace(1), SETTLED + 1);
    match b.target(9) {
        Target::MoveOnly { x, .. } => assert!(x + 800.0 < 0.0, "left monitor parks left: {x}"),
        t => panic!("the float must be parked: {t:?}"),
    }
}

#[test]
fn activating_a_float_of_a_hidden_workspace_brings_its_workspace_back() {
    // The taskbar button of a parked game. A parked window is brought into view by the
    // reason it is parked (CONTEXT.md) - for a float that reason is its workspace.
    let mut b = Bench::new();
    b.born(1, 100.0, MON, 1);
    b.lands(1, 10);
    b.born_floating(9, 0.0, 20);
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(1, SETTLED);
    b.press(Action::FocusWorkspace(1), SETTLED + 1);
    assert!(
        matches!(b.target(9), Target::MoveOnly { .. }),
        "the float parks with its workspace: {:?}",
        b.target(9)
    );

    b.focus(9, SETTLED + 2);
    assert!(
        matches!(b.target(9), Target::MoveAndSize(_)),
        "activating it must bring its workspace back: {:?}",
        b.target(9)
    );
}

// ---------------------------------------------------------------- the manual toggle

#[test]
fn the_manual_toggle_moves_a_window_to_the_layer_and_back_and_outranks_the_automatics() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(1, 20);

    let out = b.press(Action::ToggleWindowFloating, 21);
    assert_eq!(
        stacks(&out),
        vec![Stack {
            monitor: MON,
            floats: vec![1],
            sunken: false,
        }],
        "a thick-framed window the user sent to the layer is in the layer"
    );
    assert_eq!(
        b.target(2),
        Target::MoveAndSize(Rect::new(0.0, 0.0, THIRD, 1400.0)),
        "and the column it left ceased to exist: the strip closed over it"
    );

    // The automatic verdict for this window is still "column". Every observation
    // re-runs both predicates in full, and the override outranks them every time.
    for at in 30..33 {
        b.observe(attrs(1, WS_THICKFRAME | WS_CAPTION, 0), 0.0, MON, at);
    }
    assert_eq!(
        b.target(2),
        Target::MoveAndSize(Rect::new(0.0, 0.0, THIRD, 1400.0)),
        "the automatics left it alone - the strip did not take it back"
    );

    // And the same chord brings it home again.
    let out = b.press(Action::ToggleWindowFloating, 40);
    assert!(
        stacks(&out).is_empty() || stacks(&out)[0].floats.is_empty(),
        "it is out of the layer: {out:?}"
    );
    assert!(
        matches!(b.target(1), Target::MoveAndSize(r) if (r.w - THIRD).abs() < 0.5),
        "and back in a column, at the strip's own width: {:?}",
        b.target(1)
    );
}

/// The stand-in a curtain raised in `out` gives this window: where its picture starts and ends.
fn flight(out: &[PlacementIntent], id: u64) -> Option<(Rect, Rect)> {
    out.iter().find_map(|i| match i {
        PlacementIntent::RaiseCurtain { participants, .. } => {
            participants.iter().find(|p| p.id == WindowId(id)).map(|p| (p.from, p.to))
        }
        _ => None,
    })
}

#[test]
fn toggling_floating_and_back_travels_between_the_column_and_the_float_spot_on_the_spring() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(1, 20);
    let column = Rect::new(0.0, 0.0, THIRD, 1400.0);

    let out = b.press(Action::ToggleWindowFloating, 21);
    assert_eq!(
        flight(&out, 1),
        Some((column, Rect::new(640.0, 300.0, 1280.0, 800.0))),
        "to the layer: from the column it left to the float's spot"
    );

    b.lands(1, 30);
    let out = b.press(Action::ToggleWindowFloating, 40);
    let back = flight(&out, 1).expect("the window travels home");
    assert_eq!(back.0, Rect::new(640.0, 300.0, 1280.0, 800.0), "from the float's spot");
    assert!((back.1.w - THIRD).abs() < 0.5, "to its column: {back:?}");
}

// ------------------------------------------------------ where the manual toggle puts it

#[test]
fn a_resizable_window_sent_to_the_layer_is_centred_at_the_preset_size() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(1, 20);

    let out = b.press(Action::ToggleWindowFloating, 21);
    // 1280x800 logical at scale 1, centred in the 2560x1400 work area.
    assert_eq!(
        written_for(&out, WindowId(1)),
        vec![Target::MoveAndSize(Rect::new(640.0, 300.0, 1280.0, 800.0))],
    );
}

#[test]
fn a_fixed_size_window_sent_to_the_layer_keeps_the_size_it_was_born_at() {
    let mut b = Bench::new();
    // No thick frame: born 800x600 into the layer, tiled by hand, resized by the strip.
    b.born_floating(4, 100.0, 1);
    b.focus(4, 2);
    b.press(Action::ToggleWindowFloating, 3);
    b.lands(4, 10);
    b.focus(4, 11);

    let out = b.press(Action::ToggleWindowFloating, 12);
    assert_eq!(
        written_for(&out, WindowId(4)),
        vec![Target::MoveAndSize(Rect::new(880.0, 400.0, 800.0, 600.0))],
    );
}

#[test]
fn the_focus_ring_says_whether_its_window_floats() {
    let ring_floats = |out: &[PlacementIntent]| {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
                niriwin::model::intents::OverlayHint::FocusRing { floating, .. } => Some(*floating),
                _ => None,
            }),
            _ => None,
        })
    };
    let mut b = Bench::new();
    b.layout
        .configure(&niriwin::model::config::Config::default(), &[]);
    b.three_columns();
    let out = b.focus(2, 20);
    assert_eq!(ring_floats(&out), Some(false));
    let out = b.press(Action::ToggleWindowFloating, 21);
    assert_eq!(ring_floats(&out), Some(true));
}

#[test]
fn a_thick_framed_window_with_no_maximize_box_is_fixed_size_too() {
    // Qt's fixed-size dialog (FACEIT Anti-cheat): WS_THICKFRAME present, WS_MAXIMIZEBOX
    // absent, and the program snaps back to its own size the moment it is dragged.
    let mut b = Bench::new();
    b.observe(attrs(5, WS_THICKFRAME | WS_CAPTION, 0), 100.0, MON, 1);
    b.lands(5, 10);
    b.focus(5, 11);

    let out = b.press(Action::ToggleWindowFloating, 12);
    assert_eq!(
        written_for(&out, WindowId(5)),
        vec![Target::MoveAndSize(Rect::new(880.0, 400.0, 800.0, 600.0))],
    );
}

#[test]
fn the_preset_float_size_comes_from_the_config() {
    let mut b = Bench::new();
    let cfg = niriwin::model::config::Config::parse(
        "[layout]
floating-width = 1000
floating-height = 700
",
    );
    b.layout.configure(&cfg, &[]);
    b.three_columns();
    b.focus(1, 20);

    let out = b.press(Action::ToggleWindowFloating, 21);
    assert_eq!(
        written_for(&out, WindowId(1)),
        vec![Target::MoveAndSize(Rect::new(780.0, 350.0, 1000.0, 700.0))],
    );
}

/// Audit 2026-11 (F-LIFE-3): the manual toggle files its own change; the next observation
/// of the same window must not adopt it a second time (a second Adopt rebuilt the record).
#[test]
fn the_manual_toggle_is_not_followed_by_a_second_adoption() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(1, 20);
    for (at, action) in [(21, "to the layer"), (40, "back to the strip")] {
        b.press(Action::ToggleWindowFloating, at);
        let out = b.observe(attrs(1, WS_THICKFRAME | WS_CAPTION, 0), 0.0, MON, at + 1);
        assert!(
            !out.iter().any(|i| matches!(i, PlacementIntent::Adopt { .. })),
            "observed after the toggle {action}, the window was adopted again: {out:?}"
        );
    }
}

/// Audit 2026-11 (F-LIFE-6): a focused float that closes hands focus back to the strip's
/// focused column, as a closing column does; left to Windows' z-order the foreground can
/// land on a window parked with a hidden workspace.
#[test]
fn a_focused_float_that_closes_hands_focus_back_to_the_strip() {
    let mut b = Bench::new();
    b.three_columns();
    b.focus(2, 20);
    b.born_floating(9, 300.0, 21);
    b.focus(9, 22);
    let out = b.feed(DomainEvent::WindowVanished { id: WindowId(9), at_ms: 30 });
    assert!(
        out.iter().any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(2))),
        "focus went nowhere after the float closed: {out:?}"
    );
}

// ------------------------------------------------------- monitors and workspaces

const TWO: Rect = Rect::new(2560.0, 0.0, 2560.0, 1440.0);

fn covers(t: Target, bounds: Rect) -> bool {
    matches!(t, Target::MoveAndSize(r) if r.approx_eq(&bounds, 0.001))
}

#[test]
fn a_fullscreen_column_covers_only_its_own_monitor() {
    let mut b = Bench::two_monitors();
    b.born(1, 100.0, MON, 1);
    b.born(2, 2700.0, MON2, 2);
    b.lands(1, 10);
    b.lands(2, 11);
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(1, SETTLED);
    let other = b.target(2);
    go_fullscreen(&mut b, 1, SETTLED + 1);
    assert!(covers(b.target(1), ONE), "{:?}", b.target(1));
    assert_eq!(b.target(2), other);
}

#[test]
fn a_fullscreen_column_moved_to_another_monitor_covers_that_monitor() {
    let mut b = Bench::two_monitors();
    b.born(1, 100.0, MON, 1);
    b.lands(1, 10);
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(1, SETTLED);
    go_fullscreen(&mut b, 1, SETTLED + 1);
    b.lands(1, SETTLED + 2);
    b.press(Action::MoveColumnToMonitorRight, SETTLED + 3);
    assert!(covers(b.target(1), TWO), "{:?}", b.target(1));
}

#[test]
fn a_fullscreen_column_of_a_hidden_workspace_parks_beside_its_own_monitor() {
    let mut b = Bench::two_monitors();
    b.born(1, 100.0, MON, 1);
    b.lands(1, 10);
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(1, SETTLED);
    go_fullscreen(&mut b, 1, SETTLED + 1);
    b.lands(1, SETTLED + 2);
    b.press(Action::WorkspaceDown, SETTLED + 3);
    let Target::MoveOnly { x, .. } = b.target(1) else {
        panic!("parked, not placed: {:?}", b.target(1));
    };
    // Beyond the left edge of the desktop, the edge nearest its own monitor.
    assert!(x < 0.0, "{x}");
}

#[test]
fn a_float_that_goes_fullscreen_enters_the_strip_and_floats_again_at_its_old_rectangle() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(2, SETTLED);
    let slots = |b: &Bench| {
        let mut s: Vec<_> = b.layout.seats().iter().filter(|s| s.width.is_some()).map(|s| (s.window.0, s.column)).collect();
        s.sort();
        s
    };
    let before = slots(&b);

    // A player that floats (no thick frame), at its own rectangle.
    let own = Rect::new(300.0, 200.0, 700.0, 500.0);
    b.observe_frame(attrs(9, WS_CAPTION, 0), own, MON, SETTLED + 1);
    b.lands(9, SETTLED + 2);
    b.focus(9, SETTLED + 2);
    assert_eq!(slots(&b), before, "a float is no column");

    // Its fullscreen button: it covers the monitor and is a column right of the focused one.
    b.observe_frame(attrs(9, 0, 0), ONE, MON, SETTLED + 3);
    assert!(covers_monitor(b.target(9)), "{:?}", b.target(9));
    let s = slots(&b);
    let col = |id| s.iter().find(|x| x.0 == id).unwrap().1;
    assert_eq!(col(9), col(2) + 1);

    // Out of fullscreen the app restores some other size; the float is back at its own.
    b.lands(9, SETTLED + 4);
    b.observe_frame(attrs(9, WS_CAPTION, 0), Rect::new(10.0, 10.0, 1000.0, 800.0), MON, SETTLED + 5);
    assert_eq!(slots(&b), before, "the strip closed up");
    assert_eq!(b.target(9), Target::MoveAndSize(own));
}

fn fullscreen_bench() -> Bench {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(2, SETTLED);
    b
}

#[test]
fn fullscreen_window_toggles_a_strip_column_over_the_monitor_and_back() {
    let mut b = fullscreen_bench();
    let width = |b: &Bench, id| match b.target(id) {
        Target::MoveAndSize(r) => r.w,
        t => panic!("{t:?}"),
    };
    let before = width(&b, 2);
    b.press(Action::FullscreenWindow, SETTLED + 1);
    assert!(covers_monitor(b.target(2)), "{:?}", b.target(2));
    b.lands(2, SETTLED + 2);
    b.press(Action::FullscreenWindow, SETTLED + 3);
    assert_eq!(width(&b, 2), before, "width came back");
    assert_eq!(width(&b, 1), before, "the neighbour is a column again");
}

#[test]
fn fullscreen_window_does_nothing_on_an_application_fullscreen_window() {
    let mut b = fullscreen_bench();
    go_fullscreen(&mut b, 2, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    let out = b.press(Action::FullscreenWindow, SETTLED + 3);
    assert!(out.is_empty(), "{out:?}");
}

#[test]
fn fullscreen_window_takes_a_float_into_the_strip_and_back_to_its_rectangle() {
    let mut b = fullscreen_bench();
    let own = Rect::new(300.0, 200.0, 700.0, 500.0);
    b.observe_frame(attrs(9, WS_CAPTION, 0), own, MON, SETTLED + 1);
    b.lands(9, SETTLED + 2);
    b.focus(9, SETTLED + 2);
    b.press(Action::FullscreenWindow, SETTLED + 3);
    assert!(covers_monitor(b.target(9)), "{:?}", b.target(9));
    b.lands(9, SETTLED + 4);
    b.press(Action::FullscreenWindow, SETTLED + 5);
    assert_eq!(b.target(9), Target::MoveAndSize(own));
}

// ------------------------------------------------- born fullscreen, rules, resistance

/// `lands`, but a parked window keeps its size: a fullscreen app does not shrink when parked.
fn lands_sized(b: &mut Bench, id: u64, size: Rect, at_ms: u64) {
    let frame = match b.target(id) {
        Target::MoveAndSize(r) => r,
        Target::MoveOnly { x, y } => Rect::new(x, y, size.w, size.h),
    };
    b.feed(DomainEvent::WindowMoved { id: WindowId(id), frame, at_ms });
}

fn game(id: u64) -> WindowAttrs {
    let mut a = attrs(id, 0, 0);
    a.identity.exe = Some(r"C:\Games\game.exe".to_string());
    a
}

fn ruled(rule: &str) -> Bench {
    let mut b = Bench::new();
    let cfg = niriwin::model::config::Config::parse(&format!(
        "[[window-rule]]\n{rule}\nmatch = {{ exe-ends-with = \"game.exe\" }}\n"
    ));
    b.layout.configure(&cfg, &[]);
    b.three_columns();
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    b.focus(2, SETTLED);
    b
}

fn in_strip(b: &Bench, id: u64) -> bool {
    b.layout.seats().iter().any(|s| s.window == WindowId(id) && s.width.is_some())
}

#[test]
fn a_floating_rule_keeps_a_fullscreen_window_in_the_layer() {
    let mut b = ruled("floating = true");
    b.observe_frame(game(9), ONE, MON, SETTLED + 1);
    assert!(!in_strip(&b, 9));
}

#[test]
fn an_exclude_rule_keeps_a_fullscreen_window_unmanaged() {
    let mut b = ruled("exclude = true");
    let out = b.observe_frame(game(9), ONE, MON, SETTLED + 1);
    assert!(!out.iter().any(|i| matches!(i, PlacementIntent::Adopt { .. })), "{out:?}");
    assert!(b.layout.seats().iter().all(|s| s.window != WindowId(9)));
}

#[test]
fn a_window_floated_by_hand_stays_floating_when_it_goes_fullscreen() {
    let mut b = fullscreen_bench();
    b.press(Action::ToggleWindowFloating, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    assert!(!in_strip(&b, 2));
    go_fullscreen(&mut b, 2, SETTLED + 3);
    assert!(!in_strip(&b, 2));
}

#[test]
fn a_fullscreen_window_that_snaps_back_is_sent_back_and_never_struck() {
    let mut b = fullscreen_bench();
    go_fullscreen(&mut b, 2, SETTLED + 1);
    lands_sized(&mut b, 2, ONE, SETTLED + 2);
    let mut at = SETTLED + 600;
    for _ in 0..5 {
        b.press(Action::FocusColumnRight, at);
        let parked = b.target(2);
        assert!(!covers_monitor(parked), "{parked:?}");
        // It re-covers its monitor on its own, three times and more, past the grace.
        b.feed(DomainEvent::WindowMoved { id: WindowId(2), frame: ONE, at_ms: at + 10 });
        b.feed(DomainEvent::WindowMoved { id: WindowId(2), frame: ONE, at_ms: at + 300 });
        let out = b.feed(DomainEvent::WindowMoved { id: WindowId(2), frame: ONE, at_ms: at + 700 });
        assert!(!out.is_empty(), "sent back");
        assert_eq!(b.target(2), parked, "sent back to its target");
        lands_sized(&mut b, 2, ONE, at + 710);
        b.press(Action::FocusColumnLeft, at + 800);
        lands_sized(&mut b, 2, ONE, at + 810);
        at += 2000;
    }
    assert!(in_strip(&b, 2), "still a column");
}

/// CS2, 2026-12-26: born over its monitor, tiled beside the view, it put itself back
/// three times in 220 ms and was given up to the layer.
fn fights_back(b: &mut Bench, own: Rect) {
    b.observe_frame(game(9), ONE, MON, SETTLED + 1);
    assert!(in_strip(b, 9));
    // Past the grace; the shell's own checks and its observations both report it.
    for at in [600, 700, 800, 900, 1_000] {
        b.feed(DomainEvent::WindowMoved { id: WindowId(9), frame: own, at_ms: SETTLED + at });
        assert!(in_strip(b, 9), "a check at {at} ms");
    }
    for at in [1_100, 1_200, 1_300, 1_400] {
        let frame = match b.target(9) {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, own.w, own.h),
        };
        b.observe_frame(game(9), frame, MON, SETTLED + at);
        assert!(in_strip(b, 9), "at its target at {at} ms");
        for more in [10, 20, 30, 40] {
            b.observe_frame(game(9), own, MON, SETTLED + at + more);
            assert!(in_strip(b, 9), "observed at {} ms", at + more);
        }
    }
}

#[test]
fn a_window_born_fullscreen_that_snaps_back_stays_a_column() {
    fights_back(&mut ruled("open-on-workspace-slot = 1"), ONE);
}

#[test]
fn a_window_born_fullscreen_that_returns_to_an_old_place_stays_a_column() {
    // The 14:46 launch: back to the place it had been parked at, at our own size.
    fights_back(&mut ruled("open-on-workspace-slot = 1"), Rect::new(-2536.0, 50.0, 2528.0, 1340.0));
}

#[test]
fn a_rule_that_tiles_a_window_outranks_the_three_strikes() {
    let mut b = ruled("floating = false");
    let framed = || {
        let mut a = game(9);
        a.style = WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX;
        a
    };
    let own = Rect::new(1234.0, 567.0, 800.0, 600.0);
    for at in [1, 600, 700, 800, 900] {
        b.observe_frame(framed(), own, MON, SETTLED + at);
        assert!(in_strip(&b, 9), "at {at} ms");
    }
    // The person still outranks the rule.
    b.focus(9, SETTLED + 1_000);
    b.press(Action::ToggleWindowFloating, SETTLED + 1_001);
    assert!(!in_strip(&b, 9));
}

#[test]
fn a_window_that_is_not_fullscreen_still_floats_after_three_strikes() {
    let mut b = fullscreen_bench();
    b.lands(2, SETTLED + 2);
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    let mut at = SETTLED + 600;
    for _ in 0..4 {
        b.feed(DomainEvent::WindowMoved { id: WindowId(2), frame: renegade, at_ms: at });
        at += 600;
    }
    assert!(!in_strip(&b, 2));
}

// ------------------------------------------------------------- code-review fixes

fn width_of(b: &Bench, id: u64) -> f64 {
    match b.target(id) {
        Target::MoveAndSize(r) => r.w,
        t => panic!("{t:?}"),
    }
}

#[test]
fn the_fullscreen_window_expelled_from_its_column_brings_the_peer_back() {
    let mut b = Bench::new();
    stacked_pair(&mut b);
    let width = width_of(&b, 2);
    go_fullscreen(&mut b, 3, SETTLED + 3);
    assert!(matches!(b.target(2), Target::MoveOnly { .. }));
    b.press(Action::ExpelWindowToRight, SETTLED + 4);
    assert_eq!(width_of(&b, 2), width, "{:?}", b.target(2));
}

#[test]
fn the_fullscreen_window_closing_brings_the_peer_back() {
    let mut b = Bench::new();
    stacked_pair(&mut b);
    let width = width_of(&b, 2);
    go_fullscreen(&mut b, 3, SETTLED + 3);
    b.feed(DomainEvent::WindowVanished { id: WindowId(3), at_ms: SETTLED + 4 });
    assert_eq!(width_of(&b, 2), width, "{:?}", b.target(2));
}

#[test]
fn a_second_press_is_not_undone_by_the_monitor_sized_frame_still_in_flight() {
    let mut b = fullscreen_bench();
    let width = width_of(&b, 2);
    let thick = || attrs(2, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX, 0);
    b.press(Action::FullscreenWindow, SETTLED + 1);
    b.observe_frame(thick(), ONE, MON, SETTLED + 2);
    b.press(Action::FullscreenWindow, SETTLED + 3);
    b.observe_frame(thick(), ONE, MON, SETTLED + 4);
    assert_eq!(width_of(&b, 2), width, "{:?}", b.target(2));
    b.press(Action::FullscreenWindow, SETTLED + 5);
    assert!(covers_monitor(b.target(2)), "{:?}", b.target(2));
}

#[test]
fn a_verb_fullscreen_window_that_resists_still_floats_after_three_strikes() {
    let mut b = fullscreen_bench();
    b.press(Action::FullscreenWindow, SETTLED + 1);
    b.observe_frame(attrs(2, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX, 0), ONE, MON, SETTLED + 2);
    b.lands(2, SETTLED + 3);
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    let mut at = SETTLED + 600;
    for _ in 0..4 {
        b.feed(DomainEvent::WindowMoved { id: WindowId(2), frame: renegade, at_ms: at });
        at += 600;
    }
    assert!(!in_strip(&b, 2));
}

#[test]
fn a_window_tiled_by_hand_is_not_floated_by_the_fullscreen_verb() {
    let mut b = fullscreen_bench();
    b.born_floating(9, 300.0, SETTLED + 1);
    b.lands(9, SETTLED + 2);
    b.focus(9, SETTLED + 2);
    b.press(Action::ToggleWindowFloating, SETTLED + 3);
    b.lands(9, SETTLED + 4);
    let width = width_of(&b, 9);
    b.press(Action::FullscreenWindow, SETTLED + 5);
    b.lands(9, SETTLED + 6);
    b.press(Action::FullscreenWindow, SETTLED + 7);
    assert!(in_strip(&b, 9));
    assert_eq!(width_of(&b, 9), width, "{:?}", b.target(9));
}

#[test]
fn a_part_scrolled_fullscreen_column_is_drawn_without_a_focus_ring() {
    let mut b = Bench::new();
    b.layout.configure(&niriwin::model::config::Config::default(), &[]);
    b.three_columns();
    b.focus(2, SETTLED);
    go_fullscreen(&mut b, 2, SETTLED + 1);
    b.lands(2, SETTLED + 2);
    let out = b.press(Action::CenterColumn, SETTLED + 3);
    assert!(!has_ring(&out), "{out:?} {:?}", b.target(2));
}

/// A window that *opens* covering its monitor (a game, a player started fullscreen) is a
/// column like any other: fullscreen is the person's to ask for, by the verb or a rule.
#[test]
fn a_window_born_fullscreen_is_tiled_as_an_ordinary_column() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::Tick { at_ms: SETTLED - 1 });
    go_fullscreen(&mut b, 7, SETTLED);
    assert!(b.layout.seats().iter().any(|s| s.window == WindowId(7)), "it joins the strip");
    assert!(!monitor_sized(b.target(7)), "{:?}", b.target(7));
    // The application insisting on the whole monitor does not make it fullscreen either.
    b.lands(7, SETTLED + 1);
    go_fullscreen(&mut b, 7, SETTLED + 2);
    assert!(!monitor_sized(b.target(7)), "{:?}", b.target(7));
}

/// `open-fullscreen = true` keeps the old behaviour for the programs that want it.
#[test]
fn a_rule_with_open_fullscreen_lets_a_window_born_fullscreen_cover_its_monitor() {
    let mut b = ruled("open-fullscreen = true");
    b.observe_frame(game(9), ONE, MON, SETTLED + 1);
    assert!(monitor_sized(b.target(9)), "{:?}", b.target(9));
    assert!(in_strip(&b, 9));
}

/// And a window under that rule that opens framed goes fullscreen all the same.
#[test]
fn a_rule_with_open_fullscreen_takes_a_framed_window_fullscreen() {
    let mut b = ruled("open-fullscreen = true");
    let mut a = game(9);
    a.style = WS_THICKFRAME | WS_CAPTION;
    b.observe_frame(a, Rect::new(100.0, 100.0, 800.0, 600.0), MON, SETTLED + 1);
    assert!(monitor_sized(b.target(9)), "{:?}", b.target(9));
}

/// Monitor-sized wherever the viewport has it: a column not in focus sits beside the view.
fn monitor_sized(t: Target) -> bool {
    matches!(t, Target::MoveAndSize(r) if (r.w, r.h) == (ONE.w, ONE.h))
}
