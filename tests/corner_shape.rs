//! Corner shape: `[window] corners` and the rule key resolve per window, the model says
//! the shape once per change, and the focus ring's radius follows it.

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::{Config, CornerShape};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);

fn attrs(id: u64, class: &str) -> WindowAttrs {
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
        identity: Identity { class: Some(class.into()), exe: None, title: None },
    }
}

struct Bench {
    layout: Layout,
    told: Vec<(WindowId, CornerShape)>,
    ring: Option<CornerShape>,
    placed: Vec<(WindowId, Rect)>,
}

impl Bench {
    fn with(text: &str) -> Bench {
        let mut layout = Layout::new(64);
        layout.configure(&Config::parse(text), &[]);
        let mut b = Bench { layout, told: Vec::new(), ring: None, placed: Vec::new() };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: WORK,
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: WORK,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) {
        for i in self.layout.handle(&event) {
            match i {
                PlacementIntent::Corners { id, shape } => self.told.push((id, shape)),
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        if let Target::MoveAndSize(r) = e.target {
                            self.placed.push((e.id, r));
                        }
                    }
                }
                PlacementIntent::Overlay { hints, .. } => {
                    self.ring = hints.iter().find_map(|h| match h {
                        OverlayHint::FocusRing { corners, .. } => Some(*corners),
                        _ => None,
                    });
                }
                _ => {}
            }
        }
    }

    fn born(&mut self, id: u64, class: &str) {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, class),
            frame: Rect::new(0.0, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms: 1,
        });
        self.feed(DomainEvent::FocusObserved { id: WindowId(id), monitor: MON, has_owner: false, at_ms: 2 });
        self.settle();
    }

    /// Every window arrives where it was last asked to go.
    fn settle(&mut self) {
        for (id, frame) in std::mem::take(&mut self.placed) {
            self.feed(DomainEvent::WindowMoved { id, frame, at_ms: 100 });
        }
    }

    fn press(&mut self, action: Action) {
        let chord = (0..16u32)
            .flat_map(|modifiers| (0..=0xFFu32).map(move |vk| Chord { vk, modifiers }))
            .find(|c| self.layout.bindings().action(*c) == Some(action))
            .expect("bound by default");
        self.feed(DomainEvent::Key { chord, at_ms: 200 });
        self.settle();
    }
}

#[test]
fn the_file_spells_a_shape_globally_and_per_rule() {
    let cfg = Config::parse("[window]\ncorners = \"square\"\n[[window-rule]]\ncorners = \"small\"\nmatch = { class-equals = \"X\" }\n");
    assert_eq!(cfg.corners, CornerShape::Square);
    assert_eq!(cfg.rules[0].properties.corners, Some(CornerShape::Small));
    assert_eq!(Config::default().corners, CornerShape::Round);
    let bad = Config::parse("[window]\ncorners = \"pointy\"\n");
    assert_eq!(bad.corners, CornerShape::Round, "a word nobody knows is stepped over");
    assert!(!bad.diagnostics.is_empty());
}

#[test]
fn a_rule_overrides_the_global_shape_and_the_ring_follows_the_window() {
    let mut b = Bench::with(
        "[window]\ncorners = \"square\"\n[[window-rule]]\ncorners = \"small\"\nmatch = { class-equals = \"Rounded\" }\n",
    );
    b.born(1, "Plain");
    assert_eq!(b.told, vec![(WindowId(1), CornerShape::Square)], "the global shape, said once");
    assert_eq!(b.ring, Some(CornerShape::Square));

    b.born(2, "Rounded");
    assert_eq!(b.told.last(), Some(&(WindowId(2), CornerShape::Small)));
    assert_eq!(b.ring, Some(CornerShape::Small), "the focused window's own shape");

    b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 300 });
    assert_eq!(b.ring, Some(CornerShape::Square));
    assert_eq!(b.told.len(), 2, "nothing is said again while nothing changed");
}

#[test]
fn the_ring_keeps_the_windows_shape_when_it_fills_its_area() {
    // Windows keeps a full-width window rounded (only a maximized one is square), so the
    // ring around it keeps the window's shape: nothing straightens it.
    let mut b = Bench::with("[layout]\ngap = 0\nmargin = 8\n[bindings]\ntoggle-full-width = \"Alt+M\"\n[appearance]\nring = 4\ntab-strip = 0\n");
    b.born(1, "Plain");
    assert_eq!(b.ring, Some(CornerShape::Round));
    b.press(Action::ToggleFullWidth);
    assert_eq!(b.ring, Some(CornerShape::Round), "full width: still the window's shape");
}

#[test]
fn the_radius_is_the_shapes() {
    let sensed = 8.0;
    assert_eq!(CornerShape::Round.radius(sensed), 8.0);
    assert_eq!(CornerShape::Small.radius(sensed), 4.0);
    assert_eq!(CornerShape::Square.radius(sensed), 0.0);
    assert_eq!(CornerShape::Round.radius(0.0), 0.0, "a window seen square on screen");
}

#[test]
fn the_rule_editor_sets_writes_and_reads_back_a_shape_and_refuses_a_word_it_does_not_know() {
    use niriwin::model::rule_editor::{edit, effects_set, rules_toml, RuleEffect};
    use niriwin::model::rules::{Properties, Rule};
    use niriwin::model::settings::Value;
    let mut cfg = Config::parse("");
    cfg.rules.push(Rule { criteria: Vec::new(), properties: Properties::default(), any_of: Vec::new(), exceptions: Vec::new(), parent_any_of: Vec::new(), origin: None, name: None });
    let say = |w: &str| Value::Ruled { index: 0, inner: Box::new(Value::Text(w.into())) };
    assert!(edit(&mut cfg, "rule.corners", &say("square")));
    assert!(!edit(&mut cfg, "rule.corners", &say("pointy")));
    let text = rules_toml(&cfg);
    assert!(text.contains("corners = \"square\""), "{text}");
    let back = Config::parse(&text);
    assert_eq!(back.rules[0].properties.corners, Some(CornerShape::Square));
    assert_eq!(effects_set(&back.rules[0].properties), vec![RuleEffect::Corners]);
    assert!(edit(&mut cfg, "rule.corners", &say("")), "(none) clears it");
    assert_eq!(cfg.rules[0].properties.corners, None);
}
