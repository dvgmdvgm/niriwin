//! Characterisation (one-scene, stage 1): what a carry in overview shows and does today.
//! Through `Layout`'s public seam only: overlay gestures in, the published insert marker and
//! the landed desktop rectangles out. Every assertion is in screen coordinates - the marker is
//! compared with the rows the overlay is drawn from, the landings with the frames the shell is
//! told to place. A later ticket may change how these are computed; it may not change them.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_MAXIMIZEBOX, WS_THICKFRAME};
use niriwin::model::events::{DomainEvent, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerPhase};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{chord, VK_ESCAPE};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::Row;

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 2400.0, 1200.0);
/// Just past the lift threshold: 16 px of screen travel from the press, at every zoom (map decision 10).
const LIFT: f64 = 17.0;

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    /// The last insert marker the model published, `None` when it withdrew it.
    hint: Option<Rect>,
    /// Every pin the model asked for, in order.
    pins: Vec<(u64, bool)>,
}

impl Bench {
    /// Three 800 px columns (windows 1, 2, 3) on one 2400 x 1200 monitor, settled.
    fn seeded() -> Bench {
        Bench::seeded_with("")
    }

    /// [`Bench::seeded`] under a config; window 3 has the class `Big`, for a rule to match.
    fn seeded_with(config: &str) -> Bench {
        let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new(), hint: None, pins: Vec::new() };
        if !config.is_empty() {
            b.layout.configure(&niriwin::model::config::Config::parse(config), &[]);
        }
        let m = MonitorDesc { id: MON, bounds: WORK, work_area: WORK, scale: 1.0, primary: true, key: None };
        b.feed(DomainEvent::Topology { monitors: vec![m], desktop: WORK, at_ms: 0 });
        for (i, x) in [(1u64, 0.0), (2, 900.0), (3, 1800.0)] {
            b.feed(DomainEvent::WindowObserved {
                attrs: attrs(i),
                frame: Rect::new(x, 100.0, 800.0, 600.0),
                minimized: false,
                monitor: MON,
                at_ms: i * 10,
            });
        }
        for i in 1..=3u64 {
            b.lands(i, 100 + i);
        }
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.note(&out);
        // The thumbnail's flight lands at once here (the shell's `DragFlightSettled`); its answer
        // is not part of `out`.
        for i in &out {
            if let PlacementIntent::Overlay { hints, .. } = i {
                for h in hints {
                    if let OverlayHint::DragFlight { id, .. } = h {
                        let settled = self.layout.handle(&DomainEvent::DragFlightSettled { id: *id, at_ms: 0 });
                        self.note(&settled);
                    }
                }
            }
        }
        out
    }

    fn note(&mut self, out: &[PlacementIntent]) {
        for i in out {
            match i {
                PlacementIntent::PinWindow { id, pinned } => self.pins.push((id.0, *pinned)),
                // Map decision 4: the insert hint is the monitor's overlay hint list.
                PlacementIntent::Overlay { hints, .. } => {
                    self.hint = hints.iter().find_map(|h| match h {
                        OverlayHint::InsertionSeam { rect } | OverlayHint::JoinBar { rect } => Some(*rect),
                        _ => None,
                    })
                }
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                _ => {}
            }
        }
    }

    fn lands(&mut self, id: u64, at_ms: u64) {
        let id = WindowId(id);
        let frame = match self.placed[&id] {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn open(&mut self) {
        let out = self.layout.toggle_overview(1_000);
        self.note(&out);
    }

    /// Overview closing, the camera's arrival answered at once: the one episode that places.
    fn close(&mut self) {
        let out = self.layout.toggle_overview(2_000);
        self.note(&out);
        self.feed(DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_000 });
    }

    fn overlay(&mut self, phase: PointerPhase, at: (f64, f64), at_ms: u64) {
        let event = OverlayEvent { surface: OverlaySurface::Overview, phase, at };
        self.feed(DomainEvent::Overlay { event, at_ms });
    }

    fn rows(&self) -> Vec<Row> {
        self.layout.overview_rows()
    }

    /// Press on `at` and travel past the lift threshold.
    fn lift(&mut self, at: (f64, f64)) {
        self.overlay(PointerPhase::Down, at, 1_000);
        self.overlay(PointerPhase::Moved, (at.0 + LIFT, at.1 + 1.0), 1_010);
    }

    fn pick_up(&mut self, id: u64) {
        self.lift(centre(tile(&self.rows(), id)));
    }

    fn pick_up_plate(&mut self, id: u64) {
        let plate = self.rows().iter().flat_map(|r| r.columns.iter()).find(|c| c.head == Some(WindowId(id))).expect("a plate").plate;
        self.lift(centre(plate));
    }

    fn move_to(&mut self, at: (f64, f64), at_ms: u64) {
        self.overlay(PointerPhase::Moved, at, at_ms);
    }

    /// The release, with the travel that reaches it: a column lands where it was last aimed.
    fn drop_at(&mut self, at: (f64, f64)) {
        self.move_to(at, 1_100);
        self.overlay(PointerPhase::Up, at, 1_110);
    }

    fn rect(&self, id: u64) -> Rect {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r,
            other => panic!("{id} was not placed with a size: {other:?}"),
        }
    }

    fn marker(&self) -> Rect {
        self.hint.expect("a marker is published")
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
        identity: niriwin::model::attrs::Identity { class: match id {
            3 => Some("Big".to_string()),
            4 => Some("Flt".to_string()),
            _ => None,
        }, ..Default::default() },
    }
}

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn tile(rows: &[Row], id: u64) -> Rect {
    rows.iter().flat_map(|r| r.columns.iter()).flat_map(|c| c.tiles.iter()).find(|t| t.id == WindowId(id)).expect("a tile").rect
}

