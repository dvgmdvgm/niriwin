//! Characterisation (one-scene, stage 1): a carry in the strip, overview closed. The hint the
//! carry publishes and where the drop lands, through the layout seam, in screen coordinates.
//! Pins today's behaviour; stage 2 edits these deliberately.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, DragEndCause, MonitorDesc, MouseButton, PointerInput};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::input::{WIN, VK_OEM_COMMA, VK_RIGHT};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const THIRD: f64 = 400.0;

fn attrs(id: u64) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZEBOX,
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
}

impl Bench {
    /// `n` windows, one column each, left to right; the carried window is `n`.
    fn with(n: u64) -> Bench {
        let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new() };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        for i in 1..=n {
            b.feed(DomainEvent::WindowObserved {
                attrs: attrs(i),
                frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0),
                minimized: false,
                monitor: MON,
                at_ms: i,
            });
        }
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 100 });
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

    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    /// Window `id` taken off its column by the move loop and aimed at `(x, y)`: the hints published.
    fn carry(&mut self, id: u64, x: f64, y: f64) -> Vec<OverlayHint> {
        self.feed(DomainEvent::DragStarted { id: WindowId(id), at_ms: 2_000 });
        self.point(id, x, y).unwrap_or_default()
    }

    /// The pointer moves to `(x, y)` and the move loop reports its frame; `None` when no new hint is said.
    fn point(&mut self, id: u64, x: f64, y: f64) -> Option<Vec<OverlayHint>> {
        self.feed(DomainEvent::Pointer { input: PointerInput::Moved { x, y }, at_ms: 2_001 });
        let out = self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(60.0, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON,
            at_ms: 2_002,
        });
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.clone()),
            _ => None,
        })
    }

    fn drop_at(&mut self, id: u64, x: f64, y: f64) {
        self.feed(DomainEvent::DragEnded { id: WindowId(id), cause: DragEndCause::ButtonUp, drop_point: (x, y), at_ms: 3_000 });
    }

    /// The window ids on the strip in reading order: left to right, then top to bottom.
    fn order(&self) -> Vec<u64> {
        let mut v: Vec<(u64, Rect)> = self
            .placed
            .iter()
            .filter_map(|(id, t)| match t {
                Target::MoveAndSize(r) if r.x < 1200.0 => Some((id.0, *r)),
                _ => None,
            })
            .collect();
        v.sort_by(|a, c| a.1.x.total_cmp(&c.1.x).then(a.1.y.total_cmp(&c.1.y)));
        v.into_iter().map(|(id, _)| id).collect()
    }
}

fn seam(h: &[OverlayHint]) -> Option<Rect> {
    h.iter().find_map(|h| if let OverlayHint::InsertionSeam { rect } = h { Some(*rect) } else { None })
}

fn bar(h: &[OverlayHint]) -> Option<Rect> {
    h.iter().find_map(|h| if let OverlayHint::JoinBar { rect } = h { Some(*rect) } else { None })
}

/// Windows 1-3 are one column (consumed), window 4 carried off; the column stands at 0..400.
fn column_and_a_carry() -> Bench {
    let mut b = Bench::with(4);
    // Each next window steps right and is sent into the column on its left (`Win+,`).
    let step = Chord { vk: VK_RIGHT, modifiers: WIN };
    let send = Chord { vk: VK_OEM_COMMA, modifiers: WIN };
    for at_ms in [1_001, 1_002] {
        b.feed(DomainEvent::Key { chord: step, at_ms });
        b.feed(DomainEvent::Key { chord: send, at_ms });
    }
    b
}

const COL: Rect = Rect::new(0.0, 0.0, 400.0, 900.0);
const SEAM_BEFORE: Rect = Rect::new(0.0, 0.0, 400.0, 900.0);
const SEAM_AFTER: Rect = Rect::new(400.0, 0.0, 400.0, 900.0);
/// The hints for those seams: an 8 px bar inside the column's left / right edge, never the column itself.
const BAR_BEFORE: Rect = Rect::new(0.0, 0.0, 8.0, 900.0);
const BAR_AFTER: Rect = Rect::new(392.0, 0.0, 8.0, 900.0);
/// Between two columns (no gap): the bar is centred on the line they share.
const BAR_BETWEEN: Rect = Rect::new(396.0, 0.0, 8.0, 900.0);

