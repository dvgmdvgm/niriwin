//! One-scene stage 4, ticket 01: overview shows each workspace's floats above that row's strip.
//! Through `Layout::overview_rows` and the pure projection; asserted in screen coordinates.

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{DomainEvent, MonitorDesc, OverlayEvent, OverlaySurface, PointerPhase};
use niriwin::model::intents::PlacementIntent;
use niriwin::model::overview::window_at;
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{chord, WIN, SHIFT, VK_F};
use niriwin::model::layout::Layout;
use niriwin::model::overview::{Camera, Row, Standing, Tile};

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const RULES: &str = "[[window-rule]]\nfloating = true\nmatch = { class-equals = \"Flt\" }\n\
[[window-rule]]\nfloating = true\nsticky = true\nmatch = { class-equals = \"Stk\" }\n";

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

/// Windows 1 (plain), then the given `(id, class, frame)` floats; overview open.
fn open(extra: &str, floats: &[(u64, &str, Rect)]) -> Layout {
    let mut l = Layout::new(64);
    l.configure(&Config::parse(&format!("[bar]\nenabled = false\n[layout]\ngap = 0\nmargin = 0\n{extra}{RULES}")), &[]);
    let m = MonitorDesc { id: MON, bounds: WORK, work_area: WORK, scale: 1.0, primary: true, key: None };
    l.handle(&DomainEvent::Topology { monitors: vec![m], desktop: WORK, at_ms: 0 });
    l.handle(&DomainEvent::WindowObserved { attrs: attrs(1, "Plain"), frame: Rect::new(0.0, 0.0, 600.0, 900.0), minimized: false, monitor: MON, at_ms: 1 });
    for (i, (id, class, frame)) in floats.iter().enumerate() {
        l.handle(&DomainEvent::WindowObserved { attrs: attrs(*id, class), frame: *frame, minimized: false, monitor: MON, at_ms: 2 + i as u64 });
    }
    l.toggle_overview(1_000);
    l
}

fn row(l: &Layout, ws: usize) -> Row {
    l.overview_rows().into_iter().find(|r| r.workspace == ws).expect("row")
}

fn ids(r: &Row) -> Vec<u64> {
    r.floats.iter().map(|t| t.id.0).collect()
}

/// Where stored `f` shows on `r`: relative to the work area, times the row's zoom, onto its view.
fn shown(r: &Row, f: Rect) -> Rect {
    let z = r.view.h / WORK.h;
    Rect::new(r.view.x + f.x * z, r.view.y + f.y * z, f.w * z, f.h * z)
}

fn same(a: Rect, b: Rect) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.w, b.w), (a.h, b.h)].iter().all(|(p, q)| (p - q).abs() < 1.0)
}

const F: Rect = Rect::new(700.0, 300.0, 300.0, 200.0);

#[test]
fn a_float_shows_on_the_shown_row_at_its_rectangle_times_the_zoom_at_two_zooms() {
    for cfg in ["", "overview-zoom = 50\n"] {
        let l = open(cfg, &[(2, "Flt", F)]);
        let r = row(&l, 0);
        assert_eq!(ids(&r), vec![2], "{cfg}");
        assert!(same(r.floats[0].rect, shown(&r, F)), "{cfg}: {:?} vs {:?}", r.floats[0].rect, shown(&r, F));
    }
}

#[test]
fn a_sticky_float_shows_on_the_shown_row_only() {
    let l = open("", &[(3, "Stk", F)]);
    assert_eq!(ids(&row(&l, 0)), vec![3]);
    assert!((1..10).all(|ws| row(&l, ws).floats.is_empty()));
}

#[test]
fn the_focused_float_is_last_and_the_rest_in_id_order() {
    let mut l = open("", &[(2, "Flt", F), (4, "Flt", F), (5, "Flt", F)]);
    assert_eq!(ids(&row(&l, 0)), vec![2, 4, 5]);
    l.toggle_overview(1_500);
    l.handle(&DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 1_600 });
    l.toggle_overview(1_700);
    assert_eq!(ids(&row(&l, 0)), vec![4, 5, 2]);
}

#[test]
fn a_float_hanging_off_its_monitor_is_cut_at_its_rows_view() {
    let l = open("", &[(2, "Flt", Rect::new(1100.0, 300.0, 300.0, 200.0))]);
    let r = row(&l, 0);
    let t = r.floats[0].rect;
    assert!(t.right() <= r.view.right() + 0.01 && t.x >= r.view.x, "{t:?} in {:?}", r.view);
    assert!((t.right() - r.view.right()).abs() < 0.01, "cut at the edge, not shrunk: {t:?}");
}

fn standing(floats: Vec<(WindowId, Rect)>) -> Standing {
    Standing { monitor: MON, work: WORK, spaces: vec![Vec::new()], names: vec![None], floats: vec![floats], hidden: Vec::new() }
}

fn camera(zoom: f64, offset: f64, pan: Option<(usize, f64)>, shift: f64) -> Camera {
    Camera { zoom, shown: 0, shift, offsets: vec![offset], pan, selected: None }
}

#[test]
fn a_float_is_fixed_while_the_strip_scrolls_and_the_row_pans() {
    let s = standing(vec![(WindowId(2), F)]);
    let at = |c: Camera| -> Tile { s.rows(&c).remove(0).floats.remove(0) };
    let rest = at(camera(0.5, 0.0, None, 0.0));
    assert_eq!(rest, at(camera(0.5, 300.0, None, 0.0)), "the strip's scroll");
    assert_eq!(rest, at(camera(0.5, 0.0, Some((0, 120.0)), 0.0)), "the row's pan");
}