fn home(b: &Bench) -> Row {
    b.rows().into_iter().find(|r| r.workspace == 0).expect("workspace 0")
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.5
}

/// The seam bar (owner, 2026-11-28): narrow, and covering the seam line `x`.
fn bar_on(m: Rect, x: f64) -> bool {
    m.w < 20.0 && m.x - 1.5 <= x && x <= m.right() + 1.5
}

// ---------------------------------------------------------------- the marker, a window carried

/// Window 3 lifted; columns 1 and 2 remain, the pointer at `fx` of column 1's width.
fn carrying_3_over_column_1(fx: f64) -> (Bench, Rect) {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(3);
    let col = home(&b).columns[0].rect;
    b.move_to((col.x + col.w * fx, centre(col).1), 1_050);
    (b, col)
}

#[test]
fn the_left_third_of_a_column_marks_the_seam_before_it() {
    let (b, col) = carrying_3_over_column_1(1.0 / 6.0);
    let (m, row) = (b.marker(), home(&b));
    // Next to a column the hint is a bar just inside its left edge, never the column filled.
    assert!(near(m.x, col.x) && bar_on(m, col.x), "a bar on the column's left edge: {m:?} vs {col:?}");
    assert!(m.h > col.h / 2.0, "the lane's height, not a join: {m:?}");
    assert!(m.y >= row.view.y && m.bottom() <= row.view.bottom() + 0.5, "inside its row: {m:?} {:?}", row.view);
}

#[test]
fn the_right_third_of_a_column_marks_the_seam_after_it() {
    let (b, col) = carrying_3_over_column_1(5.0 / 6.0);
    let (m, next) = (b.marker(), home(&b).columns[1].rect);
    // The bar is centred in the gap between columns 1 and 2.
    assert!(bar_on(m, next.x) && near(m.x + m.w / 2.0, (col.right() + next.x) / 2.0), "the seam between columns 1 and 2: {m:?}");
    assert!(m.h > col.h / 2.0, "the lane's height, not a join: {m:?}");
}

#[test]
fn the_middle_third_of_a_column_marks_a_join_across_the_column() {
    let (b, col) = carrying_3_over_column_1(0.5);
    let m = b.marker();
    assert!(near(m.x, col.x) && near(m.w, col.w), "the column's width: {m:?} vs {col:?}");
    // Map decision 5: the join is the tile the window gets, half the lane with two tiles.
    assert!(near(m.h, home(&b).view.h / 2.0), "the tile the window gets: {m:?}");
}

#[test]
fn the_midpoint_of_the_gap_between_columns_marks_that_seam() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(3);
    let (l, r) = (home(&b).columns[0].rect, home(&b).columns[1].rect);
    let mid = (l.right() + r.x) / 2.0;
    b.move_to((mid, centre(l).1), 1_050);
    // The bar is centred on the gap's midpoint.
    let m = b.marker();
    assert!(bar_on(m, r.x) && near(m.x + m.w / 2.0, mid), "{m:?}");
}

// ---------------------------------------------------------------- the marker, a column carried

