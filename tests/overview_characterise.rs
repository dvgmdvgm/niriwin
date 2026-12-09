//! Overview's picture, characterised: **what the layout publishes today**, pinned before
//! the one-scene refactor (`.scratch/one-scene/spec.md`, ticket 02). Test code only; every
//! expected value is what `main` does now.
//!
//! Two questions, both through the layout seam (events in; the published standing pictures,
//! cameras and rows out):
//!
//! * the **rows** at several cameras (zoom 1, the default canvas zoom, the lowest zoom, a
//!   shifted canvas, a panned row, a column in hand);
//! * the **zoom-1 coincidence**: the tile overview draws at zoom 1 on the shown row
//!   against the rectangle the strip placed the same window at. Where they disagree the
//!   test records both numbers and names the disagreement in a `DISAGREES:` comment.
//!
//! A camera other than the layout's own is the published camera with one field changed:
//! the zoom the layout will not publish (it closes overview at 0.9) is the one such case.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, DomainEvent, MonitorDesc, OverlayEvent, OverlaySurface, PointerPhase,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{WIN, VK_OEM_COMMA, VK_RIGHT, VK_W};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::overview::{self, Camera, Row, Standing};

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const BOUNDS: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
/// 1200x900 with a 40 px taskbar below: the layout area is not the overview canvas.
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
/// `Win+Right`, then `Win+,`: the next window steps in under the focused one.
const STEP: Chord = Chord { vk: VK_RIGHT, modifiers: WIN };
const SEND_LEFT: Chord = Chord { vk: VK_OEM_COMMA, modifiers: WIN };
const TABBED: Chord = Chord { vk: VK_W, modifiers: WIN };
/// No gap, no margin, no tab band: the plain arithmetic, a third of 1200 a column.
const PLAIN: &str = "[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 0\n";

fn attrs(id: u64) -> WindowAttrs {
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
        identity: Default::default(),
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    clock: u64,
}

impl Bench {
    fn new(config: &str) -> Bench {
        Bench::on(config, vec![desc(MON, BOUNDS, WORK, 1.0, true)], BOUNDS)
    }

    fn on(config: &str, monitors: Vec<MonitorDesc>, desktop: Rect) -> Bench {
        let mut b = Bench { layout: Layout::new(64), placed: BTreeMap::new(), clock: 1_000 };
        b.layout.configure(&Config::parse(config), &[]);
        b.feed(DomainEvent::Topology { monitors, desktop, at_ms: 0 });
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

    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    /// `n` windows born left to right on `MON`, the first focused.
    fn windows(&mut self, n: u64) -> &mut Bench {
        for i in 1..=n {
            self.born(i, MON, i as f64 * 10.0, false);
        }
        let at_ms = self.tick();
        self.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms });
        self
    }

    fn born(&mut self, id: u64, monitor: MonitorId, x: f64, minimized: bool) {
        let at_ms = self.tick();
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 300.0, 300.0),
            minimized,
            monitor,
            at_ms,
        });
    }

    fn key(&mut self, chord: Chord) {
        let at_ms = self.tick();
        self.feed(DomainEvent::Key { chord, at_ms });
    }

    fn focus(&mut self, id: u64, monitor: MonitorId) {
        let at_ms = self.tick();
        self.feed(DomainEvent::FocusObserved { id: WindowId(id), monitor, has_owner: false, at_ms });
    }

    /// The window comes back at `frame` instead of where it was put: a refusal, whose
    /// width or height becomes the window's floor.
    fn lands_at(&mut self, id: u64, frame: Rect) {
        let at_ms = self.tick();
        self.feed(DomainEvent::WindowMoved { id: WindowId(id), frame, at_ms });
    }

    fn asked(&self, id: u64) -> Rect {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r,
            t => panic!("window {id} is parked: {t:?}"),
        }
    }

    /// Where the strip put each window that is on the desktop.
    fn strip(&self) -> Vec<(u64, Rect)> {
        self.placed
            .iter()
            .filter_map(|(id, t)| match t {
                Target::MoveAndSize(r) => Some((id.0, *r)),
                Target::MoveOnly { .. } => None,
            })
            .collect()
    }

    fn standing(&self, monitor: MonitorId) -> (Standing, Camera) {
        self.layout
            .overview_standing_pictures()
            .into_iter()
            .find(|(s, _)| s.monitor == monitor)
            .expect("a standing picture per monitor")
    }

    /// The shown row at camera zoom 1: the one camera the layout never publishes.
    fn zoom_one(&self, monitor: MonitorId) -> Row {
        let (standing, camera) = self.standing(monitor);
        let camera = Camera { zoom: 1.0, ..camera };
        let shown = camera.shown;
        standing.rows(&camera).remove(shown)
    }

    /// `(id, strip rect, overview tile at zoom 1)` for every window on the desktop that
    /// the shown row draws.
    fn coincidence(&self) -> Vec<(u64, Rect, Rect)> {
        let row = self.zoom_one(MON);
        let tiles: Vec<_> = row.columns.iter().flat_map(|c| c.tiles.iter()).collect();
        self.strip()
            .into_iter()
            .filter_map(|(id, rect)| {
                tiles.iter().find(|t| t.id == WindowId(id)).map(|t| (id, rect, t.rect))
            })
            .collect()
    }
}

