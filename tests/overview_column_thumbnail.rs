//! One-scene-3 ticket 06: a column carried by its plate in overview is the strip's drag thumbnail of its
//! visible windows (map decision 16), published in the monitor's overlay hint list. Through `Layout`'s
//! public seam only, in screen coordinates.

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerPhase};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{chord, VK_ESCAPE};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::{self, Row};

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 2400.0, 1200.0);
const LIFT: f64 = 17.0;

#[derive(Clone, Debug, PartialEq)]
struct Thumb {
    id: WindowId,
    from: Rect,
    w: f64,
    h: f64,
    grip: (f64, f64),
    opacity: f64,
    floating: bool,
    sticky: bool,
    parts: Vec<(WindowId, Rect)>,
}

struct Bench {
    layout: Layout,
    lists: std::collections::BTreeMap<MonitorId, Vec<OverlayHint>>,
    opacities: usize,
    placed: std::collections::BTreeMap<WindowId, Target>,
}

impl Bench {
    fn seeded(config: &str) -> Bench {
        let mut b = Bench { layout: Layout::new(64), lists: Default::default(), opacities: 0, placed: Default::default() };
        if !config.is_empty() {
            b.layout.configure(&niriwin::model::config::Config::parse(config), &[]);
        }
        let monitors = vec![MonitorDesc { id: MON, bounds: WORK, work_area: WORK, scale: 1.0, primary: true, key: None }];
        b.feed(DomainEvent::Topology { monitors, desktop: WORK, at_ms: 0 });
        for (i, x) in [(1u64, 0.0), (2, 900.0), (3, 1800.0)] {
            b.feed(DomainEvent::WindowObserved { attrs: attrs(i), frame: Rect::new(x, 100.0, 800.0, 600.0), minimized: false, monitor: MON, at_ms: i * 10 });
        }
        b.land();
        b
    }

    fn land(&mut self) {
        for i in 1..=3u64 {
            let frame = match self.placed[&WindowId(i)] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
            };
            self.feed(DomainEvent::WindowMoved { id: WindowId(i), frame, at_ms: 300 + i });
        }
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

    fn thumb(&self) -> Option<Thumb> {
        self.lists.get(&MON)?.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { id, from, w, h, grip, opacity, floating, sticky, parts } => {
                Some(Thumb { id: *id, from: *from, w: *w, h: *h, grip: *grip, opacity: *opacity, floating: *floating, sticky: *sticky, parts: parts.clone() })
            }
            _ => None,
        })
    }

    fn press_action(&mut self, action: Action, at_ms: u64) {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    self.feed(DomainEvent::Key { chord, at_ms });
                    return;
                }
            }
        }
        panic!("{action} is not in the default table");
    }

    /// Windows 1 and 2 into one column (a tabbed one when asked).
    fn pair(&mut self, tabbed: bool) {
        // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
        self.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 210 });
        self.press_action(Action::ConsumeOrExpelWindowLeft, 210);
        if tabbed {
            self.press_action(Action::ToggleTabbed, 220);
        }
        self.land();
    }

    /// The column of window `id` in the picture.
    fn cell(&self, id: u64) -> overview::Cell {
        self.rows().iter().flat_map(|r| r.columns.iter()).find(|c| c.tiles.iter().any(|t| t.id == WindowId(id))).expect("a column").clone()
    }

    /// The windows' own box of a column in the picture: what the thumbnail is the picture of.
    fn box_of(&self, id: u64) -> Rect {
        let c = self.cell(id);
        let top = c.tiles.iter().map(|t| t.rect.y).fold(f64::MAX, f64::min);
        let bottom = c.tiles.iter().map(|t| t.rect.bottom()).fold(f64::MIN, f64::max);
        Rect::new(c.rect.x, top, c.rect.w, bottom - top)
    }

    /// Press at `dx` from the centre of the plate, at its top edge of the column holding window `id`, travel past the lift.
    fn lift_column(&mut self, id: u64, dx: f64) -> ((f64, f64), Rect) {
        let boxed = self.box_of(id);
        let p = self.cell(id).plate;
        let at = (p.x + p.w / 2.0 + dx, p.y + 1.0); // the plate's top edge: well above the windows' box
        self.overlay(PointerPhase::Down, at, 1_000);
        self.overlay(PointerPhase::Moved, (at.0 + LIFT, at.1 + 1.0), 1_010);
        (at, boxed)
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

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.5
}