/// Column 1 by its plate, then walked right along its own row until the marker moves.
/// Returns the bench, the x where it moved, the y of the walk and the marker's centre before.
fn walk_until_the_seam_moves() -> (Bench, f64, f64, f64) {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up_plate(1);
    let row = home(&b);
    let y = row.rect.y + row.rect.h / 2.0;
    b.move_to((row.rect.x + 1.0, y), 1_050);
    let before = b.marker().x;
    for i in 1..=2_000u64 {
        b.move_to((i as f64, y), 1_100 + i);
        if !near(b.marker().x, before) {
            return (b, i as f64, y, before);
        }
    }
    panic!("walking right never moved the seam");
}

#[test]
fn a_column_carry_marks_the_seam_nearest_its_drawn_left_edge() {
    let (b, _, _, before) = walk_until_the_seam_moves();
    let row = home(&b);
    // Column 1 is out of the strip: the seams are the left of column 2 and the ends.
    // The marker is the bar on one of those seams.
    let seams = [row.columns[0].rect.x, row.columns[1].rect.x, row.columns[1].rect.right()];
    assert!(seams.iter().any(|s| bar_on(b.marker(), *s)), "{seams:?} vs {:?}", b.marker());
    assert!(!near(b.marker().x, before), "it really moved");
}

#[test]
fn a_column_carry_holds_its_seam_within_the_threshold_and_gives_it_up_past() {
    let (mut b, x, y, before) = walk_until_the_seam_moves();
    let accepted = b.marker().x;
    // One, ten and 18 px back are on the old side of the boundary but inside the hold ...
    // (18 px: the carry holds 20 px like a window's, map decision 10, no longer 16.)
    for back in [1.0, 10.0, 18.0] {
        b.move_to((x - back, y), 5_000);
        assert!(near(b.marker().x, accepted), "{back} px back keeps the seam");
    }
    // ... and 22 px back is past it.
    b.move_to((x - 22.0, y), 5_100);
    assert!(near(b.marker().x, before), "22 px back gives it up");
}

// ---------------------------------------------------------------- the landings

#[test]
fn a_window_dropped_at_a_seam_becomes_a_column_of_its_own() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(3);
    let first = home(&b).columns[0].rect;
    b.drop_at((first.x + first.w / 6.0, centre(first).1));
    b.close();
    assert!(near(b.rect(3).x, 0.0) && near(b.rect(3).w, 800.0), "{:?}", b.rect(3));
    assert!(near(b.rect(1).x, 800.0) && near(b.rect(2).x, 1600.0));
}

#[test]
fn a_window_dropped_on_a_column_joins_it_at_the_slot_under_the_pointer() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(2);
    let t = tile(&b.rows(), 1);
    b.drop_at(centre(t));
    b.close();
    let (one, two) = (b.rect(1), b.rect(2));
    assert!(near(one.x, two.x) && near(one.w, two.w), "{one:?} {two:?}");
    assert!(near(one.h, 600.0) && near(two.y, one.y + 600.0), "stacked under it: {one:?} {two:?}");
    assert!(near(b.rect(3).x, 800.0), "the strip closed up behind");
}

#[test]
fn a_window_dropped_on_another_workspace_lands_there_alone_and_is_parked() {
    let mut b = Bench::seeded();
    b.open();
    let ws1 = b.rows().into_iter().find(|r| r.workspace == 1).expect("workspace 1").rect;
    b.pick_up(3);
    b.drop_at(centre(ws1));
    b.close();
    assert!(matches!(b.placed[&WindowId(3)], Target::MoveOnly { .. }), "{:?}", b.placed[&WindowId(3)]);
    let ws1 = b.rows().into_iter().find(|r| r.workspace == 1).expect("workspace 1");
    assert_eq!(ws1.columns.len(), 1);
    assert_eq!(ws1.columns[0].head, Some(WindowId(3)));
    assert!(near(b.rect(2).x, 800.0), "the strip it left closed up");
}

/// Where the point `at` on `row` is on its monitor: the row's view is the monitor's work area at the zoom.
fn on_monitor(row: &Row, at: (f64, f64)) -> (f64, f64) {
    let z = row.view.h / WORK.h;
    (WORK.x + (at.0 - row.view.x) / z, WORK.y + (at.1 - row.view.y) / z)
}

