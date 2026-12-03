//! One-scene stage 4, ticket 03: a float pressed in overview lifts as a thumbnail at its own size and is
//! put back by `Esc`, a drop over nowhere or a close. Through `Layout`'s public seam: gestures in, the
//! overlay hint lists, the rows and the intents out, in screen coordinates.

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{DomainEvent, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerPhase};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{chord, VK_ESCAPE};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::Row;

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const RULES: &str = "[[window-rule]]\nfloating = true\nmatch = { class-equals = \"Flt\" }\n\
[[window-rule]]\nfloating = true\nsticky = true\nmatch = { class-equals = \"Stk\" }\n";
const F: Rect = Rect::new(700.0, 300.0, 300.0, 200.0);

fn attrs(id: u64, class: &str) -> WindowAttrs {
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
        identity: Identity { class: Some(class.to_string()), ..Default::default() },
    }
}

struct Bench {
    l: Layout,
    hints: Vec<OverlayHint>,
    out: Vec<PlacementIntent>,
}

impl Bench {
    fn feed(&mut self, e: DomainEvent) {
        self.out = self.l.handle(&e);
        self.note();
    }
    fn note(&mut self) {
        for i in &self.out {
            if let PlacementIntent::Overlay { monitor, hints } = i {
                if *monitor == MON {
                    self.hints = hints.clone();
                }
            }
        }
    }
    fn ptr(&mut self, phase: PointerPhase, at: (f64, f64), at_ms: u64) {
        self.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms });
    }
    fn press(&mut self, button: MouseButton) {
        self.feed(DomainEvent::OverviewPan { button, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_050 });
    }
    fn esc(&mut self) {
        self.feed(DomainEvent::Key { chord: chord(0, VK_ESCAPE), at_ms: 1_200 });
    }
    fn row(&self) -> Row {
        self.l.overview_rows().into_iter().find(|r| r.workspace == 0).expect("row")
    }
    fn float(&self, id: u64) -> Option<Rect> {
        self.row().floats.iter().find(|t| t.id == WindowId(id)).map(|t| t.rect)
    }
    fn thumb(&self) -> Option<(Rect, f64, f64, (f64, f64), f64, bool, bool)> {
        self.hints.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { from, w, h, grip, opacity, floating, sticky, .. } => Some((*from, *w, *h, *grip, *opacity, *floating, *sticky)),
            _ => None,
        })
    }
    fn flight(&self) -> Option<(WindowId, Rect)> {
        self.hints.iter().find_map(|h| match h {
            OverlayHint::DragFlight { id, to } => Some((*id, *to)),
            _ => None,
        })
    }
    /// Press the float's centre; returns the press point and the tile.
    fn down(&mut self, id: u64) -> ((f64, f64), Rect) {
        let t = self.float(id).expect("a float tile");
        let at = (t.x + t.w / 4.0, t.y + t.h / 2.0);
        self.ptr(PointerPhase::Down, at, 1_000);
        (at, t)
    }
    fn lift(&mut self, id: u64) -> ((f64, f64), Rect) {
        let (at, t) = self.down(id);
        self.ptr(PointerPhase::Moved, (at.0 + 17.0, at.1 + 1.0), 1_010);
        (at, t)
    }
}

fn open(extra: &str, floats: &[(u64, &str)]) -> Bench {
    open_at(extra, &floats.iter().map(|(id, class)| (*id, *class, F)).collect::<Vec<_>>())
}

