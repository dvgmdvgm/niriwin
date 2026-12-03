//! One-scene stage 2, ticket 08: a middle press during a strip carry aims it at sticky, and the
//! pin is requested once, at the landing. Through the layout seam, in screen coordinates.

use std::collections::BTreeMap;

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const PLAIN: &str = "[layout]\ngap = 0\nmargin = 0\n";
const RULE: &str = "[layout]\ngap = 0\nmargin = 0\n[[window-rule]]\nsticky = true\nmatch = { class-equals = \"Pip\" }\n";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Aim {
    Strip,
    Floating,
    Sticky,
}
use Aim::*;
use MouseButton::{Middle as M, Right as R};

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    pins: Vec<(u64, bool)>,
    ex: u32,
    class: &'static str,
}

impl Bench {
    /// Windows 1 and 3 plain; window 2, the one carried, has `ex_style` and `class`.
    fn new(config: &str, ex: u32, class: &'static str) -> Bench {
        let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new(), pins: Vec::new(), ex, class };
        b.layout.configure(&Config::parse(config), &[]);
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        for i in 1..=3u64 {
            let (ex, class) = if i == 2 { (ex, class) } else { (0, "Plain") };
            b.feed(DomainEvent::WindowObserved { attrs: attrs(i, ex, class), frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: i });
        }
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 100 });
        b
    }

    fn plain() -> Bench {
        Bench::new(PLAIN, 0, "Plain")
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::PinWindow { id, pinned } => self.pins.push((id.0, *pinned)),
                _ => {}
            }
        }
        out
    }

    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    fn press(&mut self, button: MouseButton) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Pointer { input: PointerInput::Button { button, down: true }, at_ms: 2_500 })
    }

    /// The drag frame opens on window 2; with `lifted` the move loop's frame then takes it off the strip.
    fn start(&mut self, lifted: bool) {
        self.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        if lifted {
            self.move_loop();
        }
    }

    /// The move loop's frame, 300 x 300 (a float keeps its size), with the cursor a quarter across it and half way down.
    fn move_loop(&mut self) -> Vec<PlacementIntent> {
        let frame = Rect::new(700.0, 150.0, 300.0, 300.0);
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: frame.x + frame.w * 0.25, y: frame.y + frame.h * 0.5 }, at_ms: 2_001 });
        let (ex, class) = (self.ex, self.class);
        self.feed(DomainEvent::WindowObserved { attrs: attrs(2, ex, class), frame, minimized: false, monitor: MON, at_ms: 2_002 })
    }

    fn drop_at(&mut self, cause: DragEndCause) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::DragEnded { id: WindowId(2), cause, drop_point: (800.0, 400.0), at_ms: 3_000 })
    }

    /// Press `buttons` in order, drop, and read where the carry was aimed off what the drop did.
    fn aimed_by(buttons: &[MouseButton], lifted: bool) -> Aim {
        let mut b = Bench::plain();
        b.start(lifted);
        for &button in buttons {
            b.press(button);
        }
        if !lifted {
            b.move_loop();
        }
        b.drop_at(DragEndCause::ButtonUp);
        let floated = b.rect(2).is_some_and(|r| r.w == 960.0);
        match (b.pins.as_slice(), floated) {
            ([(2, true)], true) => Sticky,
            ([], true) => Floating,
            ([], false) => Strip,
            other => panic!("{buttons:?}: {other:?}"),
        }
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

fn sticky_flag(out: &[PlacementIntent]) -> Option<bool> {
    out.iter().rev().find_map(|i| match i {
        PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { sticky, .. } => Some(*sticky),
            _ => None,
        }),
        _ => None,
    })
}

#[test]
fn every_press_transition_between_the_three_targets_before_and_after_the_lift() {
    let table: [(&[MouseButton], Aim); 9] = [
        (&[], Strip),
        (&[M], Sticky),
        (&[M, M], Floating),
        (&[M, R], Strip),
        (&[R], Floating),
        (&[R, M], Sticky),
        (&[R, M, M], Floating),
        (&[R, M, R], Strip),
        (&[M, R, R], Floating),
    ];
    for lifted in [false, true] {
        for (buttons, want) in table {
            assert_eq!(Bench::aimed_by(buttons, lifted), want, "{buttons:?}, lifted {lifted}");
        }
    }
}

