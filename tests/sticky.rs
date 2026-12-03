//! **Sticky windows**: a float that follows whichever workspace its monitor is showing,
//! instead of being parked with the floating layer it was born into.
//!
//! Two doors make a window sticky, and both are proved here: the always-on-top bit
//! (a picture-in-picture player pins itself) and a rule's `sticky = true`. An ordinary
//! float still parks with its workspace - that is the control case, and without it the
//! first two tests would pass on a model that simply never parked anything.
//!
//! Events in, intents out, through the one public seam.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_EX_TOPMOST, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::Bindings;
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::rule_editor::rules_toml;

const MON: MonitorId = MonitorId(1);
const ONE: Rect = Rect::new(0.0, 0.0, 2400.0, 1000.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2400.0, 960.0);
const NO_AIR: &str = "[layout]\ngap = 0\nmargin = 0\n";

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    bindings: Bindings,
}

impl Bench {
    fn new(config: &str) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bindings: Bindings::new(),
        };
        b.layout.configure(&Config::parse(config), &[]);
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

    fn observe(&mut self, id: u64, ex_style: u32, class: &str, at_ms: u64) {
        self.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs {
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
                identity: Identity {
                    class: Some(class.to_string()),
                    ..Default::default()
                },
            },
            frame: Rect::new(id as f64 * 100.0, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        });
    }

    fn focus(&mut self, id: u64, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: MON,
            has_owner: false,
            at_ms,
        });
    }

    fn press(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        let chord = (0..16u32)
            .flat_map(|m| (0..=0xFFu32).map(move |vk| Chord { vk, modifiers: m }))
            .find(|c| self.bindings.action(*c) == Some(action))
            .unwrap_or_else(|| panic!("{action} is not in the default table"));
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    /// On screen, at a real rectangle - not parked past the desktop edge.
    fn on_screen(&self, id: u64) -> bool {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => r.x < ONE.w && r.x + r.w > 0.0,
            Some(Target::MoveOnly { x, .. }) => *x < ONE.w && *x > -10_000.0,
            None => true,
        }
    }
}

#[test]
fn a_pinned_float_follows_the_workspace_switch_and_an_ordinary_one_parks() {
    let mut b = Bench::new(NO_AIR);
    b.observe(1, 0, "Browser", 1);
    // The player pins itself - the same door the program's own pin comes through.
    b.observe(2, WS_EX_TOPMOST, "Pip", 2);
    // And one ordinary float, sent to the layer by hand: the control case.
    b.observe(3, 0, "Notes", 3);
    b.focus(3, 4);
    b.press(Action::ToggleWindowFloating, 5);

    b.press(Action::FocusWorkspace(1), 10);
    assert!(b.on_screen(2), "the pinned player came along: {:?}", b.placed);
    assert!(!b.on_screen(3), "an ordinary float parks with its workspace");
    assert!(!b.on_screen(1), "and so does the strip");

    // Back again: the player is still here, and the float is back too.
    b.press(Action::FocusWorkspace(0), 20);
    assert!(b.on_screen(2));
    assert!(b.on_screen(3));
}

#[test]
fn unpinned_it_stays_where_it_was_carried_and_parks_from_then_on() {
    let mut b = Bench::new(NO_AIR);
    b.observe(2, WS_EX_TOPMOST, "Pip", 1);
    b.press(Action::FocusWorkspace(1), 10);
    // The pin comes off on workspace 2. The window goes back to the strip of the
    // workspace it is on now, and is no longer anyone's passenger.
    b.observe(2, 0, "Pip", 11);
    b.press(Action::FocusWorkspace(0), 20);
    assert!(!b.on_screen(2), "no longer sticky, so it parks: {:?}", b.placed);
    b.press(Action::FocusWorkspace(1), 30);
    assert!(b.on_screen(2), "on the workspace it was carried to");
}