fn open_at(extra: &str, floats: &[(u64, &str, Rect)]) -> Bench {
    let mut l = Layout::new(64);
    l.configure(&Config::parse(&format!("[bar]\nenabled = false\n[layout]\ngap = 0\nmargin = 0\n{extra}{RULES}")), &[]);
    let m = MonitorDesc { id: MON, bounds: WORK, work_area: WORK, scale: 1.0, primary: true, key: None };
    l.handle(&DomainEvent::Topology { monitors: vec![m], desktop: WORK, at_ms: 0 });
    l.handle(&DomainEvent::WindowObserved { attrs: attrs(1, "Plain"), frame: Rect::new(0.0, 0.0, 600.0, 900.0), minimized: false, monitor: MON, at_ms: 1 });
    for (i, (id, class, frame)) in floats.iter().enumerate() {
        l.handle(&DomainEvent::WindowObserved { attrs: attrs(*id, class), frame: *frame, minimized: false, monitor: MON, at_ms: 2 + i as u64 });
    }
    l.toggle_overview(1_000);
    Bench { l, hints: Vec::new(), out: Vec::new() }
}

fn same(a: Rect, b: Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(p, q)| (p - q).abs() < 1.5)
}

#[test]
fn a_float_lifts_only_past_sixteen_pixels_and_leaves_its_row() {
    let mut b = open("", &[(2, "Flt")]);
    let (at, tile) = b.down(2);
    b.ptr(PointerPhase::Moved, (at.0 + 10.0, at.1), 1_005);
    assert!(b.thumb().is_none() && b.float(2).is_some(), "under 16 px it is still a click");
    b.ptr(PointerPhase::Moved, (at.0 + 17.0, at.1), 1_010);
    let (from, _, _, grip, _, _, _) = b.thumb().expect("lifted");
    assert!(same(from, tile), "the shrink starts from its tile");
    assert!((grip.0 - 0.25).abs() < 0.01 && (grip.1 - 0.5).abs() < 0.01, "held by the press point: {grip:?}");
    assert!(b.float(2).is_none(), "its tile left the picture");
}

#[test]
fn the_thumbnail_is_the_floats_own_size_times_the_zoom_opaque_and_framed_by_kind() {
    for zoom in [50.0, 40.0] {
        for (class, sticky) in [("Flt", false), ("Stk", true)] {
            let mut b = open(&format!("overview-zoom = {zoom}\n"), &[(2, class)]);
            b.lift(2);
            let (_, w, h, _, opacity, floating, s) = b.thumb().expect("thumbnail");
            let z = zoom / 100.0;
            assert!((w - F.w * z).abs() < 1.0 && (h - F.h * z).abs() < 1.0, "{w}x{h} at {z}");
            assert!(floating && (opacity - 1.0).abs() < 0.01 && s == sticky, "{class}");
            assert!(b.hints.iter().all(|h| matches!(h, OverlayHint::DragThumbnail { .. })), "no insert hint: {:?}", b.hints);
        }
    }
}

#[test]
fn presses_before_the_lift_set_the_starting_aim() {
    let mut b = open("", &[(2, "Flt")]);
    b.down(2);
    b.press(MouseButton::Middle);
    b.ptr(PointerPhase::Moved, (700.0 + 300.0 / 4.0 + 17.0, 400.0), 1_010);
    assert!(b.thumb().is_some_and(|t| t.6), "a middle press made before the lift pins");
    let mut b = open("", &[(2, "Flt")]);
    b.down(2);
    b.press(MouseButton::Right);
    let t = b.float(2).unwrap();
    b.ptr(PointerPhase::Moved, (t.x + 100.0, t.y + 100.0), 1_010);
    assert!(b.thumb().is_some_and(|t| !t.5), "a right press made before the lift aims at the strip");
}

#[test]
fn esc_and_a_drop_over_nowhere_fly_it_back_to_its_rectangle_and_pin_nothing() {
    for esc in [true, false] {
        let mut b = open("overview-zoom = 50\n", &[(2, "Flt")]);
        let before = b.float(2).unwrap();
        b.lift(2);
        b.press(MouseButton::Middle);
        if esc {
            b.esc();
        } else {
            b.ptr(PointerPhase::Moved, (5000.0, 5000.0), 1_050);
            b.ptr(PointerPhase::Up, (5000.0, 5000.0), 1_100);
        }
        let (id, to) = b.flight().unwrap_or_else(|| panic!("a put-back flies (esc {esc}): {:?} {:?}", b.hints, b.out));
        assert_eq!(id, WindowId(2));
        assert!(same(to, before), "to its tile: {to:?} vs {before:?}");
        assert!(b.float(2).is_none(), "the tile waits for the flight");
        b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 1_500 });
        assert!(same(b.float(2).unwrap(), before));
        let out = b.l.toggle_overview(2_000);
        assert!(!out.iter().any(|i| matches!(i, PlacementIntent::PinWindow { .. })), "{out:?}");
    }
}

