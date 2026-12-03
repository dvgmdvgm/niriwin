//! Overview's picture as a pure function: niri's zoomed-out canvas
//! (`.scratch/niri-overview/spec.md`). Every workspace is the screen at the canvas zoom,
//! the shown one centred, the rest above and below; a strip keeps its own scroll.

use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::overview::{self, Canvas, Row, StripColumn, PLATE_H};

const MON: MonitorId = MonitorId(1);
const WORK: Rect = Rect::new(0.0, 0.0, 2000.0, 1000.0);

fn col(id: u64, x: f64, w: f64) -> StripColumn {
    StripColumn {
        x,
        w,
        windows: vec![(WindowId(id), 0.0, WORK.h)],
        tabs: 0,
        head: Some(WindowId(id)),
        name: None,
    }
}

fn picture(spaces: &[Vec<StripColumn>], zoom: f64, shown: usize, offsets: &[f64]) -> Vec<Row> {
    overview::picture(MON, WORK, spaces, Canvas { zoom, shown, shift: 0.0, offsets }, None, None)
}

fn tile(rows: &[Row], id: u64) -> Rect {
    rows.iter()
        .flat_map(|r| r.columns.iter())
        .flat_map(|c| c.tiles.iter())
        .find(|t| t.id == WindowId(id))
        .map(|t| t.rect)
        .expect("a tile")
}

#[test]
fn the_shown_workspace_is_the_screen_scaled_about_its_centre() {
    let rows = picture(&[vec![col(1, 0.0, 1000.0), col(2, 1000.0, 1000.0)]], 0.5, 0, &[0.0]);
    assert_eq!(rows[0].view, Rect::new(500.0, 250.0, 1000.0, 500.0));
    assert_eq!(tile(&rows, 1), Rect::new(500.0, 250.0, 500.0, 500.0));
    assert_eq!(tile(&rows, 2), Rect::new(1000.0, 250.0, 500.0, 500.0));
    // The plate stands above the copy and is not scaled with it (ADR 0002).
    assert_eq!(rows[0].columns[0].plate, Rect::new(500.0, 250.0 - PLATE_H, 500.0, PLATE_H));
}

#[test]
fn a_window_keeps_its_place_on_screen_times_the_zoom() {
    // Scrolled 600: the column at strip x 1000 stands 400 from the screen's left edge.
    let rows = picture(&[vec![col(1, 1000.0, 800.0)]], 0.5, 0, &[600.0]);
    assert_eq!(tile(&rows, 1).x, 500.0 + 400.0 * 0.5);
}

#[test]
fn a_column_past_the_screens_edge_shows_beside_the_workspace() {
    let rows = picture(&[vec![col(1, 2500.0, 500.0)]], 0.5, 0, &[0.0]);
    assert!(tile(&rows, 1).x >= rows[0].view.right());
    assert!(tile(&rows, 1).right() <= WORK.right());
}

#[test]
fn the_other_workspaces_stand_above_and_below_a_tenth_apart() {
    let rows = picture(&[vec![], vec![], vec![]], 0.5, 1, &[]);
    let gap = WORK.h * 0.1 * 0.5;
    assert_eq!(rows[1].view.y, 250.0);
    assert_eq!(rows[0].view.bottom(), 250.0 - PLATE_H - gap);
    assert_eq!(rows[2].view.y, rows[1].view.bottom() + gap + PLATE_H);
    assert!(rows.iter().all(|r| r.view.w == 1000.0 && r.view.h == 500.0));
}

#[test]
fn every_workspace_is_a_row_but_one_off_the_screen_cannot_be_pointed_at() {
    let spaces = vec![Vec::new(); 10];
    let rows = picture(&spaces, 0.5, 0, &[]);
    assert_eq!(rows.len(), 10);
    assert_eq!(rows[9].rect.h, 0.0);
    for y in 0..1000 {
        let hit = overview::row_at(&rows, (1000.0, y as f64));
        assert!(hit.map_or(true, |(_, ws)| ws <= 2), "y {y} named {hit:?}");
    }
}

#[test]
fn a_row_above_the_screen_does_not_answer_for_the_monitor_above() {
    let rows = picture(&[vec![], vec![]], 0.5, 1, &[]);
    assert!(rows[0].view.y < WORK.y);
    assert_eq!(overview::row_at(&rows, (1000.0, -300.0)), None);
}

#[test]
fn zooming_out_brings_more_workspaces_onto_the_screen() {
    let spaces = vec![Vec::new(); 10];
    let on_screen = |zoom| picture(&spaces, zoom, 4, &[]).iter().filter(|r| r.rect.h > 0.0).count();
    assert_eq!(on_screen(0.5), 3);
    assert!(on_screen(0.1) >= 8, "{}", on_screen(0.1));
}

#[test]
fn a_drag_pan_scrolls_one_row_on_top_of_its_own_scroll() {
    let spaces = [vec![col(1, 0.0, 1000.0)], vec![col(2, 0.0, 1000.0)]];
    let rows = overview::picture(
        MON,
        WORK,
        &spaces,
        Canvas { zoom: 0.5, shown: 0, shift: 0.0, offsets: &[0.0, 0.0] },
        Some((1, 40.0)),
        None,
    );
    assert_eq!(tile(&rows, 1).x, 500.0);
    assert_eq!(tile(&rows, 2).x, 460.0);
}

/// Audit 2026-11 (F-OVR-6): a camera move whose end changes mid-flight (a zoom or scroll
/// arriving while overview is still coming out) goes on from where it stands. Swapping the
/// end alone made the camera jump to the new line at the old progress.
#[test]
fn retargeting_a_camera_move_mid_flight_does_not_jump() {
    use niriwin::model::overview::{Camera, CameraMove};
    let cam = |zoom: f64, shown: usize, shift: f64, off: f64| Camera { zoom, shown, shift, offsets: vec![off, 0.0], pan: None, selected: None };
    let mut m = CameraMove::new(cam(1.0, 0, 0.0, 0.0), cam(0.25, 0, 0.0, 300.0), 0.0, 1.0, Some(niriwin::model::spring::tuning(1.0, 0.0)));
    for _ in 0..8 {
        m.step(1.0 / 120.0);
    }
    let before = m.camera();
    m.retarget_end(cam(0.4, 1, 0.5, 900.0));
    let after = m.camera();
    assert!((before.zoom - after.zoom).abs() < 1e-6, "zoom jumped {} -> {}", before.zoom, after.zoom);
    assert!((before.offsets[0] - after.offsets[0]).abs() < 1e-6, "scroll jumped {:?} -> {:?}", before.offsets, after.offsets);
    assert!(((before.shown as f64 + before.shift) - (after.shown as f64 + after.shift)).abs() < 1e-6, "canvas jumped");
    while !m.settled() {
        m.step(1.0 / 120.0);
    }
    assert_eq!(m.camera().zoom, 0.4, "and it still ends on the new camera");
}
