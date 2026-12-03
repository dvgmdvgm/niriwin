//! **The pin**, at the seam: one gesture, no mode, and the one narrow hole in the ban
//! on writing the always-on-top bit.
//!
//! Four things are proved here, and each is a promise ticket 34 made:
//!
//! * `toggle-window-pinned` is a placement intent and **the model does not change by one
//!   bit** - the direction is read from what reality last showed, and the pin comes back
//!   as the ordinary observation of a style bit;
//! * a pinned window is out of the tiling dance through the mechanism that already
//!   existed - the predicate sends a topmost window to the floating layer - and not
//!   through a rule of its own;
//! * **no automatic ever writes the bit**: the gesture is the only producer of the
//!   intent, so a pin the program did not set is never dropped behind the user's back,
//!   and sinking a pinned window stays not expressible rather than refused;
//! * the curtain registers its stand-ins **deepest first**, which is what stops a float
//!   flashing to the front on every scroll.
//!
//! Events in, intents out. Nothing below reads a private field, sleeps, or touches Win32
//! - the last test calls a pure ordering function and hands it the numbers itself.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_EX_TOPMOST, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::shell::zorder;

const MON: MonitorId = MonitorId(1);
const ONE: Rect = Rect::new(0.0, 0.0, 2400.0, 1000.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2400.0, 960.0);
/// Air off: this file is about who is pinned, not about where the margins are.
/// `switch-focus-between-floating-and-tiling` ships with no default chord, so the file
/// gives it one - the ordinary way a user reaches it.
const NO_AIR: &str = "[layout]\ngap = 0\nmargin = 0\n\
                      [bindings]\nswitch-focus-between-floating-and-tiling = \"Alt+V\"\n";

fn attrs(id: u64, ex_style: u32) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
        ex_style,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

fn pins(intents: &[PlacementIntent]) -> Vec<(u64, bool)> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::PinWindow { id, pinned } => Some((id.0, *pinned)),
            _ => None,
        })
        .collect()
}