#[test]
fn the_thumbnail_wears_the_sticky_flag_only_while_aimed_at_sticky() {
    let mut b = Bench::plain();
    b.start(true);
    assert_eq!(sticky_flag(&b.press(M)), Some(true));
    assert_eq!(sticky_flag(&b.press(M)), Some(false), "aimed at the plain floating layer");
    assert_eq!(sticky_flag(&b.press(M)), Some(true));
    // From sticky a right press aims at the strip: a thumbnail at the strip is not sticky.
    assert_eq!(sticky_flag(&b.press(R)), Some(false));
}

#[test]
fn a_sticky_drop_lands_at_the_drop_point_by_its_grip_at_its_floating_size_with_one_pin() {
    let mut b = Bench::plain();
    b.start(true);
    b.press(M);
    b.drop_at(DragEndCause::ButtonUp);
    assert_eq!(b.rect(2), Some(Rect::new(800.0 - 960.0 * 0.25, 400.0 - 600.0 * 0.5, 960.0, 600.0)));
    b.drop_at(DragEndCause::MoveSizeEnd);
    assert_eq!(b.pins, [(2, true)], "once, at the drop");
}

#[test]
fn a_pin_is_not_requested_before_the_drop() {
    let mut b = Bench::plain();
    b.start(true);
    b.press(M);
    b.press(M);
    b.press(M);
    assert_eq!(b.pins, []);
}

#[test]
fn a_pinned_float_starts_at_sticky_and_is_carried_without_a_pin_request() {
    let mut b = Bench::new(PLAIN, WS_EX_TOPMOST, "Pinned");
    b.start(false);
    b.move_loop();
    b.drop_at(DragEndCause::ButtonUp);
    b.drop_at(DragEndCause::MoveSizeEnd);
    assert_eq!(b.pins, []);
}

#[test]
fn a_pinned_float_middle_pressed_to_the_floating_layer_is_unpinned_at_the_drop() {
    let mut b = Bench::new(PLAIN, WS_EX_TOPMOST, "Pinned");
    b.start(false);
    b.press(M);
    b.move_loop();
    assert_eq!(b.pins, [], "nothing before the drop");
    b.drop_at(DragEndCause::ButtonUp);
    b.drop_at(DragEndCause::MoveSizeEnd);
    assert_eq!(b.pins, [(2, false)]);
}

#[test]
fn a_pinned_float_aimed_at_the_strip_is_unpinned_at_the_drop() {
    let mut b = Bench::new(PLAIN, WS_EX_TOPMOST, "Pinned");
    b.start(false);
    b.press(R);
    b.move_loop();
    b.drop_at(DragEndCause::ButtonUp);
    assert_eq!(b.pins, [(2, false)]);
}

#[test]
fn a_rule_sticky_window_ignores_the_middle_press_and_is_never_unpinned() {
    let mut b = Bench::new(RULE, 0, "Pip");
    b.start(false);
    for _ in 0..2 {
        b.press(M);
    }
    b.move_loop();
    b.drop_at(DragEndCause::ButtonUp);
    b.drop_at(DragEndCause::MoveSizeEnd);
    assert_eq!(b.pins, []);
    // Aimed at the strip by a right press: it lands in the strip and is still never asked to unpin.
    let mut b = Bench::new(RULE, 0, "Pip");
    b.start(false);
    b.press(R);
    b.press(M);
    b.move_loop();
    b.drop_at(DragEndCause::ButtonUp);
    assert_eq!(b.pins, []);
}

#[test]
fn no_pin_after_a_middle_press_followed_by_the_windows_death_or_the_timeout() {
    for cause in [DragEndCause::WindowGone, DragEndCause::Timeout] {
        let mut b = Bench::plain();
        b.start(true);
        b.press(M);
        b.drop_at(cause);
        assert_eq!(b.pins, [], "{cause:?}");
    }
}