#[test]
fn closing_with_a_float_in_hand_puts_it_back_and_pins_nothing() {
    let mut b = open("", &[(2, "Flt")]);
    b.lift(2);
    b.press(MouseButton::Middle);
    let out = b.l.toggle_overview(2_000);
    assert!(!out.iter().any(|i| matches!(i, PlacementIntent::PinWindow { .. })), "{out:?}");
    assert!(!b.l.overview_carrying());
    b.l.toggle_overview(3_000);
    assert!(same(b.float(2).expect("back in its layer"), b.row().floats[0].rect));
    let r = b.row();
    let z = r.view.h / WORK.h;
    assert!(same(b.float(2).unwrap(), Rect::new(r.view.x + F.x * z, r.view.y + F.y * z, F.w * z, F.h * z)), "at its origin rectangle");
}

#[test]
fn a_float_that_dies_in_hand_leaves_nothing_behind() {
    let mut b = open("", &[(2, "Flt")]);
    b.lift(2);
    b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 1_100 });
    assert!(b.thumb().is_none() && b.flight().is_none());
    assert!(!b.l.overview_carrying());
    assert!(b.float(2).is_none());
}

#[test]
fn a_float_in_hand_at_the_edge_pans_the_canvas() {
    let mut b = open("overview-zoom = 50\n", &[(2, "Flt")]);
    b.lift(2);
    let before = b.row().view;
    b.ptr(PointerPhase::Moved, (600.0, 899.0), 1_020);
    for i in 0..60 {
        b.feed(DomainEvent::PanTick { at_ms: 1_030 + i * 50 });
    }
    assert!(b.row().view != before, "the camera moved with a float in hand");
}

// ---- ticket 04: the drop onto the layer ----

fn drop_at(b: &mut Bench, at: (f64, f64)) {
    b.ptr(PointerPhase::Moved, at, 1_050);
    b.ptr(PointerPhase::Up, at, 1_100);
}

fn placed(out: &[PlacementIntent], id: u64) -> Option<Target> {
    out.iter().find_map(|i| match i {
        PlacementIntent::Batch(b) => b.entries().iter().find(|e| e.id == WindowId(id)).map(|e| e.target),
        _ => None,
    })
}

#[test]
fn a_float_dropped_on_its_own_row_lands_under_the_hand_at_its_own_size() {
    for zoom in [50.0, 40.0] {
        // a configured floating size that differs from the float's own must not matter
        let mut b = open(&format!("overview-zoom = {zoom}\nfloating-width = 500\nfloating-height = 500\n"), &[(2, "Flt")]);
        let (_, tile) = b.lift(2);
        let r = b.row();
        let z = r.view.h / WORK.h;
        let drop = (r.view.x + 200.0 * z, r.view.y + 100.0 * z);
        drop_at(&mut b, drop);
        assert!(b.thumb().is_none() && b.flight().is_none(), "no thumbnail, no flight: {:?}", b.hints);
        let got = b.float(2).expect("the float tile at its new place at once");
        let want = Rect::new(drop.0 - 0.25 * tile.w, drop.1 - 0.5 * tile.h, tile.w, tile.h);
        assert!(same(got, want), "zoom {zoom}: {got:?} vs {want:?}");
    }
}

