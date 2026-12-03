//! The content drag and the Windows foreground: nothing we do moves it while the load is
//! carried (that would cut the source's drag), and on button-up the window under the
//! pointer is focused as if clicked. Only `DomainEvent`s in, only intents out.

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, ContentDragEvent, DomainEvent, MonitorDesc, MouseButton, PointerInput, ZoneSpot,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::VK_ESCAPE;
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);

struct Bench {
    layout: Layout,
    rects: Vec<(WindowId, Rect)>,
}

impl Bench {
    /// Two settled windows, the second focused.
    fn new() -> Bench {
        let mut b = Bench { layout: Layout::new(64), rects: Vec::new() };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: DESKTOP,
                work_area: DESKTOP,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        // The shelf is the one bar zone left; a bar with none does not see the load.
        let mut c = Config::default();
        c.content_drag.shelf = true;
        b.feed(DomainEvent::Configured { config: Box::new(c), at_ms: 0 });
        for (id, x) in [(1u64, 0.0), (2, 400.0)] {
            b.feed(DomainEvent::WindowObserved {
                attrs: WindowAttrs {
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
                    identity: Identity {
                        class: Some("Window".to_string()),
                        exe: Some(r"C:\w.exe".to_string()),
                        title: Some(String::new()),
                    },
                },
                frame: Rect::new(x, 100.0, 400.0, 600.0),
                minimized: false,
                monitor: MON,
                at_ms: id,
            });
        }
        b.focus(2, 5);
        for (id, r) in b.rects.clone() {
            b.feed(DomainEvent::WindowMoved { id, frame: r, at_ms: 10 });
        }
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(batch) = i {
                for e in batch.entries() {
                    if let Target::MoveAndSize(r) = e.target {
                        self.rects.retain(|(id, _)| *id != e.id);
                        self.rects.push((e.id, r));
                    }
                }
            }
        }
        out
    }

    fn focus(&mut self, id: u64, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved { id: WindowId(id), monitor: MON, has_owner: false, at_ms });
    }

    fn drag(&mut self, event: ContentDragEvent, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::ContentDrag { event, at_ms })
    }

    fn enter(&mut self) {
        self.drag(ContentDragEvent::Enter { monitor: MON, shelvable: false }, 20);
    }

    fn move_to(&mut self, (x, y): (f64, f64)) {
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x, y }, at_ms: 25 });
    }

    fn up(&mut self) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Pointer {
            input: PointerInput::Button { button: MouseButton::Left, down: false },
            at_ms: 40,
        })
    }

    /// The centre of a window as the model last placed it.
    fn centre(&self, id: u64) -> (f64, f64) {
        let r = self.rects.iter().find(|(w, _)| *w == WindowId(id)).expect("placed").1;
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn verb(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    return self.feed(DomainEvent::Key { chord, at_ms });
                }
            }
        }
        panic!("{action} is not in the default table");
    }
}

fn focuses(out: &[PlacementIntent]) -> Vec<WindowId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::Focus { id } => Some(*id),
            _ => None,
        })
        .collect()
}

fn scrolled(out: &[PlacementIntent]) -> bool {
    out.iter().any(|i| matches!(i, PlacementIntent::Batch(_)))
}

#[test]
fn a_strip_verb_during_the_drag_moves_only_the_model_s_focus() {
    let mut b = Bench::new();
    let outside = b.verb(Action::FocusColumnLeft, 15);
    assert_eq!(focuses(&outside), vec![WindowId(1)], "outside a drag the foreground moves");
    b.focus(2, 16);

    b.enter();
    let out = b.verb(Action::FocusColumnLeft, 30);
    assert!(focuses(&out).is_empty(), "{out:?}");
}

#[test]
fn the_button_coming_up_focuses_the_window_under_the_pointer() {
    let mut b = Bench::new();
    b.enter();
    b.drag(ContentDragEvent::Leave { monitor: MON }, 22);
    let p = b.centre(1);
    b.move_to(p);
    let out = b.up();
    assert_eq!(focuses(&out), vec![WindowId(1)], "{out:?}");
    assert!(!scrolled(&out), "the drop leaves the strip where it is");
}

#[test]
fn esc_focuses_nothing_and_leaves_the_scroll() {
    let mut b = Bench::new();
    b.enter();
    let p = b.centre(1);
    b.move_to(p);
    let out = b.feed(DomainEvent::Key { chord: Chord { vk: VK_ESCAPE, modifiers: 0 }, at_ms: 30 });
    assert!(focuses(&out).is_empty(), "{out:?}");
    assert!(!scrolled(&out), "{out:?}");
}

#[test]
fn a_release_over_the_bar_focuses_nothing() {
    let mut b = Bench::new();
    b.enter();
    let p = b.centre(1);
    b.move_to(p);
    b.drag(ContentDragEvent::Over { monitor: MON, spot: Some(ZoneSpot::Shelf) }, 26);
    let out = b.up();
    assert!(focuses(&out).is_empty(), "{out:?}");
}

#[test]
fn leaving_the_bar_makes_the_window_under_the_pointer_the_target_again() {
    let mut b = Bench::new();
    b.enter();
    b.drag(ContentDragEvent::Over { monitor: MON, spot: None }, 22);
    b.drag(ContentDragEvent::Leave { monitor: MON }, 23);
    let p = b.centre(1);
    b.move_to(p);
    assert_eq!(focuses(&b.up()), vec![WindowId(1)]);
}

#[test]
fn with_the_keyboard_switch_off_the_verbs_behave_as_outside_a_drag() {
    let mut b = Bench::new();
    let mut c = Config::default();
    c.content_drag.shelf = true;
    c.content_drag.keyboard = false;
    b.feed(DomainEvent::Configured { config: Box::new(c), at_ms: 6 });
    b.enter();
    let out = b.verb(Action::FocusColumnLeft, 30);
    assert_eq!(focuses(&out), vec![WindowId(1)], "{out:?}");
}