#[test]
fn over_the_left_third_of_a_column_the_hint_is_the_seam_before_it_and_the_drop_opens_a_column_there() {
    let mut b = column_and_a_carry();
    let h = b.carry(4, 10.0, 450.0);
    assert_eq!((seam(&h), bar(&h)), (Some(BAR_BEFORE), None), "{h:?}");
    b.drop_at(4, 10.0, 450.0);
    assert_eq!((b.order(), b.rect(4), b.rect(1).map(|r| r.x)), (vec![4, 1, 2, 3], Some(SEAM_BEFORE), Some(THIRD)));
}

#[test]
fn over_the_right_third_of_a_column_the_hint_is_the_seam_after_it_and_the_drop_opens_a_column_there() {
    let mut b = column_and_a_carry();
    let h = b.carry(4, 390.0, 450.0);
    assert_eq!((seam(&h), bar(&h)), (Some(BAR_AFTER), None), "{h:?}");
    b.drop_at(4, 390.0, 450.0);
    assert_eq!((b.order(), b.rect(4), b.rect(1).map(|r| r.x)), (vec![1, 2, 3, 4], Some(SEAM_AFTER), Some(0.0)));
}

#[test]
fn over_the_middle_third_the_hint_is_the_join_bar_of_the_slot_and_the_drop_joins_it() {
    let mut b = column_and_a_carry();
    let h = b.carry(4, 200.0, 450.0);
    let bar_rect = Rect::new(0.0, 450.0, 400.0, 225.0);
    assert_eq!((seam(&h), bar(&h)), (None, Some(bar_rect)), "{h:?}");
    b.drop_at(4, 200.0, 450.0);
    assert_eq!((b.order(), b.rect(4), b.rect(1)), (vec![1, 2, 4, 3], Some(bar_rect), Some(Rect::new(0.0, 0.0, 400.0, 225.0))));
}

#[test]
fn the_thirds_of_a_column_are_cut_at_a_third_and_two_thirds_of_its_width() {
    // 133 is inside the left third, 134 inside the middle; 266 inside the middle, 267 inside the right.
    for (x, join) in [(133.0, false), (134.0, true), (266.0, true), (267.0, false)] {
        let h = column_and_a_carry().carry(4, x, 450.0);
        assert_eq!(bar(&h).is_some(), join, "x={x}: {h:?}");
    }
}

#[test]
fn at_the_midpoint_between_two_columns_the_seam_is_the_one_between_them_from_either_side() {
    for x in [369.0, 399.0, 400.0, 401.0, 431.0] {
        let mut b = Bench::with(3);
        let h = b.carry(3, x, 450.0);
        assert_eq!((seam(&h), bar(&h)), (Some(BAR_BETWEEN), None), "x={x}: {h:?}");
        b.drop_at(3, x, 450.0);
        assert_eq!((b.order(), b.rect(3), b.rect(2).map(|r| r.x)), (vec![1, 3, 2], Some(SEAM_AFTER), Some(800.0)), "x={x}");
    }
}

#[test]
fn a_seam_next_to_a_column_is_a_narrow_bar_at_its_edge_not_the_neighbour_filled() {
    // Left third of the lone column: a bar inside its left edge; right third: inside its right edge.
    let mut b = column_and_a_carry();
    assert_eq!(seam(&b.carry(4, 10.0, 450.0)), Some(BAR_BEFORE));
    let mut b = column_and_a_carry();
    assert_eq!(seam(&b.carry(4, 390.0, 450.0)), Some(BAR_AFTER));
    let mut b = Bench::with(3);
    assert_eq!(seam(&b.carry(3, 401.0, 450.0)), Some(BAR_BETWEEN));
}

/// Whether the hint after the pointer moves on is a join bar; `before` when no new hint is said.
fn joins_after(b: &mut Bench, x: f64, before: bool) -> bool {
    b.point(4, x, 450.0).map_or(before, |h| bar(&h).is_some())
}

#[test]
fn a_held_join_is_kept_within_the_20_px_hold_and_given_up_past_it() {
    let (left, right) = (COL.w / 3.0, COL.w * 2.0 / 3.0);
    for (inside, edge, sign) in [(left + 10.0, left, -1.0), (right - 10.0, right, 1.0)] {
        let mut b = column_and_a_carry();
        assert!(bar(&b.carry(4, inside, 450.0)).is_some(), "joined at {inside}");
        assert!(joins_after(&mut b, edge + sign * 15.0, true), "held 15 px past {edge}");
        assert!(!joins_after(&mut b, edge + sign * 25.0, true), "given up 25 px past {edge}");
    }
}

