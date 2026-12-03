//! One-scene-3 ticket 04: a window carried in overview is the strip's drag thumbnail, published in the
//! monitor's overlay hint list (map decision 4). Through `Layout`'s public seam only: overlay gestures
//! in, the per-monitor overlay hint lists and the placement intents out, in screen coordinates.

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::events::{DomainEvent, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerInput, PointerPhase};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{chord, VK_ESCAPE};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::Row;

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 2400.0, 1200.0);
const LIFT: f64 = 17.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Thumb {
    from: Rect,
    w: f64,
    h: f64,
    grip: (f64, f64),
    opacity: f64,
    floating: bool,
    sticky: bool,
}

struct Bench {
    layout: Layout,
    /// The last hint list per monitor.
    lists: std::collections::BTreeMap<MonitorId, Vec<OverlayHint>>,
    opacities: usize,
    placed: std::collections::BTreeMap<WindowId, Target>,
}

impl Bench {
    fn seeded(config: &str, two_monitors: bool) -> Bench {
        let mut b = Bench { layout: Layout::new(64), lists: Default::default(), opacities: 0, placed: Default::default() };
        if !config.is_empty() {
            b.layout.configure(&niriwin::model::config::Config::parse(config), &[]);
        }
        let mut monitors = vec![MonitorDesc { id: MON, bounds: WORK, work_area: WORK, scale: 1.0, primary: true, key: None }];
        if two_monitors {
            let r = Rect::new(2400.0, 0.0, 2400.0, 1200.0);
            monitors.push(MonitorDesc { id: MonitorId(2), bounds: r, work_area: r, scale: 1.0, primary: false, key: None });
        }
        let desktop = Rect::new(0.0, 0.0, if two_monitors { 4800.0 } else { 2400.0 }, 1200.0);
        b.feed(DomainEvent::Topology { monitors, desktop, at_ms: 0 });
        for (i, x) in [(1u64, 0.0), (2, 900.0), (3, 1800.0)] {
            b.feed(DomainEvent::WindowObserved { attrs: attrs(i), frame: Rect::new(x, 100.0, 800.0, 600.0), minimized: false, monitor: MON, at_ms: i * 10 });
        }
        for i in 1..=3u64 {
            let frame = match b.placed[&WindowId(i)] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
            };
            b.feed(DomainEvent::WindowMoved { id: WindowId(i), frame, at_ms: 100 + i });
        }
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.note(&out);
        out
    }

    fn note(&mut self, out: &[PlacementIntent]) {
        for i in out {
            match i {
                PlacementIntent::Overlay { monitor, hints } => {
                    self.lists.insert(*monitor, hints.clone());
                }
                PlacementIntent::DragOpacity { .. } => self.opacities += 1,
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                _ => {}
            }
        }
    }

    fn overlay(&mut self, phase: PointerPhase, at: (f64, f64), at_ms: u64) {
        let event = OverlayEvent { surface: OverlaySurface::Overview, phase, at };
        self.feed(DomainEvent::Overlay { event, at_ms });
    }

    fn rows(&self) -> Vec<Row> {
        self.layout.overview_rows()
    }

    fn thumb(&self, monitor: MonitorId) -> Option<Thumb> {
        self.lists.get(&monitor)?.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { from, w, h, grip, opacity, floating, sticky, .. } => {
                Some(Thumb { from: *from, w: *w, h: *h, grip: *grip, opacity: *opacity, floating: *floating, sticky: *sticky })
            }
            _ => None,
        })
    }

    fn the_thumb(&self) -> Thumb {
        self.thumb(MON).expect("a thumbnail is published")
    }

    /// Press at `at` on window 3's tile (offset `dx` from its centre) and travel past the lift.
    fn lift_3(&mut self, dx: f64) -> Rect {
        let t = tile(&self.rows(), 3);
        let at = (t.x + t.w / 2.0 + dx, t.y + t.h / 2.0);
        self.overlay(PointerPhase::Down, at, 1_000);
        self.overlay(PointerPhase::Moved, (at.0 + LIFT, at.1 + 1.0), 1_010);
        t
    }
}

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

fn tile(rows: &[Row], id: u64) -> Rect {
    rows.iter().flat_map(|r| r.columns.iter()).flat_map(|c| c.tiles.iter()).find(|t| t.id == WindowId(id)).expect("a tile").rect
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.5
}

fn size_of(tile_w: f64, tile_h: f64) -> (f64, f64) {
    let w = (tile_w * 0.4).max(320.0).min(tile_w);
    (w, w * tile_h / tile_w)
}

fn at_zoom(percent: u32) -> Bench {
    let mut b = Bench::seeded(&format!("[layout]\noverview-zoom = {percent}\n"), false);
    b.layout.toggle_overview(1_000);
    b
}