/// Window 3 picked up by `grip` of its tile, the float toggle pressed, dropped on `workspace`'s row at `at(row)`.
/// Returns the bench after the drop, the dropped-on row and the drop point.
fn float_dropped(config: &str, grip: (f64, f64), workspace: usize, at: impl Fn(&Row) -> (f64, f64)) -> (Bench, Row, (f64, f64)) {
    let mut b = Bench::seeded_with(config);
    b.open();
    let t = tile(&b.rows(), 3);
    b.lift((t.x + grip.0 * t.w, t.y + grip.1 * t.h));
    // The right button with a window in hand flips whether the drop floats it.
    b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_050 });
    assert!(b.layout.overview_carrying(), "the window is in hand");
    let row = b.rows().into_iter().find(|r| r.workspace == workspace).expect("the row");
    let drop = at(&row);
    let before = b.placed.clone();
    b.drop_at(drop);
    assert_eq!(b.placed, before, "no placement before overview closes");
    assert!(!b.layout.overview_carrying(), "dropped");
    (b, row, drop)
}

fn at_fraction(fx: f64, fy: f64) -> impl Fn(&Row) -> (f64, f64) {
    move |r| (r.view.x + r.view.w * fx, r.view.y + r.view.h * fy)
}

#[test]
fn a_window_dropped_with_the_float_toggle_lands_at_the_drop_point_by_its_grip() {
    // Map decision 10: the float lands at the drop point by its grip, not centred on the work area.
    let (mut b, row, drop) = float_dropped("", (0.25, 0.75), 0, at_fraction(0.3, 0.6));
    b.close();
    let (r, p) = (b.rect(3), on_monitor(&row, drop));
    assert!(near(r.x + 0.25 * r.w, p.0), "held by its grip across: {r:?} at {p:?}");
    assert!(near(r.y + 0.75 * r.h, p.1), "held by its grip down: {r:?} at {p:?}");
    assert!(near(r.w, 1280.0) && near(r.h, 800.0), "at its floating size: {r:?}");
    assert!(near(b.rect(1).x, 0.0) && near(b.rect(2).x, 800.0), "and the strip lost it");
}

#[test]
fn a_float_dropped_on_another_workspace_lands_there_and_the_shown_one_stays() {
    let (mut b, row, drop) = float_dropped("", (0.5, 0.5), 1, at_fraction(0.4, 0.3));
    let placed = b.placed.clone();
    b.close();
    assert!(near(b.rect(1).x, 0.0) && near(b.rect(2).x, 800.0), "the shown workspace is kept, without the window");
    assert_ne!(placed[&WindowId(3)], b.placed[&WindowId(3)], "nothing real moved before the close");
    let out = b.layout.switch_workspace(MON, true, 3_000);
    b.note(&out);
    let (r, p) = (b.rect(3), on_monitor(&row, drop));
    assert!(near(r.x + 0.5 * r.w, p.0) && near(r.y + 0.5 * r.h, p.1), "at the drop point's place on its monitor: {r:?} at {p:?}");
    assert!(near(r.w, 1280.0) && near(r.h, 800.0), "at its floating size: {r:?}");
}

#[test]
fn a_float_dropped_in_overview_takes_its_rules_floating_size() {
    let rule = "[[window-rule]]\nfloating-size = \"1000x700\"\nmatch = { class-equals = \"Big\" }\n";
    let (mut b, ..) = float_dropped(rule, (0.5, 0.5), 0, at_fraction(0.5, 0.5));
    b.close();
    let r = b.rect(3);
    assert!(near(r.w, 1000.0) && near(r.h, 700.0), "{r:?}");
}

#[test]
fn a_column_dropped_by_its_plate_at_the_far_end_goes_last_and_keeps_its_width() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up_plate(1);
    let row = home(&b);
    b.drop_at((row.rect.right() - 1.0, row.rect.y + row.rect.h / 2.0));
    b.close();
    assert!(near(b.rect(2).x, 0.0) && near(b.rect(3).x, 800.0), "closed up: {:?} {:?}", b.rect(2), b.rect(3));
    assert!(near(b.rect(1).x, 1600.0) && near(b.rect(1).w, 800.0), "last, same width: {:?}", b.rect(1));
}

#[test]
fn a_column_dropped_by_its_plate_on_another_workspace_lands_there() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up_plate(3);
    let ws1 = b.rows().into_iter().find(|r| r.workspace == 1).expect("workspace 1").rect;
    b.drop_at(centre(ws1));
    b.close();
    let ws1 = b.rows().into_iter().find(|r| r.workspace == 1).expect("workspace 1");
    assert_eq!(ws1.columns.len(), 1);
    assert_eq!(ws1.columns[0].head, Some(WindowId(3)));
    assert!(matches!(b.placed[&WindowId(3)], Target::MoveOnly { .. }));
}