#[test]
fn a_float_dropped_past_the_monitors_edge_is_clamped_inside_it() {
    let mut b = open("overview-zoom = 50\n", &[(2, "Flt")]);
    b.lift(2);
    let r = b.row();
    drop_at(&mut b, (r.rect.right() - 1.0, r.rect.bottom() - 1.0));
    let got = b.float(2).expect("tile");
    assert!(got.right() <= r.view.right() + 1.5 && got.bottom() <= r.view.bottom() + 1.5, "{got:?} in {:?}", r.view);
}

#[test]
fn a_float_dropped_on_another_monitors_row_moves_to_that_monitor_inside_it() {
    let mut l = Layout::new(64);
    l.configure(&Config::parse(&format!("[bar]\nenabled = false\n[layout]\ngap = 0\nmargin = 0\noverview-zoom = 50\n{RULES}")), &[]);
    let right = Rect::new(1200.0, 0.0, 1200.0, 900.0);
    let ms = vec![
        MonitorDesc { id: MON, bounds: WORK, work_area: WORK, scale: 1.0, primary: true, key: None },
        MonitorDesc { id: MonitorId(2), bounds: right, work_area: right, scale: 1.0, primary: false, key: None },
    ];
    l.handle(&DomainEvent::Topology { monitors: ms, desktop: Rect::new(0.0, 0.0, 2400.0, 900.0), at_ms: 0 });
    l.handle(&DomainEvent::WindowObserved { attrs: attrs(2, "Flt"), frame: F, minimized: false, monitor: MON, at_ms: 1 });
    l.toggle_overview(1_000);
    let mut b = Bench { l, hints: Vec::new(), out: Vec::new() };
    b.lift(2);
    let there = b.l.overview_rows().into_iter().find(|r| r.monitor == MonitorId(2) && r.workspace == 0).expect("row on monitor 2");
    drop_at(&mut b, (there.view.right() - 1.0, there.view.bottom() - 1.0));
    let there = b.l.overview_rows().into_iter().find(|r| r.monitor == MonitorId(2) && r.workspace == 0).unwrap();
    let t = there.floats.iter().find(|t| t.id == WindowId(2)).expect("on the other monitor's row");
    assert!(t.rect.right() <= there.view.right() + 1.5 && t.rect.bottom() <= there.view.bottom() + 1.5, "inside it");
    let out = b.l.toggle_overview(2_000);
    match placed(&out, 2) {
        Some(Target::MoveAndSize(r)) => assert!(r.x >= 1200.0, "on monitor 2: {r:?}"),
        o => panic!("placed on the new monitor: {o:?} {out:?}"),
    }
}

#[test]
fn a_float_dropped_on_another_workspaces_row_moves_there_and_close_places_it() {
    let mut b = open("overview-zoom = 30\n", &[(2, "Flt")]);
    b.lift(2);
    let other = b.l.overview_rows().into_iter().find(|r| r.workspace != 0).expect("a second row");
    drop_at(&mut b, (other.view.x + other.view.w / 2.0, other.view.y + other.view.h / 2.0));
    assert!(b.float(2).is_none(), "not in its old row");
    let moved = b.l.overview_rows().into_iter().find(|r| r.workspace == other.workspace).unwrap();
    assert!(moved.floats.iter().any(|t| t.id == WindowId(2)), "in the dropped-on row {:?}: {:?}", other.view, b.l.overview_rows().iter().map(|r| (r.workspace, r.view, r.floats.len())).collect::<Vec<_>>());
    let out = b.l.toggle_overview(2_000);
    assert!(matches!(placed(&out, 2), Some(Target::MoveOnly { .. })), "parked at close: {out:?}");
}