#[test]
fn a_held_seam_is_kept_within_the_20_px_hold_and_given_up_past_it() {
    let (left, right) = (COL.w / 3.0, COL.w * 2.0 / 3.0);
    for (outside, edge, sign) in [(left - 10.0, left, 1.0), (right + 10.0, right, -1.0)] {
        let mut b = column_and_a_carry();
        assert!(bar(&b.carry(4, outside, 450.0)).is_none(), "seam at {outside}");
        assert!(!joins_after(&mut b, edge + sign * 15.0, false), "held 15 px past {edge}");
        assert!(joins_after(&mut b, edge + sign * 25.0, false), "given up 25 px past {edge}");
    }
}

#[test]
fn a_drop_inside_the_hold_lands_on_the_held_place_not_the_one_under_the_pointer() {
    let mut b = column_and_a_carry();
    let left = COL.w / 3.0;
    let held = bar(&b.carry(4, left + 10.0, 450.0)).expect("a join bar");
    assert!(b.point(4, left - 10.0, 450.0).is_none(), "held: nothing new is said");
    b.drop_at(4, left - 10.0, 450.0);
    assert_eq!(b.rect(4), Some(held), "the pointer is over a seam zone, the drop joins");
}

#[test]
fn the_tile_slot_follows_the_pointer_down_the_column_and_the_drop_takes_it() {
    for (y, want) in [(10.0, [4, 1, 2, 3]), (310.0, [1, 4, 2, 3]), (590.0, [1, 2, 4, 3]), (890.0, [1, 2, 3, 4])] {
        let mut b = column_and_a_carry();
        let h = b.carry(4, 200.0, y);
        let hint = bar(&h).unwrap_or_else(|| panic!("y={y}: {h:?}"));
        b.drop_at(4, 200.0, y);
        assert_eq!((b.order(), b.rect(4)), (want.to_vec(), Some(hint)), "y={y}");
    }
}

#[test]
fn aimed_at_the_floating_layer_the_drop_floats_by_its_grip_at_the_drop_point() {
    let mut b = Bench::with(3);
    b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
    // The cursor holds the frame a quarter of the way across and half way down.
    let frame = Rect::new(700.0, 150.0, 500.0, 300.0);
    b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: frame.x + frame.w * 0.25, y: frame.y + frame.h * 0.5 }, at_ms: 2_000 });
    b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame, minimized: false, monitor: MON, at_ms: 2_001 });
    b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
    b.drop_at(2, 800.0, 400.0);
    // The remembered floating size, put so the same grip point stands under the drop point.
    assert_eq!(b.rect(2), Some(Rect::new(800.0 - 960.0 * 0.25, 400.0 - 600.0 * 0.5, 960.0, 600.0)));
    assert_eq!((b.rect(1), b.rect(3)), (Some(Rect::new(0.0, 0.0, 400.0, 900.0)), Some(Rect::new(400.0, 0.0, 400.0, 900.0))), "the strip closed over it");
}

/// Audit 2026-11 (F-LAY-2): the column a strip drop opens is born at `[window] default-width`
/// like every other new column - not at a fixed third. The hint next to a column is a bar, not that width.
#[test]
fn the_column_a_drop_opens_is_born_at_the_configured_default_width() {
    use niriwin::model::config::Config;
    let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new() };
    b.layout.configure(&Config::parse("[layout]\ngap = 0\nmargin = 0\n[window]\ndefault-width = \"1/2\"\n"), &[]);
    b.feed(DomainEvent::Topology {
        monitors: vec![MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None }],
        desktop: DESKTOP,
        at_ms: 0,
    });
    for i in 1..=2 {
        b.feed(DomainEvent::WindowObserved { attrs: attrs(i), frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: i });
    }
    b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 100 });
    assert_eq!(b.rect(1).map(|r| r.w), Some(600.0), "a born column is half the area");
    let h = b.carry(2, 590.0, 450.0);
    assert_eq!(seam(&h).map(|r| r.w), Some(8.0), "the hint next to a column is the bar: {h:?}");
    b.drop_at(2, 590.0, 450.0);
    assert_eq!(b.rect(2).map(|r| r.w), Some(600.0), "the dropped column is half the area too");
}