fn stack(intents: &[PlacementIntent]) -> Option<(Vec<u64>, bool)> {
    intents.iter().find_map(|i| match i {
        PlacementIntent::FloatingLayer { floats, sunken, .. } => {
            Some((floats.iter().map(|w| w.0).collect(), *sunken))
        }
        _ => None,
    })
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
        let cfg = niriwin::model::config::Config::parse(NO_AIR);
        assert!(cfg.apply_bindings(&mut b.bindings).is_empty());
        assert!(b
            .layout
            .configure(&niriwin::model::config::Config::parse(NO_AIR), &[])
            .is_empty());
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: ONE,
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: ONE,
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

    /// One observation of a window, with whatever extended style reality shows.
    fn observe(&mut self, id: u64, ex_style: u32, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, ex_style),
            frame: Rect::new(id as f64 * 100.0, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    fn born(&mut self, id: u64, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(id, 0, at_ms)
    }

    /// The gesture's effect coming back from reality: the window is observed carrying
    /// the bit now, exactly as it would be after the application pinned itself.
    fn observed_pinned(&mut self, id: u64, yes: bool, at_ms: u64) -> Vec<PlacementIntent> {
        self.observe(id, if yes { WS_EX_TOPMOST } else { 0 }, at_ms)
    }

    fn focus(&mut self, id: u64, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: MON,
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

    fn two_columns(&mut self) {
        self.born(1, 1);
        self.born(2, 2);
        self.focus(1, 3);
    }
}

// ------------------------------------------------------------------------- the gesture

#[test]
fn pinning_is_an_intent_and_the_model_does_not_change_by_one_bit() {
    let mut b = Bench::new();
    b.two_columns();
    let before = b.placed.clone();

    let out = b.press(Action::ToggleWindowPinned, 10);
    assert_eq!(
        out,
        vec![PlacementIntent::PinWindow {
            id: WindowId(1),
            pinned: true,
        }],
        "one intent, no batch, no focus, no diagnostic"
    );
    assert_eq!(b.placed, before, "not one window was asked to move");

    // **Said twice, it asks for the same thing twice.** Nothing about the first ask was
    // written down: the direction comes from the bit reality last showed, and reality
    // has not spoken since. This is the whole of "the model does not change by one bit".
    assert_eq!(b.press(Action::ToggleWindowPinned, 11), out);

    // Reality speaks - the same door the application's own pin comes through - and only
    // now does the gesture turn round.
    b.observed_pinned(1, true, 12);
    assert_eq!(
        pins(&b.press(Action::ToggleWindowPinned, 13)),
        vec![(1, false)],
        "the pin is read from reality, never remembered here"
    );
}

#[test]
fn the_gesture_addresses_the_float_the_foreground_is_on() {
    let mut b = Bench::new();
    b.two_columns();
    // Window 2 leaves the strip by the manual toggle and takes the foreground with it,
    // which leaves the *strip's* focus on window 1 - so the two answers differ here.
    b.focus(2, 10);
    b.press(Action::ToggleWindowFloating, 11);

    assert_eq!(
        pins(&b.press(Action::ToggleWindowPinned, 12)),
        vec![(2, true)],
        "a float has no column to be found through, so the layer's focus answers first"
    );
}

// ------------------------------------------------------------------- out of the dance

#[test]
fn a_pinned_window_falls_out_of_the_tiling_dance_through_the_predicate() {
    let mut b = Bench::new();
    b.two_columns();
    let width = match b.placed[&WindowId(1)] {
        Target::MoveAndSize(r) => r.w,
        Target::MoveOnly { .. } => panic!("column 1 is on screen"),
    };

    // The pin lands. No rule of its own fires: the predicate's style tier already sends
    // a topmost window to the floating layer, and the layer is not tiled.
    b.observed_pinned(1, true, 20);
    b.observed_pinned(2, false, 21);
    match b.placed[&WindowId(2)] {
        Target::MoveAndSize(r) => {
            assert_eq!(r.x, 0.0, "the strip closed over the window that left it");
            assert_eq!(r.w, width, "and the columns keep the width they had");
        }
        Target::MoveOnly { .. } => panic!("column 2 is on screen"),
    }

    // And unpinning puts it back with no further ceremony - the tier is stateless, so
    // the next observation is the whole of the way home.
    b.observed_pinned(1, false, 22);
    match b.placed[&WindowId(1)] {
        Target::MoveAndSize(r) => assert_eq!(r.w, width),
        Target::MoveOnly { .. } => panic!("window 1 is back on the strip"),
    }
}

#[test]
fn sinking_a_pinned_window_is_not_expressible_rather_than_refused() {
    let mut b = Bench::new();
    b.two_columns();
    b.born(3, 4);
    // One window pinned by the gesture, one ordinary float to prove the layer is being
    // written at all.
    b.press(Action::ToggleWindowPinned, 10);
    b.observed_pinned(1, true, 11);
    b.focus(3, 12);
    b.press(Action::ToggleWindowFloating, 13);

    let out = b.press(Action::ToggleFloatingLayer, 14);
    assert_eq!(
        stack(&out),
        Some((vec![3], true)),
        "the pinned window is in no stacking list: every call the sink makes would strip \
         its bit, and after a crash nobody could put it back"
    );
    let out = b.press(Action::ToggleFloatingLayer, 14);
    assert_eq!(stack(&out), Some((vec![3], false)), "and none on the way up");
}

#[test]
fn nothing_but_the_gesture_ever_asks_for_the_bit_to_be_written() {
    let mut b = Bench::new();
    let mut seen = Vec::new();
    let mut watch = |out: Vec<PlacementIntent>| seen.extend(pins(&out));

    // A whole session's worth of the events that touch the layer: births, a pin arriving
    // from outside, focus landing on a float and on a column, the layer sinking and
    // rising, a window moving to the layer and back, and the rescan tick.
    watch(b.observe(1, 0, 1));
    watch(b.observe(2, 0, 2));
    watch(b.observe(3, WS_EX_TOPMOST, 3));
    watch(b.focus(1, 4));
    watch(b.focus(3, 5));
    watch(b.press(Action::ToggleFloatingLayer, 6));
    watch(b.press(Action::ToggleFloatingLayer, 7));
    watch(b.press(Action::ToggleWindowFloating, 8));
    watch(b.press(Action::ToggleWindowFloating, 9));
    watch(b.press(Action::SwitchFocusBetweenFloatingAndTiling, 10));
    watch(b.feed(DomainEvent::Tick { at_ms: 11 }));
    // The foreign pin is still there after all of it, and was never asked about.
    watch(b.observe(3, WS_EX_TOPMOST, 12));

    assert!(
        seen.is_empty(),
        "a bit the program did not set is never touched behind the user's back: {seen:?}"
    );
}

// --------------------------------------------------------- the way into the layer

#[test]
fn the_keyboard_goes_into_the_floating_layer_and_comes_back_to_the_column_it_left() {
    let mut b = Bench::new();
    b.two_columns();
    // Window 2 goes to the layer; focus follows it there, so it is brought back to the
    // strip first - the round trip below has to start on a column.
    b.focus(2, 10);
    b.press(Action::ToggleWindowFloating, 11);
    b.press(Action::SwitchFocusBetweenFloatingAndTiling, 12);
    let before = b.placed.clone();

    let out = b.press(Action::SwitchFocusBetweenFloatingAndTiling, 13);
    assert_eq!(focused(&out), vec![2], "into the layer, onto its one member");
    assert_eq!(
        stack(&out),
        Some((vec![2], false)),
        "and the layer comes up with it, exactly as an activation raises it"
    );
    assert_eq!(b.placed, before, "not one window was asked to move");

    let out = b.press(Action::SwitchFocusBetweenFloatingAndTiling, 14);
    assert_eq!(focused(&out), vec![1], "and back to the column focus was in");
    assert_eq!(b.placed, before);
}

#[test]
fn there_is_nowhere_to_go_when_the_layer_is_empty() {
    let mut b = Bench::new();
    b.two_columns();
    assert!(
        b.press(Action::SwitchFocusBetweenFloatingAndTiling, 10)
            .is_empty(),
        "a silent no-op, not a focus thrown at a window that is not there"
    );
}

#[test]
fn going_into_a_sunken_layer_raises_it() {
    let mut b = Bench::new();
    b.two_columns();
    b.focus(2, 10);
    b.press(Action::ToggleWindowFloating, 11);
    b.press(Action::SwitchFocusBetweenFloatingAndTiling, 12);
    let out = b.press(Action::ToggleFloatingLayer, 13);
    assert_eq!(stack(&out), Some((vec![2], true)), "down where the user put it");

    let out = b.press(Action::SwitchFocusBetweenFloatingAndTiling, 14);
    assert_eq!(
        stack(&out),
        Some((vec![2], false)),
        "there is no arrangement where the float in focus is under the columns"
    );
}

// -------------------------------------------------------------- the curtain's depth

#[test]
fn curtain_stand_ins_are_registered_deepest_first() {
    // The numbers are positions in the ordinary band - `0` is the top - one per
    // participant, in the order the model listed them. DWM composes thumbnails in
    // registration order, so registering deepest first is what gives a stand-in the
    // depth its window actually has.
    //
    // The complaint this repairs: the model appends floats **last**, so a float that is
    // in fact the deepest of the three used to be drawn in front of both columns for the
    // length of every scroll. Now it registers first.
    assert_eq!(zorder::deepest_first(&[2, 0, 5]), vec![2, 0, 1]);

    // The rule is depth and not a boolean about floats: a float that really is on top
    // keeps the front row, and one in the middle lands in the middle.
    assert_eq!(zorder::deepest_first(&[2, 5, 0]), vec![1, 0, 2]);
    assert_eq!(zorder::deepest_first(&[5, 1, 3]), vec![0, 2, 1]);

    // A window the band does not hold reads as `0`: the band excludes exactly the
    // always-on-top ones, and above the band is where a pinned window belongs.
    assert_eq!(zorder::deepest_first(&[0, 4]), vec![1, 0]);

    // Ties keep the order they came in, so a desktop the band cannot answer for at all
    // is registered exactly as the model listed it - the old behaviour, and no worse.
    assert_eq!(zorder::deepest_first(&[0, 0, 0]), vec![0, 1, 2]);
    assert!(zorder::deepest_first(&[]).is_empty());
}

#[test]
fn only_a_screen_filling_still_stand_in_is_sunk() {
    // Moving a column swaps it with its neighbour while the viewport follows it: the
    // pilot stands still and the neighbour travels across it. At an ordinary width the
    // pilot keeps its own depth - the top - so the strip passes underneath it.
    assert!(!zorder::hides_the_crossing(960.0, 2560.0));
    assert!(!zorder::hides_the_crossing(2000.0, 2560.0));

    // The column that fills the screen is the exception this rule was written for: two
    // full-width columns swapping showed nothing moving at all, the crossing sweeping
    // past behind a thumbnail of the screen. Gaps and margins keep such a column a little
    // short of the work area, so the test is not equality.
    assert!(zorder::hides_the_crossing(2544.0, 2560.0));
    assert!(zorder::hides_the_crossing(2560.0, 2560.0));
}