#[test]
fn overview_shows_the_widths_a_drop_will_have_once_it_closes() {
    // Full width when alone: the picture is the desktop the close will lay out, not the old one.
    let mut b = Bench::seeded_with("[layout]\ngap = 0\nmargin = 0\n[window]\ndefault-width = \"1/3\"\nfull-width-when-alone = true\n");
    b.open();
    let row = |b: &Bench, ws: usize| b.rows().into_iter().find(|r| r.workspace == ws).expect("a row");
    let widths = |b: &Bench, ws: usize| {
        let r = row(b, ws);
        r.columns.iter().map(|c| c.rect.w / r.view.w).collect::<Vec<_>>()
    };
    b.pick_up_plate(3);
    b.drop_at(centre(row(&b, 1).rect));
    let lone = widths(&b, 1);
    assert!(lone.len() == 1 && near(lone[0] * 100.0, 100.0), "alone on workspace 2, so full: {lone:?}");

    b.pick_up_plate(2);
    b.drop_at(centre(row(&b, 1).rect));
    let pair = widths(&b, 1);
    assert!(pair.len() == 2 && pair.iter().all(|w| near(w * 300.0, 100.0)), "a neighbour ends the loan: {pair:?}");
    let left = widths(&b, 0);
    assert!(left.len() == 1 && near(left[0] * 100.0, 100.0), "the one left behind is alone now: {left:?}");

    // And the close lays out exactly that.
    b.close();
    assert!(near(b.rect(1).x, 0.0) && near(b.rect(1).w, 2400.0), "{:?}", b.rect(1));
}

#[test]
fn the_marker_is_withdrawn_when_the_drop_lands() {
    let (mut b, col) = carrying_3_over_column_1(1.0 / 6.0);
    assert!(b.hint.is_some());
    b.overlay(PointerPhase::Up, (col.x + 1.0, centre(col).1), 1_200);
    assert!(b.hint.is_none());
}

// ---------------------------------------------------------------- the hold, a window carried (one-scene-2, ticket 02)

/// Map decision 10: a window carry holds its place by the strip's 20 px, measured on screen, at any zoom.
fn carrying_3_at_zoom(percent: u32) -> (Bench, Rect) {
    let mut b = Bench::seeded();
    b.layout.configure(&niriwin::model::config::Config::parse(&format!("[layout]\noverview-zoom = {percent}\n")), &[]);
    b.open();
    b.pick_up(3);
    let col = home(&b).columns[0].rect;
    (b, col)
}

/// Map decision 5: a join is a tile of the column; the seam beside it is the whole lane tall.
fn is_join(m: Rect, col: Rect) -> bool {
    near(m.x, col.x) && near(m.w, col.w) && m.h < col.h * 0.8
}

#[test]
fn a_held_join_stays_until_the_pointer_is_20_screen_px_past_the_border_at_any_zoom() {
    for zoom in [50, 30] {
        let (mut b, col) = carrying_3_at_zoom(zoom);
        let (y, edge) = (centre(col).1, col.x + col.w / 3.0);
        b.move_to((col.x + col.w / 2.0, y), 1_050);
        assert!(is_join(b.marker(), col), "zoom {zoom}: joins in the middle third");
        b.move_to((edge - 10.0, y), 1_060);
        assert!(is_join(b.marker(), col), "zoom {zoom}: 10 px past the border still holds the join");
        b.move_to((edge - 30.0, y), 1_070);
        assert!(!is_join(b.marker(), col), "zoom {zoom}: 30 px past it gives the join up: {:?}", b.marker());
    }
}

// ---------------------------------------------------------------- the lift threshold

/// Press window 3 and travel `dx` px right; is it out of its column, in hand?
fn lifted_after(b: &mut Bench, dx: f64) -> bool {
    let at = centre(tile(&b.rows(), 3));
    b.overlay(PointerPhase::Down, at, 1_000);
    b.overlay(PointerPhase::Moved, (at.0 + dx, at.1), 1_010);
    !b.rows().iter().flat_map(|r| r.columns.iter()).any(|c| c.tiles.iter().any(|t| t.id == WindowId(3)))
}