#[test]
fn a_lifted_window_is_a_thumbnail_sized_from_its_tile_at_the_floor_and_at_the_ceiling() {
    // Map decision 4. At 50 % the tile is 400 wide: 0.4 of it is under the 320 floor. At 30 % the tile is
    // 240: under the floor and the ceiling is the tile's own width.
    for zoom in [50, 30] {
        let mut b = at_zoom(zoom);
        let t = b.lift_3(0.0);
        let th = b.the_thumb();
        let (w, h) = size_of(t.w, t.h);
        assert!(near(th.w, w) && near(th.h, h), "zoom {zoom}: {th:?} vs {w}x{h}");
        assert!((th.opacity - 0.9).abs() < 1e-9 && !th.floating && !th.sticky, "zoom {zoom}: {th:?}");
        assert_eq!(th.from, t, "zoom {zoom}: it shrinks from the tile at the lift");
    }
    let mut b = at_zoom(30);
    let t = b.lift_3(0.0);
    assert!(near(b.the_thumb().w, t.w), "the ceiling is the tile's own width");
}

#[test]
fn the_thumbnail_is_held_by_the_point_grabbed_in_the_tile() {
    let mut b = at_zoom(50);
    let t = b.lift_3(t_quarter());
    let grip = b.the_thumb().grip;
    let want = ((t.w / 2.0 + t_quarter()) / t.w, 0.5);
    assert!(near(grip.0 * 1000.0, want.0 * 1000.0) && near(grip.1 * 1000.0, want.1 * 1000.0), "{grip:?} vs {want:?}");
}

fn t_quarter() -> f64 {
    80.0
}

#[test]
fn the_thumbnail_keeps_its_size_through_a_zoom_change_and_over_a_row_of_another_size() {
    let mut b = at_zoom(50);
    b.lift_3(0.0);
    let before = b.the_thumb();
    b.feed(DomainEvent::Pointer { input: PointerInput::Zoom { delta: -240 }, at_ms: 1_020 });
    let tile_w = b.rows().iter().flat_map(|r| r.columns.iter()).map(|c| c.rect.w).fold(0.0, f64::max);
    assert!(!near(tile_w, 400.0), "the zoom changed the picture: {tile_w}");
    b.overlay(PointerPhase::Moved, (1300.0, 700.0), 1_030);
    let after = b.the_thumb();
    assert_eq!((after.w, after.h, after.from), (before.w, before.h, before.from));
}

#[test]
fn a_right_press_shows_the_floating_look_at_the_floating_size_times_the_zoom_and_a_middle_press_the_sticky_one() {
    let mut b = Bench::seeded("[layout]\noverview-zoom = 50\nfloating-width = 600\nfloating-height = 400\n", false);
    b.layout.toggle_overview(1_000);
    let t = b.lift_3(0.0);
    let _ = t;
    let z = 0.5; // the configured zoom, above the floor
    press(&mut b, MouseButton::Right);
    let th = b.the_thumb();
    assert!(th.floating && !th.sticky && near(th.opacity, 1.0), "{th:?}");
    assert!(near(th.w, 600.0 * z) && near(th.h, 400.0 * z), "{th:?} at zoom {z}");
    press(&mut b, MouseButton::Middle);
    assert!(b.the_thumb().sticky, "the middle press frames it in the sticky ring's colour");
    press(&mut b, MouseButton::Right);
    let th = b.the_thumb();
    assert!(!th.floating && !th.sticky && near(th.opacity, 0.9), "back to the strip: {th:?}");
}

fn press(b: &mut Bench, button: MouseButton) {
    b.feed(DomainEvent::OverviewPan { button, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_050 });
}

#[test]
fn no_thumbnail_after_a_drop_after_esc_or_after_closing_with_the_window_in_hand() {
    let mut b = at_zoom(50);
    b.lift_3(0.0);
    assert!(b.thumb(MON).is_some());
    b.overlay(PointerPhase::Up, (300.0, 300.0), 1_100);
    assert!(b.thumb(MON).is_none(), "dropped");

    let mut b = at_zoom(50);
    b.lift_3(0.0);
    b.feed(DomainEvent::Key { chord: chord(0, VK_ESCAPE), at_ms: 1_100 });
    assert!(b.thumb(MON).is_none(), "Esc");

    let mut b = at_zoom(50);
    b.lift_3(0.0);
    let out = b.layout.toggle_overview(2_000);
    b.note(&out);
    let out = b.layout.handle(&DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_000 });
    b.note(&out);
    assert!(b.thumb(MON).is_none(), "closed in hand");
    assert!(!b.layout.overview_carrying(), "and the window is put back");
}

#[test]
fn no_drag_opacity_is_sent_for_an_overview_carry() {
    let mut b = at_zoom(50);
    b.lift_3(0.0);
    press(&mut b, MouseButton::Right);
    b.overlay(PointerPhase::Moved, (900.0, 500.0), 1_060);
    b.overlay(PointerPhase::Up, (900.0, 500.0), 1_100);
    assert_eq!(b.opacities, 0);
}

#[test]
fn the_thumbnail_is_on_the_monitor_under_the_pointer() {
    let mut b = Bench::seeded("[layout]\noverview-zoom = 50\n", true);
    b.layout.toggle_overview(1_000);
    b.lift_3(0.0);
    assert!(b.thumb(MON).is_some() && b.thumb(MonitorId(2)).is_none());
    b.overlay(PointerPhase::Moved, (3600.0, 600.0), 1_050);
    assert!(b.thumb(MonitorId(2)).is_some(), "now on the second monitor");
    assert!(b.thumb(MON).is_none(), "and gone from the first");
}