#[test]
fn a_float_of_a_parked_workspace_dropped_on_the_shown_row_is_placed_at_its_drop_rectangle() {
    let mut b = open("overview-zoom = 30
", &[(2, "Flt")]);
    b.l.toggle_overview(1_100);
    b.l.switch_workspace(MON, true, 1_200);
    b.l.toggle_overview(1_300);
    let rows = b.l.overview_rows();
    let t = rows.iter().find(|r| r.workspace == 0).and_then(|r| r.floats.first().copied()).expect("its tile on its own, parked, row").rect;
    let at = (t.x + t.w / 2.0, t.y + t.h / 2.0);
    b.ptr(PointerPhase::Down, at, 1_600);
    b.ptr(PointerPhase::Moved, (at.0 + 17.0, at.1), 1_610);
    let shown = rows.iter().find(|r| r.workspace == 1).expect("the shown row");
    let z = shown.view.h / WORK.h;
    let drop = (shown.view.x + 200.0 * z, shown.view.y + 300.0 * z);
    drop_at(&mut b, drop);
    let out = b.l.toggle_overview(2_000);
    match placed(&out, 2) {
        Some(Target::MoveAndSize(r)) => assert!(same(r, Rect::new(200.0 - F.w / 2.0, 300.0 - F.h / 2.0, F.w, F.h)), "at its drop rectangle: {r:?}"),
        o => panic!("placed at the drop: {o:?} {out:?}"),
    }
}

#[test]
fn a_clipped_float_is_held_by_the_point_of_the_window_that_was_pressed() {
    let hang = Rect::new(1100.0, 300.0, 300.0, 200.0);
    let mut b = open_at("overview-zoom = 50
", &[(2, "Flt", hang)]);
    let z = b.row().view.h / WORK.h;
    let (at, _) = b.lift(2);
    let tile_x = b.row().view.x + hang.x * z;
    let (from, w, _, grip, ..) = b.thumb().expect("lifted");
    assert!(same(from, Rect::new(tile_x, from.y, hang.w * z, hang.h * z)), "from the whole window: {from:?}");
    assert!((w - hang.w * z).abs() < 1.0, "its own size: {w}");
    assert!((grip.0 * hang.w * z + tile_x - at.0).abs() < 1.0 && (grip.1 - 0.5).abs() < 0.01, "grip {grip:?} for a press at {at:?}");
}

#[test]
fn a_float_hanging_off_the_edge_publishes_what_part_of_it_shows() {
    let hang = Rect::new(1100.0, 300.0, 300.0, 200.0);
    let b = open_at("", &[(2, "Flt", hang)]);
    let t = b.row().floats[0];
    assert!((t.full.w - hang.w * b.row().view.h / WORK.h).abs() < 0.01 && t.full.x <= t.rect.x && t.full.right() > t.rect.right(), "{t:?}");
    let s = t.shown();
    assert!((s.x, s.y, s.h) == (0.0, 0.0, 1.0) && (s.w - 1.0 / 3.0).abs() < 0.01, "a third, from the left: {s:?}");
}

#[test]
fn shift_wheel_over_a_float_steps_from_the_column_under_it() {
    use niriwin::model::events::PointerInput;
    let mut b = open("overview-shift-wheel = \"focus\"
", &[(3, "Plain"), (4, "Plain"), (2, "Flt")]);
    let float = b.float(2).expect("a float tile");
    let col = b.row().columns[1].tiles[0];
    assert_eq!(col.id, WindowId(3));
    let at = (col.rect.right() - 5.0, float.y + float.h / 2.0);
    assert!(col.rect.holds(at) && float.holds(at), "the float stands over column 2: {at:?} {float:?} {:?}", col.rect);
    b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: at.0, y: at.1 }, at_ms: 1_050 });
    b.feed(DomainEvent::Pointer { input: PointerInput::Wheel { horizontal: false, delta: 120, shift: true }, at_ms: 1_100 });
    let out = b.l.toggle_overview(2_000);
    let focus = out.iter().find_map(|i| if let PlacementIntent::Focus { id } = i { Some(id.0) } else { None });
    assert_eq!(focus, Some(1), "{out:?}");
}

// ---- ticket 05: the three targets for a float ----