fn size_of(w: f64, h: f64) -> (f64, f64) {
    let tw = (w * 0.4).max(320.0).min(w);
    (tw, tw * h / w)
}

fn at_zoom(percent: u32) -> Bench {
    let mut b = Bench::seeded(&format!("[layout]\noverview-zoom = {percent}\n"));
    b.pair(false);
    b.layout.toggle_overview(1_000);
    b
}

#[test]
fn a_column_in_hand_names_its_windows_with_their_places_in_the_picture() {
    let mut b = at_zoom(50);
    b.lift_column(1, 0.0);
    let th = b.thumb().expect("a column thumbnail");
    assert_eq!(th.parts.len(), 2, "{th:?}");
    assert_eq!((th.parts[0].0, th.parts[1].0), (WindowId(1), WindowId(2)));
    let (a, c) = (th.parts[0].1, th.parts[1].1);
    assert!(near(a.x * 1e3, 0.0) && near(a.w * 1e3, 1e3) && near(a.y * 1e3, 0.0), "{a:?}");
    assert!(near(c.x * 1e3, 0.0) && near(c.w * 1e3, 1e3) && near(c.bottom() * 1e3, 1e3), "{c:?}");
    assert!(c.y >= a.bottom() - 1e-6 && a.h > 0.2 && c.h > 0.2, "stacked: {a:?} {c:?}");
}

#[test]
fn a_tabbed_column_shows_its_visible_tab_alone() {
    let mut b = Bench::seeded("[layout]\noverview-zoom = 50\n");
    b.pair(true);
    b.layout.toggle_overview(1_000);
    let head = b.rows()[0].columns.iter().find_map(|c| c.head).expect("a head");
    b.lift_column(head.0, 0.0);
    let th = b.thumb().expect("a column thumbnail");
    assert_eq!(th.parts.len(), 1, "{th:?}");
    let r = th.parts[0].1;
    assert!(near(r.w * 1e3, 1e3) && near(r.h * 1e3, 1e3) && near(r.x * 1e3, 0.0) && near(r.y * 1e3, 0.0), "{r:?}");
}

#[test]
fn its_size_is_the_windows_own_box_by_the_one_rule_and_its_grip_the_press_point_on_the_plate() {
    for zoom in [50, 30] {
        let mut b = at_zoom(zoom);
        let (at, boxed) = b.lift_column(1, 60.0);
        let th = b.thumb().expect("a column thumbnail");
        let (w, h) = size_of(boxed.w, boxed.h);
        assert!(near(th.w, w) && near(th.h, h), "zoom {zoom}: {th:?} vs {w}x{h}");
        assert_eq!(th.from, boxed, "zoom {zoom}");
        assert!(!th.floating && !th.sticky && (th.opacity - 0.9).abs() < 1e-9, "{th:?}");
        // The plate is above the windows' box: the press keeps its place relative to the box (a grip y above
        // it), so the picture is the windows' box shrunk about the press point and does not jump.
        let want = (((at.0 - boxed.x) / boxed.w).clamp(0.0, 1.0), (at.1 - boxed.y) / boxed.h);
        assert!(want.1 < 0.0, "the press is above the box: {at:?} {boxed:?}");
        assert!(near(th.grip.0 * 1e3, want.0 * 1e3) && near(th.grip.1 * 1e3, want.1 * 1e3), "zoom {zoom}: {:?} vs {want:?}", th.grip);
        let top = at.1 + 1.0 - th.grip.1 * th.h; // the pointer has moved 1 px down since the press
        let shrunk = at.1 - (at.1 - boxed.y) * th.h / boxed.h;
        assert!(near(top, shrunk + 1.0), "zoom {zoom}: top {top} vs {shrunk}");
    }
}