fn desc(id: MonitorId, bounds: Rect, work: Rect, scale: f64, primary: bool) -> MonitorDesc {
    MonitorDesc { id, bounds, work_area: work, scale, primary, key: None }
}

fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect::new(x, y, w, h)
}

/// Every tile of a row set, `(workspace, id)` to its rectangle.
fn tiles(rows: &[Row]) -> BTreeMap<(usize, u64), Rect> {
    let mut out = BTreeMap::new();
    for row in rows {
        for t in row.columns.iter().flat_map(|c| c.tiles.iter()) {
            out.insert((row.workspace, t.id.0), t.rect);
        }
    }
    out
}

/// The coincidence of one layout, asserted tile by tile: `(id, strip, overview)`.
#[track_caller]
fn assert_coincidence(b: &Bench, expected: &[(u64, Rect, Rect)]) {
    let got = b.coincidence();
    assert_eq!(got, expected, "got: {:#?}", brief(&got));
}

/// One line per window: `id strip(x y w h) tile(x y w h)`.
fn brief(got: &[(u64, Rect, Rect)]) -> Vec<String> {
    let q = |r: Rect| format!("({} {} {} {})", r.x, r.y, r.w, r.h);
    got.iter().map(|(id, s, t)| format!("{id} strip{} tile{}", q(*s), q(*t))).collect()
}

// ---------------------------------------------------------------- the rows' own shape

#[test]
fn the_picture_is_ten_rows_to_a_monitor_at_the_published_camera() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    let rows = b.layout.overview_rows();
    assert_eq!(rows.len(), 10);
    let (standing, camera) = b.standing(MON);
    assert_eq!(rows, standing.rows(&camera), "overview_rows is the standing picture through the camera");
    assert_eq!(camera.zoom, overview::ZOOM, "the default canvas zoom, with no overview open");
}

#[test]
fn the_default_zoom_rows_pin_the_tiles_of_three_plain_columns() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    let rows = b.layout.overview_rows();
    let (standing, _) = b.standing(MON);
    // The canvas is the work area (spec: overview bounds come from the work area of all edges); the copy is half of it, centred, the plate above.
    assert_eq!(standing.work, r(0.0, 0.0, 1200.0, 900.0));
    let shown = &rows[0];
    assert_eq!(shown.view, r(300.0, 225.0, 600.0, 450.0));
    // The layout area is the canvas, so the tiles' tops sit on the copy's.
    assert_eq!(tiles(&rows)[&(0, 1)], r(300.0, 225.0, 200.0, 450.0));
    assert_eq!(tiles(&rows)[&(0, 2)], r(500.0, 225.0, 200.0, 450.0));
    assert_eq!(tiles(&rows)[&(0, 3)], r(700.0, 225.0, 200.0, 450.0));
    assert_eq!(shown.columns[0].plate, r(300.0, 225.0 - overview::PLATE_H, 200.0, overview::PLATE_H));
    assert!(rows[1..].iter().all(|row| row.columns.is_empty()));
}

