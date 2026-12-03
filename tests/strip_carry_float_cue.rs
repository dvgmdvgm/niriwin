//! One-scene stage 3, ticket 07: a float whose carry would change its stickiness is shown in the
//! strip as a thumbnail in the new target's colour, its real window hidden. Through the layout seam.

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{DragLevel, OverlayHint, PlacementIntent};
use niriwin::model::layout::Layout;

use MouseButton::{Middle as M, Right as R};

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const FLOAT: &str = "[layout]\ngap = 0\nmargin = 0\n[[window-rule]]\nfloating = true\nmatch = { class-equals = \"Flt\" }\n";
const RULE: &str = "[layout]\ngap = 0\nmargin = 0\n[[window-rule]]\nfloating = true\nsticky = true\nmatch = { class-equals = \"Flt\" }\n";
const FRAME: Rect = Rect::new(700.0, 150.0, 300.0, 300.0);

struct Bench {
    layout: Layout,
    ex: u32,
    /// Everything the layout said, in order.
    said: Vec<PlacementIntent>,
}

impl Bench {
    /// Window 2 is a float (class `Flt`, `ex_style`), carried; windows 1 and 3 are plain.
    fn new(config: &str, ex: u32) -> Bench {
        let mut b = Bench { layout: Layout::new(64), ex, said: Vec::new() };
        b.layout.configure(&Config::parse(config), &[]);
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        for i in 1..=3u64 {
            let (ex, class) = if i == 2 { (ex, "Flt") } else { (0, "Plain") };
            b.feed(DomainEvent::WindowObserved { attrs: attrs(i, ex, class), frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: i });
        }
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 100 });
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        b.move_loop();
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.said.extend(out.clone());
        out
    }

    fn press(&mut self, button: MouseButton) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Pointer { input: PointerInput::Button { button, down: true }, at_ms: 2_500 })
    }

    /// The move loop's frame: the float keeps its size, the cursor a quarter across and half way down.
    fn move_loop(&mut self) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: FRAME.x + FRAME.w * 0.25, y: FRAME.y + FRAME.h * 0.5 }, at_ms: 2_001 });
        let ex = self.ex;
        self.feed(DomainEvent::WindowObserved { attrs: attrs(2, ex, "Flt"), frame: FRAME, minimized: false, monitor: MON, at_ms: 2_002 })
    }

    fn drop_at(&mut self) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (800.0, 400.0), at_ms: 3_000 })
    }
}

fn attrs(id: u64, ex_style: u32, class: &str) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX,
        ex_style,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Identity { class: Some(class.to_string()), ..Default::default() },
    }
}

/// The last thumbnail the monitor's list carries in `out`: `Some(None)` when the list has none.
fn thumb(out: &[PlacementIntent]) -> Option<Option<(Rect, f64, f64, (f64, f64), f64, bool, bool)>> {
    out.iter().rev().find_map(|i| match i {
        PlacementIntent::Overlay { hints, .. } => Some(hints.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { from, w, h, grip, opacity, floating, sticky, .. } => Some((*from, *w, *h, *grip, *opacity, *floating, *sticky)),
            _ => None,
        })),
        _ => None,
    })
}

fn level(out: &[PlacementIntent]) -> Option<DragLevel> {
    out.iter().rev().find_map(|i| match i {
        PlacementIntent::DragOpacity { level, .. } => Some(*level),
        _ => None,
    })
}

#[test]
fn a_plain_float_middle_pressed_to_sticky_is_a_sticky_thumbnail_at_its_size_with_its_window_hidden() {
    let mut b = Bench::new(FLOAT, 0);
    let out = b.press(M);
    assert_eq!(level(&out), Some(DragLevel::Hidden));
    assert_eq!(thumb(&out), Some(Some((FRAME, 300.0, 300.0, (0.25, 0.5), 1.0, true, true))));
}

#[test]
fn a_sticky_float_middle_pressed_to_plain_is_a_floating_ring_thumbnail() {
    let mut b = Bench::new(FLOAT, WS_EX_TOPMOST);
    let out = b.press(M);
    assert_eq!(level(&out), Some(DragLevel::Hidden));
    assert_eq!(thumb(&out), Some(Some((FRAME, 300.0, 300.0, (0.25, 0.5), 1.0, true, false))));
}

#[test]
fn pressed_back_to_what_it_is_the_float_is_its_own_real_window_again() {
    let mut b = Bench::new(FLOAT, 0);
    b.press(M);
    let out = b.press(M);
    assert_eq!(level(&out), Some(DragLevel::Normal));
    assert_eq!(thumb(&out), Some(None));
}

#[test]
fn a_drop_while_shown_as_the_thumbnail_lands_where_it_was_then_the_window_is_normal() {
    let mut b = Bench::new(FLOAT, 0);
    b.press(M);
    let out = b.drop_at();
    assert_eq!(level(&out), Some(DragLevel::Normal));
    assert_eq!(thumb(&out), Some(None));
}

#[test]
fn a_rule_sticky_float_shows_no_thumbnail_and_its_opacity_is_never_touched() {
    let mut b = Bench::new(RULE, 0);
    for _ in 0..2 {
        let out = b.press(M);
        assert_eq!(level(&out), None);
        assert_eq!(thumb(&out), None);
    }
    // Aimed at the strip and back at the plain layer by right presses: the stickiness still never changes.
    b.press(R);
    let out = b.press(R);
    assert_eq!(thumb(&out), Some(None), "no cue for a window a rule keeps sticky");
    assert_eq!(level(&out), Some(DragLevel::Normal));
}