fn pins(out: &[PlacementIntent]) -> Vec<(u64, bool)> {
    out.iter().filter_map(|i| if let PlacementIntent::PinWindow { id, pinned } = i { Some((id.0, *pinned)) } else { None }).collect()
}

/// Window 2 observed again as topmost: a pin the model sees.
fn pinned(b: &mut Bench) {
    let mut a = attrs(2, "Flt");
    a.ex_style |= niriwin::model::attrs::WS_EX_TOPMOST;
    b.feed(DomainEvent::WindowObserved { attrs: a, frame: F, minimized: false, monitor: MON, at_ms: 1_001 });
}

fn aimed_at_strip(b: &Bench, tile: Rect) {
    let (_, w, h, _, opacity, floating, sticky) = b.thumb().expect("thumbnail");
    let want = (tile.w * 0.5).max(320.0).min(tile.w);
    assert!((w - want).abs() < 1.0 && (h - want * tile.h / tile.w).abs() < 1.0, "strip size {w}x{h} vs {want}");
    assert!(!floating && !sticky && (opacity - 0.9).abs() < 0.01, "strip frame: {:?}", b.thumb());
    assert!(b.hints.iter().any(|h| matches!(h, OverlayHint::InsertionSeam { .. } | OverlayHint::JoinBar { .. })), "insert hint: {:?}", b.hints);
}

#[test]
fn a_right_press_aims_a_float_at_the_strip_and_a_second_aims_it_back() {
    let mut b = open("overview-zoom = 50\n", &[(2, "Flt")]);
    let (_, tile) = b.lift(2);
    b.press(MouseButton::Right);
    // over the strip's window, so a hint stands
    let col = b.row().columns[0].tiles[0].rect;
    b.ptr(PointerPhase::Moved, (col.x + col.w / 2.0, col.y + col.h / 2.0), 1_020);
    aimed_at_strip(&b, tile);
    b.press(MouseButton::Right);
    let (_, w, h, _, opacity, floating, sticky) = b.thumb().expect("thumbnail");
    let z = b.row().view.h / WORK.h;
    assert!((w - F.w * z).abs() < 1.0 && (h - F.h * z).abs() < 1.0 && floating && !sticky && (opacity - 1.0).abs() < 0.01, "{:?}", b.thumb());
    assert!(b.hints.iter().all(|h| matches!(h, OverlayHint::DragThumbnail { .. })), "no hint: {:?}", b.hints);
}

#[test]
fn a_float_dropped_aimed_at_the_strip_lands_as_a_column_or_joins_and_is_tiled() {
    for join in [false, true] {
        let mut b = open("overview-zoom = 50\n", &[(2, "Flt")]);
        b.lift(2);
        b.press(MouseButton::Right);
        let r = b.row();
        let col = r.columns[0].tiles[0].rect;
        let at = if join { (col.x + col.w / 2.0, col.y + col.h / 2.0) } else { (col.right() + 20.0, col.y + col.h / 2.0) };
        drop_at(&mut b, at);
        assert!(b.float(2).is_none(), "gone from the layer");
        assert!(b.flight().is_some(), "flies into its slot: {:?}", b.hints);
        b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 1_500 });
        let r = b.row();
        let (cols, in_col) = (r.columns.len(), r.columns.iter().any(|c| c.tiles.len() == 2));
        assert!(if join { cols == 1 && in_col } else { cols == 2 }, "join {join}: {cols} columns");
        let out = b.l.toggle_overview(2_000);
        assert!(placed(&out, 2).is_some(), "placed at close");
        assert!(pins(&out).is_empty(), "{out:?}");
    }
}