#[test]
fn the_lowest_zoom_puts_every_workspace_on_the_screen() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    let (standing, camera) = b.standing(MON);
    let low = overview::zoom_min(standing.work.h);
    let rows = standing.rows(&Camera { zoom: low, ..camera });
    assert!(rows.iter().all(|row| row.rect.h > 0.0), "all ten rows hold a pointer");
    let first = &rows[0];
    assert!((first.view.h - standing.work.h * low).abs() < 1e-9);
    assert!((first.view.w - standing.work.w * low).abs() < 1e-9);
    // A tile is its strip place times the zoom: the first column starts at the row's left.
    assert!((tiles(&rows)[&(0, 1)].x - first.view.x).abs() < 1e-9);
}

#[test]
fn a_shifted_canvas_carries_every_row_by_whole_steps() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    let (standing, camera) = b.standing(MON);
    let at_rest = standing.rows(&camera);
    let shifted = standing.rows(&Camera { shift: 1.0, ..camera.clone() });
    // One workspace of shift = the row below stands where the shown one did.
    assert_eq!(shifted[1].view, at_rest[0].view);
    assert_eq!(shifted[0].view.y, at_rest[0].view.y - (at_rest[1].view.y - at_rest[0].view.y));
    // Columns ride with their row.
    assert_eq!(shifted[0].columns[0].rect.x, at_rest[0].columns[0].rect.x);
}

#[test]
fn a_panned_row_slides_its_columns_and_no_other_row() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    let (standing, camera) = b.standing(MON);
    let at_rest = standing.rows(&camera);
    let panned = standing.rows(&Camera { pan: Some((0, 40.0)), ..camera });
    assert_eq!(panned[0].pan, 40.0);
    for (a, b) in panned[0].columns.iter().zip(&at_rest[0].columns) {
        assert_eq!(a.rect.x, b.rect.x - 40.0);
        assert_eq!(a.tiles[0].rect.x, b.tiles[0].rect.x - 40.0);
    }
    assert_eq!(panned[1], at_rest[1]);
}

#[test]
fn a_scrolled_strip_keeps_its_own_offset_in_the_picture() {
    let mut b = Bench::new(PLAIN);
    b.windows(5);
    b.focus(5, MON);
    let (standing, camera) = b.standing(MON);
    let off = camera.offsets[0];
    assert!(off > 0.0, "focusing the fifth column scrolled the strip");
    let rows = standing.rows(&camera);
    let first = &rows[0];
    // Column 1 stands at strip x 0, so it is drawn `offset * zoom` left of the copy's edge.
    assert_eq!(first.columns[0].rect.x, first.view.x - off * camera.zoom);
}

#[test]
fn a_column_in_hand_in_overview_leaves_no_hole_in_the_published_rows() {
    // The spec's "hole" is an input of the standing picture (`strip_columns`' `hole`), but no
    // path of the layout opens one today: lifting a column by its plate takes it out of the
    // strip and the rows simply close over it. Recorded, so stage 2 edits this on purpose.
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    for id in 1..=3 {
        let f = b.asked(id);
        b.lands_at(id, f);
    }
    let before = b.layout.overview_rows();
    let at_ms = b.tick();
    b.layout.toggle_overview(at_ms);
    let rows = b.layout.overview_rows();
    let plate = rows[0].columns[1].plate;
    let at = (plate.x + plate.w / 2.0, plate.y + plate.h / 2.0);
    let ptr = |phase, at| DomainEvent::Overlay {
        event: OverlayEvent { surface: OverlaySurface::Overview, phase, at },
        at_ms: 0,
    };
    b.feed(ptr(PointerPhase::Down, at));
    b.feed(ptr(PointerPhase::Moved, (at.0 + niriwin::model::layout::LIFT_PX + 1.0, at.1 + 1.0)));
    let held = b.layout.overview_rows();
    let xs = |rows: &[Row]| rows[0].columns.iter().map(|c| (c.rect.x, c.rect.w)).collect::<Vec<_>>();
    assert_eq!(xs(&before), [(300.0, 200.0), (500.0, 200.0), (700.0, 200.0)]);
    assert_eq!(xs(&rows), xs(&before), "opening overview moves nothing");
    // The held column is gone from its row and the third closed over its place: no hole.
    assert_eq!(xs(&held), [(300.0, 200.0), (500.0, 200.0)]);
}