#[test]
fn a_window_lifts_after_16_px_of_screen_travel_at_every_zoom() {
    use niriwin::model::events::PointerInput;
    for zoom_delta in [0, -240] {
        let mut b = Bench::seeded();
        b.open();
        if zoom_delta != 0 {
            b.feed(DomainEvent::Pointer { input: PointerInput::Zoom { delta: zoom_delta }, at_ms: 1_005 });
        }
        assert!(!lifted_after(&mut b, 15.0), "15 px is not a lift (zoom {zoom_delta})");
        let mut b2 = Bench::seeded();
        b2.open();
        if zoom_delta != 0 {
            b2.feed(DomainEvent::Pointer { input: PointerInput::Zoom { delta: zoom_delta }, at_ms: 1_005 });
        }
        assert!(lifted_after(&mut b2, 17.0), "17 px is a lift (zoom {zoom_delta})");
    }
}

#[test]
fn a_held_seam_stays_until_the_pointer_is_20_screen_px_into_the_middle_third_at_any_zoom() {
    for zoom in [50, 30] {
        let (mut b, col) = carrying_3_at_zoom(zoom);
        let (y, edge) = (centre(col).1, col.x + col.w / 3.0);
        b.move_to((edge - 30.0, y), 1_050);
        assert!(!is_join(b.marker(), col), "zoom {zoom}: a seam in the left third");
        b.move_to((edge + 10.0, y), 1_060);
        assert!(!is_join(b.marker(), col), "zoom {zoom}: 10 px into the middle third still holds the seam");
        b.move_to((edge + 30.0, y), 1_070);
        assert!(is_join(b.marker(), col), "zoom {zoom}: 30 px in joins");
    }
}

#[test]
fn the_drop_lands_where_the_held_marker_showed() {
    let (mut b, col) = carrying_3_over_column_1(0.5);
    let (y, edge) = (centre(col).1, col.x + col.w / 3.0);
    b.move_to((edge - 10.0, y), 1_060);
    assert!(is_join(b.marker(), col), "the marker holds the join");
    b.overlay(PointerPhase::Up, (edge - 10.0, y), 1_110);
    b.close();
    assert!(near(b.rect(3).x, b.rect(1).x), "the drop joined column 1: {:?} {:?}", b.rect(3), b.rect(1));
}

#[test]
fn a_window_dropped_between_two_tiles_joins_between_those_two() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(2);
    b.drop_at(centre(tile(&b.rows(), 1)));
    b.pick_up(3);
    let (one, two) = (tile(&b.rows(), 1), tile(&b.rows(), 2));
    b.drop_at((one.x + one.w / 2.0, (one.bottom() + two.y) / 2.0 + 1.0));
    b.close();
    let (r1, r2, r3) = (b.rect(1), b.rect(2), b.rect(3));
    assert!(near(r3.x, r1.x) && r3.y > r1.y && r3.y < r2.y, "3 sits between 1 and 2: {r1:?} {r3:?} {r2:?}");
}

#[test]
fn a_press_that_moves_under_8_px_and_is_released_is_a_click_on_the_tile() {
    let mut b = Bench::seeded();
    b.open();
    let at = centre(tile(&b.rows(), 3));
    b.overlay(PointerPhase::Down, at, 1_000);
    b.overlay(PointerPhase::Moved, (at.0 + 7.0, at.1), 1_010);
    b.overlay(PointerPhase::Up, at, 1_020);
    assert!(!b.layout.overview_open(), "the release was a click that focused the tile and closed overview");
}

#[test]
fn a_move_between_8_and_16_px_lifts_nothing() {
    let mut b = Bench::seeded();
    b.open();
    assert!(!lifted_after(&mut b, 12.0));
}

// ---------------------------------------------------------------- one-scene-2/09: the middle press

fn press(b: &mut Bench, button: MouseButton) {
    b.feed(DomainEvent::OverviewPan { button, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_050 });
}

/// Window 3 in hand, the buttons pressed in order, dropped on `workspace`'s row.
fn sticky_dropped(buttons: &[MouseButton], workspace: usize) -> (Bench, Row, (f64, f64)) {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(3);
    for &button in buttons {
        press(&mut b, button);
    }
    let row = b.rows().into_iter().find(|r| r.workspace == workspace).expect("the row");
    let drop = at_fraction(0.4, 0.3)(&row);
    b.drop_at(drop);
    (b, row, drop)
}

#[test]
fn a_sticky_drop_pins_nothing_until_overview_closes_and_then_once() {
    let (mut b, ..) = sticky_dropped(&[MouseButton::Middle], 0);
    assert!(b.pins.is_empty(), "nothing real changes while overview is up");
    b.close();
    assert_eq!(b.pins, [(3, true)]);
}