#[test]
fn a_middle_press_walks_plain_sticky_plain_and_a_sticky_float_lands_plain() {
    let mut b = open("", &[(2, "Flt")]);
    b.lift(2);
    b.press(MouseButton::Middle);
    assert!(b.thumb().is_some_and(|t| t.5 && t.6), "sticky frame");
    b.press(MouseButton::Middle);
    assert!(b.thumb().is_some_and(|t| t.5 && !t.6), "plain frame");
    let mut b = open("", &[(2, "Flt")]);
    pinned(&mut b);
    b.lift(2);
    assert!(b.thumb().is_some_and(|t| t.6), "a pinned float starts sticky");
    b.press(MouseButton::Middle);
    assert!(b.thumb().is_some_and(|t| !t.6), "plain");
}

#[test]
fn a_float_aimed_at_sticky_then_right_pressed_goes_to_the_strip_with_the_pin_off() {
    let mut b = open("", &[(2, "Flt")]);
    pinned(&mut b);
    b.lift(2);
    b.press(MouseButton::Right);
    let col = b.row().columns[0].tiles[0].rect;
    drop_at(&mut b, (col.right() + 20.0, col.y + col.h / 2.0));
    b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 1_500 });
    assert_eq!(b.row().columns.len(), 2);
    assert_eq!(pins(&b.l.toggle_overview(2_000)), [(2, false)]);
}

#[test]
fn sticky_dropped_on_a_parked_row_lands_on_the_shown_workspace_at_the_drop_point() {
    let mut b = open("overview-zoom = 30\n", &[(2, "Flt")]);
    b.lift(2);
    b.press(MouseButton::Middle);
    let other = b.l.overview_rows().into_iter().find(|r| r.workspace != 0).expect("a second row");
    drop_at(&mut b, (other.view.x + other.view.w / 2.0, other.view.y + other.view.h / 2.0));
    let out = b.l.toggle_overview(2_000);
    assert_eq!(pins(&out), [(2, true)]);
    match placed(&out, 2) {
        Some(Target::MoveAndSize(r)) => assert!(r.x > 0.0 && r.w == F.w, "{r:?}"),
        o => panic!("placed: {o:?}"),
    }
}

#[test]
fn a_pin_is_asked_only_where_it_differs_and_never_for_a_rule_sticky_window() {
    let at = |b: &Bench| (b.row().view.x + 300.0, b.row().view.y + 200.0);
    // plain float dropped sticky: pinned once
    let mut b = open("", &[(2, "Flt")]);
    b.lift(2);
    b.press(MouseButton::Middle);
    let p = at(&b);
    drop_at(&mut b, p);
    assert!(pins(&b.out).is_empty(), "nothing while overview is up");
    assert_eq!(pins(&b.l.toggle_overview(2_000)), [(2, true)]);
    // plain float dropped plain: none
    let mut b = open("", &[(2, "Flt")]);
    b.lift(2);
    let p = at(&b);
    drop_at(&mut b, p);
    assert!(pins(&b.l.toggle_overview(2_000)).is_empty());
    // pinned float dropped plain: unpinned, manual floating (stays a float after close)
    let mut b = open("", &[(2, "Flt")]);
    pinned(&mut b);
    b.lift(2);
    b.press(MouseButton::Middle);
    let p = at(&b);
    drop_at(&mut b, p);
    let out = b.l.toggle_overview(2_000);
    assert_eq!(pins(&out), [(2, false)]);
    assert!(matches!(placed(&out, 2), Some(Target::MoveAndSize(_))), "still a float: {out:?}");
    // pinned float dropped sticky again: none
    let mut b = open("", &[(2, "Flt")]);
    pinned(&mut b);
    b.lift(2);
    let p = at(&b);
    drop_at(&mut b, p);
    assert!(pins(&b.l.toggle_overview(2_000)).is_empty());
    // a rule-sticky window stays sticky whatever the middle press does
    let mut b = open("", &[(2, "Stk")]);
    b.lift(2);
    b.press(MouseButton::Middle);
    assert!(b.thumb().is_some_and(|t| t.6), "still sticky");
    let p = at(&b);
    drop_at(&mut b, p);
    assert!(pins(&b.l.toggle_overview(2_000)).is_empty());
}