// ---- ticket 05: the drop flies into its slot -------------------------------------------------------

fn flight(b: &Bench, monitor: MonitorId) -> Option<(WindowId, Rect)> {
    b.lists.get(&monitor)?.iter().find_map(|h| match h {
        OverlayHint::DragFlight { id, to } => Some((*id, *to)),
        _ => None,
    })
}

fn has_tile(b: &Bench, id: u64) -> bool {
    b.rows().iter().flat_map(|r| r.columns.iter()).flat_map(|c| c.tiles.iter()).any(|t| t.id == WindowId(id))
}

fn settle(b: &mut Bench, id: u64) {
    b.feed(DomainEvent::DragFlightSettled { id: WindowId(id), at_ms: 1_500 });
}

/// Window 3 lifted, then dropped at `at`.
fn drop_3(b: &mut Bench, at: (f64, f64)) {
    b.lift_3(0.0);
    b.overlay(PointerPhase::Moved, at, 1_050);
    b.overlay(PointerPhase::Up, at, 1_100);
}

#[test]
fn a_drop_onto_a_strip_flies_to_the_slot_and_its_tile_stays_empty_until_settled() {
    let mut b = at_zoom(50);
    let first = tile(&b.rows(), 1);
    drop_3(&mut b, (first.x + first.w / 2.0, first.y + first.h / 2.0));
    let (id, to) = flight(&b, MON).expect("a flight is published");
    assert_eq!(id, WindowId(3));
    assert!(b.thumb(MON).is_none(), "the thumbnail became the flight");
    assert!(!has_tile(&b, 3), "the slot is open: the tile waits for the thumbnail");
    settle(&mut b, 3);
    assert!(has_tile(&b, 3), "drawn once it landed");
    assert_eq!(tile(&b.rows(), 3), to, "the flight aimed at the slot at the row's zoom");
    assert!(flight(&b, MON).is_none());
    assert_eq!(b.opacities, 0, "no real window is touched");
}

#[test]
fn esc_and_a_drop_over_nowhere_fly_home() {
    let mut b = at_zoom(50);
    b.lift_3(0.0);
    b.feed(DomainEvent::Key { chord: chord(0, VK_ESCAPE), at_ms: 1_100 });
    let (id, to) = flight(&b, MON).expect("Esc flies back");
    assert_eq!(id, WindowId(3));
    assert!(!has_tile(&b, 3));
    settle(&mut b, 3);
    assert_eq!(tile(&b.rows(), 3), to);

    let mut b = at_zoom(50);
    drop_3(&mut b, (1.0, 1199.0));
    let (id, to) = flight(&b, MON).expect("a drop over nowhere flies home");
    assert_eq!(id, WindowId(3));
    settle(&mut b, 3);
    assert_eq!(tile(&b.rows(), 3), to);
    assert_eq!(b.opacities, 0);
}

#[test]
fn closing_overview_mid_flight_settles_it_and_a_float_drop_or_a_closing_in_hand_has_none() {
    let mut b = at_zoom(50);
    b.lift_3(0.0);
    b.feed(DomainEvent::Key { chord: chord(0, VK_ESCAPE), at_ms: 1_100 });
    assert!(flight(&b, MON).is_some());
    let out = b.layout.toggle_overview(1_200);
    b.note(&out);
    assert!(flight(&b, MON).is_none(), "nothing left hanging");
    assert_eq!(b.opacities, 0);
    // The settle that follows is a no-op.
    settle(&mut b, 3);
    assert!(flight(&b, MON).is_none());

    let mut b = at_zoom(50);
    b.lift_3(0.0);
    press(&mut b, MouseButton::Right);
    b.overlay(PointerPhase::Moved, (900.0, 500.0), 1_060);
    b.overlay(PointerPhase::Up, (900.0, 500.0), 1_100);
    assert!(flight(&b, MON).is_none() && b.thumb(MON).is_none(), "a float drop fades out, it does not fly");

    let mut b = at_zoom(50);
    b.lift_3(0.0);
    let out = b.layout.toggle_overview(2_000);
    b.note(&out);
    assert!(flight(&b, MON).is_none(), "closing with the window in hand flies nothing");
}

// ---- ticket 08: a flight cut short still draws its tile ----------------------------------------------

#[test]
fn a_flight_cut_short_by_a_new_drag_repictures_so_the_tile_is_drawn() {
    let mut b = at_zoom(50);
    let first = tile(&b.rows(), 1);
    drop_3(&mut b, (first.x + first.w / 2.0, first.y + first.h / 2.0));
    assert!(flight(&b, MON).is_some() && !has_tile(&b, 3));
    let out = b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: 1_200 });
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Overview { up: true, .. })), "the picture is redrawn");
    assert!(has_tile(&b, 3));
    assert_eq!(b.opacities, 0);
}