#[test]
fn a_sticky_drop_on_another_workspace_lands_on_the_shown_one_at_the_drop_point_by_its_grip() {
    let (mut b, row, drop) = sticky_dropped(&[MouseButton::Middle], 1);
    b.close();
    assert_eq!(b.pins, [(3, true)]);
    let (r, p) = (b.rect(3), on_monitor(&row, drop));
    assert!(near(r.x + 0.5 * r.w, p.0) && near(r.y + 0.5 * r.h, p.1), "{r:?} at {p:?}");
    assert!(near(b.rect(1).x, 0.0) && near(b.rect(2).x, 800.0), "on the shown workspace, the strip lost it");
}

#[test]
fn the_middle_and_right_presses_walk_the_three_targets() {
    // Strip -middle-> sticky -middle-> floating -right-> strip: a drop pins only while aimed at sticky.
    for (buttons, pinned) in [
        (&[MouseButton::Middle][..], true),
        (&[MouseButton::Middle, MouseButton::Middle], false),
        (&[MouseButton::Middle, MouseButton::Right], false),
        (&[MouseButton::Right, MouseButton::Middle], true),
    ] {
        let (mut b, ..) = sticky_dropped(buttons, 0);
        b.close();
        assert_eq!(!b.pins.is_empty(), pinned, "{buttons:?}: {:?}", b.pins);
    }
}

#[test]
fn nothing_is_pinned_after_esc_a_close_in_hand_or_a_drop_outside_every_row() {
    let held = || {
        let mut b = Bench::seeded();
        b.open();
        b.pick_up(3);
        press(&mut b, MouseButton::Middle);
        b
    };
    let mut b = held();
    b.feed(DomainEvent::Key { chord: chord(0, VK_ESCAPE), at_ms: 1_100 });
    b.close();
    assert!(b.pins.is_empty(), "Esc: {:?}", b.pins);

    let mut b = held();
    b.close();
    assert!(b.pins.is_empty(), "closed in hand: {:?}", b.pins);

    let mut b = held();
    b.drop_at((-500.0, -500.0));
    b.close();
    assert!(b.pins.is_empty(), "outside every row: {:?}", b.pins);
}

#[test]
fn a_pin_owed_for_a_window_that_died_before_the_close_is_dropped() {
    let (mut b, ..) = sticky_dropped(&[MouseButton::Middle], 0);
    b.feed(DomainEvent::WindowVanished { id: WindowId(3), at_ms: 1_500 });
    b.close();
    assert!(b.pins.is_empty(), "{:?}", b.pins);
}

#[test]
fn a_pinned_window_aimed_away_from_sticky_owes_one_unpin_at_the_close() {
    // A pinned window has no tile to lift, so the pin is observed while the window is in hand.
    let mut b = Bench::seeded();
    b.open();
    b.pick_up(3);
    press(&mut b, MouseButton::Middle);
    press(&mut b, MouseButton::Middle);
    let mut a = attrs(3);
    a.ex_style |= niriwin::model::attrs::WS_EX_TOPMOST;
    b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(1800.0, 100.0, 800.0, 600.0), minimized: false, monitor: MON, at_ms: 1_060 });
    assert!(b.layout.overview_carrying(), "still in hand");
    let row = b.rows().into_iter().find(|r| r.workspace == 0).expect("the row");
    b.drop_at(at_fraction(0.4, 0.3)(&row));
    assert!(b.pins.is_empty(), "nothing real changes while overview is up");
    b.close();
    assert_eq!(b.pins, [(3, false)]);
}

#[test]
fn a_column_in_hand_ignores_the_middle_press() {
    let mut b = Bench::seeded();
    b.open();
    b.pick_up_plate(3);
    press(&mut b, MouseButton::Middle);
    assert!(b.layout.overview_carrying(), "still in hand");
    b.close();
    assert!(b.pins.is_empty());
}

#[test]
fn with_nothing_in_hand_middle_still_pans_the_overview() {
    let mut b = Bench::seeded();
    b.open();
    let at = (500.0, 300.0);
    let before = b.layout.overview_rows()[0].rect.y;
    for (phase, y, ms) in [(PointerPhase::Down, at.1, 1_000), (PointerPhase::Moved, at.1 - 100.0, 1_020), (PointerPhase::Up, at.1 - 100.0, 1_030)] {
        b.feed(DomainEvent::OverviewPan { button: MouseButton::Middle, phase, at: (at.0, y), at_ms: ms });
    }
    assert_ne!(b.layout.overview_rows()[0].rect.y, before, "the canvas scrolled");
}

