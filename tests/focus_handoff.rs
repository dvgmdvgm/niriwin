//! Who holds focus when a column is born or dies - niri's rules, read off its
//! `scrolling.rs` (`add_column`, `remove_column_by_idx`), plus the one fact Windows
//! adds: a newborn is often activated **before** it is visible, so its activation
//! reaches the model before the window does.
//!
//! Events in, intents out; no Win32 name appears.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const ONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);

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
    clock: u64,
}

impl Bench {
    /// Columns 1..=n born before the gate, in desktop order; then the gate.
    fn with(n: u64) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bindings: Bindings::new(),
            clock: 0,
        };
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
        for id in 1..=n {
            b.born(id, id as f64 * 100.0);
        }
        let at_ms = b.at();
        b.feed(DomainEvent::Tick { at_ms });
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

    fn born(&mut self, id: u64, x: f64) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    fn activate(&mut self, id: u64) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: MON,
            has_owner: false,
            at_ms,
        })
    }

    fn minimize(&mut self, id: u64) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::MinimizedChanged {
            id: WindowId(id),
            minimized: true,
            at_ms,
        })
    }

    fn close(&mut self, id: u64) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::WindowVanished {
            id: WindowId(id),
            at_ms,
        })
    }

    fn press(&mut self, action: Action) -> Vec<PlacementIntent> {
        let chord = (0..16u32)
            .flat_map(|m| (0..=0xFFu32).map(move |vk| Chord { vk, modifiers: m }))
            .find(|c| self.bindings.action(*c) == Some(action))
            .expect("in the default table");
        let at_ms = self.at();
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    fn x(&self, id: u64) -> f64 {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r.x,
            Target::MoveOnly { x, .. } => x,
        }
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

#[test]
fn closing_a_newborn_hands_focus_back_to_the_column_it_was_opened_from() {
    let mut b = Bench::with(2);
    b.activate(1);
    // Opened from column 1: born right of it, [1, 3, 2], and activated by Windows.
    b.born(3, 2400.0);
    b.activate(3);
    // niri's `activate_prev_column_on_removal`: back to 1, not to 2 that slid in.
    assert_eq!(focused(&b.close(3)), vec![1]);
}

#[test]
fn the_way_back_is_forgotten_once_focus_has_left_the_newborn() {
    let mut b = Bench::with(2);
    b.activate(1);
    b.born(3, 2400.0);
    b.activate(3);
    b.activate(2);
    b.activate(3);
    // A different column was activated in between: niri resets the flag, and the
    // ordinary rule answers - the column that slid into the slot.
    assert_eq!(focused(&b.close(3)), vec![2]);
}

#[test]
fn the_handoff_steps_over_a_minimized_column() {
    let mut b = Bench::with(3);
    b.minimize(3);
    b.activate(2);
    // Column 3 slides into the slot but is in the taskbar; focusing it focuses
    // nothing anyone can see. The nearest column on screen answers.
    assert_eq!(focused(&b.close(2)), vec![1]);
}

#[test]
fn nothing_on_screen_left_means_no_handoff_at_all() {
    let mut b = Bench::with(2);
    b.minimize(2);
    b.activate(1);
    assert!(focused(&b.close(1)).is_empty());
}

#[test]
fn a_newborn_activated_before_it_was_adopted_is_the_focused_column() {
    let mut b = Bench::with(2);
    b.activate(2);
    // Windows activates the window while it is still invisible: the activation is
    // heard for a window the model does not hold yet.
    b.activate(3);
    b.born(3, 0.0);
    // [1, 2, 3] - and the next step is counted from 3, the window the user is in.
    assert_eq!(focused(&b.press(Action::FocusColumnLeft)), vec![2]);
}

#[test]
fn a_newborn_activated_before_adoption_is_scrolled_into_view() {
    let mut b = Bench::with(3);
    b.activate(3);
    b.activate(4);
    b.born(4, 0.0);
    // Four thirds do not fit: the viewport moved so the newborn is on screen.
    assert!(b.x(4) >= 0.0 && b.x(4) < 2560.0, "newborn at {}", b.x(4));
}

// ------------------------------------------------------------------ minimizing

#[test]
fn minimizing_the_focused_column_hands_focus_to_its_neighbour() {
    let mut b = Bench::with(3);
    b.activate(2);
    // Minimize is a column leaving the screen: the same handoff as a close, and the
    // column now in its place on screen is 3.
    assert_eq!(focused(&b.minimize(2)), vec![3]);
}

#[test]
fn minimizing_a_newborn_returns_to_the_column_it_was_opened_from() {
    let mut b = Bench::with(2);
    b.activate(1);
    b.born(3, 2400.0);
    b.activate(3);
    assert_eq!(focused(&b.minimize(3)), vec![1]);
}

#[test]
fn minimizing_a_window_without_focus_moves_no_focus() {
    let mut b = Bench::with(3);
    b.activate(1);
    assert!(focused(&b.minimize(3)).is_empty());
}

#[test]
fn minimizing_one_window_of_a_column_focuses_its_visible_partner() {
    let mut b = Bench::with(2);
    b.activate(2);
    // The left-hand neighbour joins this column, focused: one step left, then sent right.
    b.press(Action::FocusColumnLeft);
    b.press(Action::ConsumeOrExpelWindowRight);
    b.activate(2);
    // The column is still on screen: focus stays in it, on the window that is.
    assert_eq!(focused(&b.minimize(2)), vec![1]);
}

/// Audit 2026-11 (F-LIFE-4): an activation remembered for a window that has since died is
/// not an activation of the next window Windows gives the same handle. The handoff put
/// focus on 2; a newborn reusing 3's handle must not steal it without being activated.
#[test]
fn a_dead_windows_activation_does_not_focus_a_newborn_on_its_recycled_handle() {
    let mut b = Bench::with(3);
    b.activate(3);
    b.close(3);
    b.born(3, 300.0);
    // Focus is read back through the verb that moves from it: one step left of 2 is 1,
    // one step left of a stolen 3 would be 2.
    let out = b.press(Action::FocusColumnLeft);
    let to = out.iter().find_map(|i| match i {
        PlacementIntent::Focus { id } => Some(*id),
        _ => None,
    });
    assert_eq!(to, Some(WindowId(1)), "the recycled handle took focus it was never given");
}

/// The control for the test above: a newborn nobody activated does not take focus either.
#[test]
fn a_newborn_nobody_activated_leaves_focus_where_it_was() {
    let mut b = Bench::with(3);
    b.activate(2);
    b.born(4, 400.0);
    let out = b.press(Action::FocusColumnLeft);
    let to = out.iter().find_map(|i| match i {
        PlacementIntent::Focus { id } => Some(*id),
        _ => None,
    });
    assert_eq!(to, Some(WindowId(1)));
}