// ------------------------------------------------------- the zoom-1 coincidence, by layout

#[test]
fn zoom1_three_plain_columns_coincide_with_the_strip() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    assert_coincidence(
        &b,
        &[
            (1, r(0.0, 0.0, 400.0, 900.0), r(0.0, 0.0, 400.0, 900.0)),
            (2, r(400.0, 0.0, 400.0, 900.0), r(400.0, 0.0, 400.0, 900.0)),
            (3, r(800.0, 0.0, 400.0, 900.0), r(800.0, 0.0, 400.0, 900.0)),
        ],
    );
}

#[test]
fn zoom1_gaps_and_margins_space_the_miniatures_as_the_real_windows() {
    let mut b = Bench::new("[layout]\ngap = 10\nmargin = 20\n[appearance]\ntab-strip = 0\n");
    b.windows(2);
    let got = b.coincidence();
    assert_eq!(got.len(), 2, "{got:#?}");
    for (id, strip, tile) in got {
        assert_eq!(strip, tile, "window {id}");
    }
}

#[test]
fn zoom1_a_lone_column_fills_the_view_in_both() {
    let mut b = Bench::new(&format!("[window]
full-width-when-alone = true
{PLAIN}"));
    b.windows(1);
    assert_coincidence(&b, &[(1, r(0.0, 0.0, 1200.0, 900.0), r(0.0, 0.0, 1200.0, 900.0))]);
}

#[test]
fn zoom1_a_column_scrolled_partly_off_screen_stands_where_it_does_on_the_desktop() {
    let mut b = Bench::new(PLAIN);
    b.windows(5);
    b.focus(5, MON);
    let got = b.coincidence();
    assert!(!got.is_empty());
    assert!(b.layout.overview_standing_pictures()[0].1.offsets[0] > 0.0);
    for (id, strip, tile) in got {
        assert_eq!(strip, tile, "window {id}");
    }
}

#[test]
fn zoom1_a_stack_of_auto_heights_coincides() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    b.focus(1, MON);
    b.key(STEP);
    b.key(SEND_LEFT);
    b.key(STEP);
    b.key(SEND_LEFT);
    let got = b.coincidence();
    assert_eq!(got.len(), 3);
    for (id, strip, tile) in got {
        assert_eq!(strip, tile, "window {id}");
    }
}

#[test]
fn zoom1_a_minimized_window_keeps_its_slot_and_has_no_strip_rectangle() {
    let mut b = Bench::new(PLAIN);
    b.born(1, MON, 10.0, false);
    b.born(2, MON, 20.0, true);
    b.born(3, MON, 30.0, false);
    let row = b.zoom_one(MON);
    let ids: Vec<u64> = row.columns.iter().flat_map(|c| c.tiles.iter()).map(|t| t.id.0).collect();
    assert!(ids.contains(&2), "overview draws the minimized window's slot: {ids:?}");
    assert!(b.strip().iter().all(|(id, _)| *id != 2), "the strip places no rectangle for it");
}

#[test]
fn zoom1_a_tabbed_column_sits_under_the_same_band() {
    let mut b = Bench::new("[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 30\n");
    b.windows(3);
    b.focus(1, MON);
    b.key(STEP);
    b.key(SEND_LEFT);
    b.key(STEP);
    b.key(SEND_LEFT);
    b.key(TABBED);
    let got = b.coincidence();
    assert_eq!(got.len(), 1, "one tab is on the desktop: {got:#?}");
    let (_, strip, tile) = got[0];
    assert_eq!(strip.y, 30.0, "the band comes out of the column's top");
    assert_eq!(tile, strip);
}

#[test]
fn zoom1_a_column_of_one_tab_pays_no_band() {
    let mut b = Bench::new("[layout]\ngap = 0\nmargin = 0\n[appearance]\ntab-strip = 30\n");
    b.windows(2);
    b.key(TABBED);
    for (id, strip, tile) in b.coincidence() {
        assert_eq!(strip.y, 0.0, "window {id}");
        assert_eq!(strip, tile, "window {id}");
    }
}

#[test]
fn zoom1_an_over_tall_column_is_where_the_strip_puts_it() {
    // Three windows in a column, the third refusing to be shorter than 700: the stack is
    // taller than the area and the strip scrolls it by a vertical offset.
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    b.focus(1, MON);
    b.key(STEP);
    b.key(SEND_LEFT);
    b.key(STEP);
    b.key(SEND_LEFT);
    b.focus(3, MON);
    let f = b.asked(3);
    b.lands_at(3, r(f.x, f.y, f.w, 700.0));
    let got = b.coincidence();
    // Resolved by ticket 05: the picture carries the strip's own answer, the column laid up by
    // its vertical offset and each window at the share it is asked for (it was tile 300/600 700).
    assert_eq!(
        brief(&got),
        ["2 strip(0 -100 400 300) tile(0 -100 400 300)", "3 strip(0 200 400 300) tile(0 200 400 300)"]
    );
}

#[test]
fn zoom1_request_against_actual_width_on_a_column_that_landed_wider() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    let f = b.asked(2);
    b.lands_at(2, r(f.x, f.y, 600.0, f.h));
    let got = b.coincidence();
    // DISAGREES: the strip asks the wide column's windows for the assigned width (400); the
    // picture draws the column at the width its widest window landed at (600).
    assert_eq!(
        brief(&got),
        [
            "1 strip(0 0 400 900) tile(0 0 400 900)",
            "2 strip(400 0 400 900) tile(400 0 600 900)",
            "3 strip(1000 0 400 900) tile(1000 0 400 900)"
        ]
    );
}