#[test]
fn a_float_follows_the_zoom_and_the_canvas_shift_as_the_row_does() {
    let s = standing(vec![(WindowId(2), F)]);
    let rows = |z: f64, shift: f64| s.rows(&camera(z, 0.0, None, shift));
    let (a, b) = (rows(0.5, 0.0).remove(0), rows(0.4, 0.0).remove(0));
    assert!(same(a.floats[0].rect, shown(&a, F)) && same(b.floats[0].rect, shown(&b, F)));
    let shifted = rows(0.5, 0.0);
    assert!((shifted[0].floats[0].rect.y - shifted[0].view.y - 300.0 * 0.5).abs() < 1.0, "placed in its row");
}

#[test]
fn a_float_of_a_sunken_layer_is_still_published() {
    let mut l = open("", &[(2, "Flt", F)]);
    l.toggle_overview(1_100);
    l.handle(&DomainEvent::Key { chord: chord(WIN | SHIFT, VK_F), at_ms: 1_200 });
    l.toggle_overview(1_300);
    assert_eq!(ids(&row(&l, 0)), vec![2]);
}

#[test]
fn a_parked_workspaces_float_shows_at_the_rectangle_it_will_come_back_to() {
    let mut l = open("", &[(6, "Flt", F)]);
    l.toggle_overview(1_100);
    l.switch_workspace(MON, true, 1_200);
    l.toggle_overview(1_300);
    let r = row(&l, 0);
    assert_eq!(ids(&r), vec![6]);
    assert!(same(r.floats[0].rect, shown(&r, F)), "{:?} vs {:?}", r.floats[0].rect, shown(&r, F));
    assert!(row(&l, 1).floats.is_empty());
}

// ---- Ticket 02: a press hits the float on top ----

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn click(l: &mut Layout, at: (f64, f64)) -> Vec<PlacementIntent> {
    let mut out = Vec::new();
    for (phase, ms) in [(PointerPhase::Down, 1_100), (PointerPhase::Up, 1_110)] {
        out = l.handle(&DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms: ms });
    }
    out
}

fn focused_in(out: &[PlacementIntent]) -> Vec<u64> {
    out.iter().filter_map(|i| if let PlacementIntent::Focus { id } = i { Some(id.0) } else { None }).collect()
}

const OVER_COLUMN: Rect = Rect::new(100.0, 300.0, 300.0, 200.0);

#[test]
fn a_press_on_a_float_over_a_column_catches_the_float() {
    let l = open("", &[(2, "Flt", OVER_COLUMN)]);
    let r = row(&l, 0);
    let at = centre(r.floats[0].rect);
    assert!(r.columns[0].tiles[0].rect.holds(at), "the column is under the float");
    assert_eq!(window_at(&l.overview_rows(), at), Some(WindowId(2)));
}

#[test]
fn with_two_overlapping_floats_the_focused_one_is_caught() {
    let mut l = open("", &[(4, "Flt", OVER_COLUMN), (5, "Flt", OVER_COLUMN)]);
    let at = centre(row(&l, 0).floats[0].rect);
    assert_eq!(window_at(&l.overview_rows(), at), Some(WindowId(5)), "the last in id order is on top");
    l.toggle_overview(1_500);
    l.handle(&DomainEvent::FocusObserved { id: WindowId(4), monitor: MON, has_owner: false, at_ms: 1_600 });
    l.toggle_overview(1_700);
    assert_eq!(window_at(&l.overview_rows(), at), Some(WindowId(4)));
}

#[test]
fn the_clipped_away_part_of_a_float_is_not_hit() {
    let l = open("", &[(2, "Flt", Rect::new(1100.0, 300.0, 300.0, 200.0))]);
    let r = row(&l, 0);
    let t = r.floats[0].rect;
    assert_eq!(window_at(&l.overview_rows(), (t.x + 1.0, t.y + t.h / 2.0)), Some(WindowId(2)));
    // Past the view's edge nothing of the float is there, whatever else is.
    assert_ne!(window_at(&l.overview_rows(), (r.view.right() + 1.0, t.y + t.h / 2.0)), Some(WindowId(2)));
}

#[test]
fn a_click_on_a_float_lands_on_it_and_closes_overview() {
    let mut l = open("", &[(2, "Flt", OVER_COLUMN)]);
    let at = centre(row(&l, 0).floats[0].rect);
    let out = click(&mut l, at);
    assert!(!l.overview_open());
    assert_eq!(focused_in(&out), vec![2], "{out:?}");
}

#[test]
fn a_click_on_a_float_of_a_sunken_layer_raises_the_layer() {
    let mut l = open("", &[(2, "Flt", OVER_COLUMN)]);
    l.toggle_overview(1_050);
    l.handle(&DomainEvent::Key { chord: chord(WIN | SHIFT, VK_F), at_ms: 1_060 });
    l.toggle_overview(1_070);
    let at = centre(row(&l, 0).floats[0].rect);
    let out = click(&mut l, at);
    assert_eq!(focused_in(&out), vec![2], "{out:?}");
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::FloatingLayer { sunken: false, .. })), "the layer is raised: {out:?}");
}

#[test]
fn a_float_on_a_parked_row_is_landed_on_like_a_parked_strip_window() {
    let mut l = open("overview-zoom = 50\n", &[(6, "Flt", OVER_COLUMN)]);
    l.toggle_overview(1_100);
    l.switch_workspace(MON, true, 1_200);
    // Focus is what the parked workspace is not showing: the landing must move it to the float.
    l.handle(&DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 1_250 });
    l.toggle_overview(1_300);
    let at = centre(row(&l, 0).floats[0].rect);
    let mut out = click(&mut l, at);
    assert!(!l.overview_open());
    // A parked workspace's landing places in the close's episode, once the camera has arrived.
    out.extend(l.handle(&DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_000 }));
    assert_eq!(focused_in(&out), vec![6], "{out:?}");
}