#[test]
fn right_and_middle_presses_change_nothing_in_a_column_thumbnail() {
    let mut b = at_zoom(50);
    b.lift_column(1, 0.0);
    let before = b.thumb();
    assert!(before.is_some());
    for button in [MouseButton::Right, MouseButton::Middle, MouseButton::Right] {
        b.feed(DomainEvent::OverviewPan { button, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_050 });
        assert_eq!(b.thumb(), before);
    }
    assert_eq!(b.opacities, 0);
}

fn settle(b: &mut Bench, id: u64) {
    b.feed(DomainEvent::DragFlightSettled { id: WindowId(id), at_ms: 1_500 });
}

#[test]
fn the_seam_is_aimed_from_the_thumbnails_drawn_left_edge() {
    // Grabbed by its right-hand end: the drawn edge is the grip's share of the thumbnail left of the pointer.
    let mut b = at_zoom(50);
    let p = b.cell(1).plate;
    let at = (p.right() - 2.0, p.y + p.h / 2.0);
    b.overlay(PointerPhase::Down, at, 1_000);
    b.overlay(PointerPhase::Moved, (at.0 + LIFT, at.1), 1_010);
    let th = b.thumb().expect("a thumbnail");
    let x = 1_450.0;
    b.overlay(PointerPhase::Moved, (x, at.1), 1_020);
    let want_left = x - th.grip.0 * th.w;
    let seam = overview::seam_for_column(&b.rows(), MON, 0, want_left).expect("a seam");
    b.overlay(PointerPhase::Up, (x, at.1), 1_100);
    settle(&mut b, 1);
    let order: Vec<u64> = b.rows()[0].columns.iter().filter_map(|c| c.head).map(|h| h.0).collect();
    assert_eq!(order.iter().position(|h| *h == 2), Some(seam), "{order:?}, aimed at seam {seam}");
}

fn flight(b: &Bench) -> Option<(WindowId, Rect)> {
    b.lists.get(&MON)?.iter().find_map(|h| match h {
        OverlayHint::DragFlight { id, to } => Some((*id, *to)),
        _ => None,
    })
}

fn has_tile(b: &Bench, id: u64) -> bool {
    b.rows().iter().flat_map(|r| r.columns.iter()).flat_map(|c| c.tiles.iter()).any(|t| t.id == WindowId(id))
}

#[test]
fn a_column_dropped_onto_a_seam_flies_into_its_place_with_its_tiles_absent_until_settled() {
    let mut b = at_zoom(50);
    let (at, _) = b.lift_column(1, 0.0);
    let x = 2_300.0;
    b.overlay(PointerPhase::Moved, (x, at.1), 1_020);
    b.overlay(PointerPhase::Up, (x, at.1), 1_100);
    let (id, to) = flight(&b).expect("a flight is published");
    assert_eq!(id, WindowId(1));
    assert!(b.thumb().is_none(), "the thumbnail became the flight");
    assert!(!has_tile(&b, 1) && !has_tile(&b, 2), "the column's tiles wait for the thumbnail");
    settle(&mut b, 1);
    assert!(has_tile(&b, 1) && has_tile(&b, 2));
    assert_eq!(b.box_of(1), to, "the flight aimed at the column's place");
    assert!(flight(&b).is_none());
    assert_eq!(b.opacities, 0);
}

#[test]
fn a_column_put_back_flies_home() {
    let mut b = at_zoom(50);
    let (_, boxed) = b.lift_column(1, 0.0);
    b.feed(DomainEvent::Key { chord: chord(0, VK_ESCAPE), at_ms: 1_100 });
    let (id, to) = flight(&b).expect("Esc flies back");
    assert_eq!(id, WindowId(1));
    assert!(!has_tile(&b, 1) && !has_tile(&b, 2));
    settle(&mut b, 1);
    assert_eq!(to, boxed, "home is where it was");
    assert_eq!(b.box_of(1), boxed);
}