#[test]
fn zoom1_an_equalised_column_is_asked_for_its_actual_width() {
    let mut b = Bench::new(PLAIN);
    b.windows(3);
    b.focus(1, MON);
    b.key(STEP);
    b.key(SEND_LEFT);
    let f = b.asked(2);
    b.lands_at(2, r(f.x, f.y, 600.0, f.h));
    let got = b.coincidence();
    // Window 1 is equalised up to the column's width, as the picture draws it. DISAGREES: window 2
    // landed wider than asked, so it is not equalised and the strip keeps asking for 400.
    assert_eq!(
        brief(&got),
        [
            "1 strip(0 0 600 450) tile(0 0 600 450)",
            "2 strip(0 450 400 450) tile(0 450 600 450)",
            "3 strip(600 0 400 900) tile(600 0 400 900)"
        ]
    );
}

#[test]
fn zoom1_a_mixed_dpi_seam_clips_the_strip_and_not_the_picture() {
    let right = r(1200.0, 0.0, 1200.0, 900.0);
    let mut b = Bench::on(
        &format!("[window]
default-width = \"0.45\"
{PLAIN}"),
        vec![desc(MON, BOUNDS, WORK, 1.0, true), desc(MON2, right, right, 1.5, false)],
        r(0.0, 0.0, 2400.0, 940.0),
    );
    b.windows(3);
    let got = b.coincidence();
    // DISAGREES: the strip clips the window across a seam to a different scale to the layout
    // area's edge (540 wide to 120); the picture draws it whole.
    assert_eq!(
        brief(&got),
        [
            "1 strip(0 0 540 900) tile(0 0 540 900)",
            "2 strip(540 0 540 900) tile(540 0 540 900)",
            "3 strip(1080 0 120 900) tile(1080 0 540 900)"
        ]
    );
}

#[test]
fn zoom1_two_monitors_keep_their_own_rows() {
    let right = r(1200.0, 0.0, 800.0, 900.0);
    let mut b = Bench::on(
        PLAIN,
        vec![desc(MON, BOUNDS, WORK, 1.0, true), desc(MON2, right, right, 1.0, false)],
        r(0.0, 0.0, 2000.0, 940.0),
    );
    b.windows(2);
    b.born(10, MON2, 1300.0, false);
    let rows = b.layout.overview_rows();
    assert_eq!(rows.len(), 20);
    assert_eq!(rows.iter().filter(|r| r.monitor == MON).count(), 10);
    let second = b.zoom_one(MON2);
    let tile = second.columns[0].tiles[0].rect;
    assert_eq!(tile.x, 1200.0, "the second monitor's strip starts at its own left edge");
    assert_eq!(b.asked(10).x, 1200.0);
    assert_eq!(tile.w, b.asked(10).w);
}