// ---------------------------------------------------------------- one-scene-2/10: the review's behaviour fixes

#[test]
fn a_press_before_the_lift_sets_the_target_and_the_lift_starts_with_it() {
    let mut b = Bench::seeded();
    b.open();
    let at = centre(tile(&b.rows(), 3));
    b.overlay(PointerPhase::Down, at, 1_000);
    press(&mut b, MouseButton::Middle);
    assert!(!b.layout.overview_carrying(), "pressed, not lifted yet");
    b.overlay(PointerPhase::Moved, (at.0 + LIFT, at.1 + 1.0), 1_010);
    assert!(b.layout.overview_carrying(), "lifted");
    b.drop_at(at_fraction(0.4, 0.3)(&home(&b)));
    b.close();
    assert_eq!(b.pins, [(3, true)], "the middle press before the lift aimed the drop at sticky");
}

#[test]
fn a_float_dropped_in_the_band_outside_the_scaled_copy_lands_on_its_monitor() {
    let (mut b, row, drop) = float_dropped("[layout]\noverview-zoom = 50\n", (0.5, 0.5), 0, |r| (r.rect.x + 5.0, centre(r.rect).1));
    assert!(row.rect.x < row.view.x, "the drop is in the band left of the copy: {:?} {:?}", row.rect, row.view);
    b.close();
    let r = b.rect(3);
    assert!(r.x + 0.5 * r.w >= WORK.x && r.x + 0.5 * r.w <= WORK.right(), "held by its grip inside the work area: {r:?} (drop {drop:?})");
}

// ---------------------------------------------------------------- one-scene stage 4, the review's findings

const FLOAT_RULE: &str = "[[window-rule]]
floating = true
match = { class-equals = \"Flt\" }
";

/// [`Bench::seeded_with`] the float rule and window 4, a float over the first column's middle.
fn seeded_with_a_float() -> Bench {
    let mut b = Bench::seeded_with(FLOAT_RULE);
    b.feed(DomainEvent::WindowObserved { attrs: attrs(4), frame: Rect::new(200.0, 200.0, 600.0, 400.0), minimized: false, monitor: MON, at_ms: 50 });
    b
}

#[test]
fn a_strip_window_flipped_to_the_layer_keeps_its_insert_hint() {
    let (mut b, col) = carrying_3_over_column_1(0.5);
    let before = b.marker();
    b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_060 });
    assert!(b.layout.overview_carrying());
    b.move_to((col.x + col.w * 0.5, centre(col).1 + 1.0), 1_070);
    assert_eq!(b.hint, Some(before), "the hint a strip window had before this stage");
}

#[test]
fn a_strip_window_flipped_to_the_layer_and_dropped_is_a_float_tile_at_the_floating_size() {
    let (b, row, _) = float_dropped("", (0.5, 0.5), 0, at_fraction(0.3, 0.6));
    let z = row.view.h / WORK.h;
    let t = home(&b).floats.iter().find(|t| t.id == WindowId(3)).expect("window 3 in the picture as a float tile").rect;
    assert!(near(t.w, 1280.0 * z) && near(t.h, 800.0 * z), "at the configured floating size: {t:?}");
}

#[test]
fn a_float_tile_under_the_pointer_changes_neither_the_hint_nor_the_drop() {
    for by_plate in [false, true] {
        let run = |float: bool| {
            let mut b = if float { seeded_with_a_float() } else { Bench::seeded_with(FLOAT_RULE) };
            b.open();
            let (pick, col) = (centre(tile(&b.rows(), 3)), home(&b).columns[0].rect);
            let over = if float { home(&b).floats[0].rect } else { Rect::new(col.x, col.y, col.w, col.h) };
            let at = (col.x + col.w * 0.5, centre(over).1);
            assert!(!float || (over.holds(at) && !over.holds(pick)), "the float stands over the aim and not the pick: {over:?}");
            if by_plate { b.pick_up_plate(3) } else { b.lift(pick) }
            b.move_to(at, 1_050);
            let hint = b.marker();
            b.drop_at(at);
            b.close();
            (hint, b.rect(3), b.rect(1))
        };
        assert_eq!(run(true), run(false), "by plate: {by_plate}");
    }
}