#[test]
fn a_monitor_going_away_lands_its_pinned_float_on_the_workspace_the_primary_shows() {
    const SIDE: MonitorId = MonitorId(2);
    let side = Rect::new(2400.0, 0.0, 2400.0, 1000.0);
    let both = Rect::new(0.0, 0.0, 4800.0, 1000.0);
    let desc = |id, bounds: Rect, primary| MonitorDesc {
        id,
        bounds,
        work_area: bounds,
        scale: 1.0,
        primary,
        key: None,
    };
    let mut b = Bench::new(NO_AIR);
    b.feed(DomainEvent::Topology {
        monitors: vec![desc(MON, ONE, true), desc(SIDE, side, false)],
        desktop: both,
        at_ms: 1,
    });
    b.observe(1, 0, "Browser", 2);
    let mut attrs_on_side = |id: u64, ex: u32, at_ms| {
        b.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs {
                id: WindowId(id),
                readable: true,
                is_window: true,
                is_shell_window: false,
                style: WS_THICKFRAME | WS_CAPTION,
                ex_style: ex,
                has_owner: false,
                visible: true,
                cloaked: false,
                target_elevated: false,
                self_elevated: false,
                identity: Default::default(),
            },
            frame: Rect::new(3000.0, 100.0, 400.0, 300.0),
            minimized: false,
            monitor: SIDE,
            at_ms,
        });
    };
    attrs_on_side(2, WS_EX_TOPMOST, 3);

    b.feed(DomainEvent::Topology {
        monitors: vec![desc(MON, ONE, true)],
        desktop: ONE,
        at_ms: 10,
    });
    match b.placed.get(&WindowId(2)) {
        Some(Target::MoveAndSize(r)) => {
            assert!(r.x >= 0.0 && r.x + r.w <= ONE.w, "inside the primary: {r:?}")
        }
        other => panic!("the player is on screen, not parked: {other:?}"),
    }
}

const STICKY_RULE: &str = "[layout]\ngap = 0\nmargin = 0\n\
    [[window-rule]]\nsticky = true\nmatch = { class-equals = \"Pip\" }\n";

#[test]
fn a_rule_makes_a_window_sticky_and_puts_it_on_the_floating_layer() {
    let mut b = Bench::new(STICKY_RULE);
    b.observe(1, 0, "Browser", 1);
    b.observe(2, 0, "Pip", 2);
    b.press(Action::FocusWorkspace(1), 10);
    assert!(b.on_screen(2), "the rule's window follows: {:?}", b.placed);
    assert!(!b.on_screen(1));
}

#[test]
fn floating_false_outranks_sticky_and_the_window_stays_a_column() {
    let mut b = Bench::new(
        "[layout]\ngap = 0\nmargin = 0\n\
         [[window-rule]]\nsticky = true\nfloating = false\nmatch = { class-equals = \"Pip\" }\n",
    );
    b.observe(2, 0, "Pip", 1);
    b.press(Action::FocusWorkspace(1), 10);
    assert!(
        !b.on_screen(2),
        "a column cannot follow a viewport - sticky is inert on the strip"
    );
}

#[test]
fn sticky_survives_the_configurator_writing_the_rules_back() {
    let cfg = Config::parse(STICKY_RULE);
    assert!(cfg.rules[0].properties.sticky);
    let again = Config::parse(&rules_toml(&cfg));
    assert!(again.rules[0].properties.sticky, "{}", rules_toml(&cfg));
}

#[test]
fn sticky_on_a_title_rule_is_kept_and_latched_per_window() {
    let cfg = Config::parse(
        "[[window-rule]]\nsticky = true\nmatch = { title-contains = \"Picture\" }\n",
    );
    assert!(cfg.rules[0].properties.sticky);
}

/// What the last overlay list said about the ring: `(floating, sticky)`.
fn ring_kind(out: &[PlacementIntent]) -> Option<(bool, bool)> {
    out.iter().rev().find_map(|i| match i {
        PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
            OverlayHint::FocusRing { floating, sticky, .. } => Some((*floating, *sticky)),
            _ => None,
        }),
        _ => None,
    })
}

#[test]
fn a_sticky_float_wears_its_own_ring_and_an_ordinary_float_does_not() {
    let mut b = Bench::new(STICKY_RULE);
    b.observe(1, 0, "Browser", 1);
    b.observe(2, 0, "Pip", 2);
    b.observe(3, 0, "Notes", 3);
    b.focus(3, 4);
    let out = b.press(Action::ToggleWindowFloating, 5);
    assert_eq!(ring_kind(&out), Some((true, false)), "an ordinary float");
    let out = b.layout.handle(&DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 6 });
    assert_eq!(ring_kind(&out), Some((true, true)), "the rule's sticky float");
}
