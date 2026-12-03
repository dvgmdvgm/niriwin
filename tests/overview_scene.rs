//! One-scene stage 6, ticket 01: what overview shows of each workspace, as the pure
//! `overview_scene::scene` of the published rows (`Standing::rows` at a camera).
//! Asserted in the glossary's words: z-order, local = screen - origin, spine step, cut, plates,
//! tags, frames, hidden tiles, a second monitor, zoom 1.

use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::overview::{Camera, Row, Standing, StripColumn};
use niriwin::shell::overview_scene::{scene, SPINE_H};

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const WORK: Rect = Rect::new(100.0, 50.0, 1200.0, 900.0);
const ORIGIN: (i32, i32) = (100, 40);
const WIDTH: i32 = 1200;

fn col(x: f64, ids: &[u64], tabs: usize, name: Option<&str>) -> StripColumn {
    let h = 900.0 / ids.len() as f64;
    StripColumn {
        x,
        w: 400.0,
        windows: ids.iter().enumerate().map(|(i, id)| (WindowId(*id), i as f64 * h, h)).collect(),
        tabs,
        head: ids.first().map(|i| WindowId(*i)),
        name: name.map(String::from),
    }
}

fn standing(monitor: MonitorId, spaces: Vec<Vec<StripColumn>>, floats: Vec<Vec<(WindowId, Rect)>>) -> Standing {
    let n = spaces.len();
    Standing { monitor, work: WORK, spaces, names: vec![None; n], floats, hidden: Vec::new() }
}

fn camera(zoom: f64, n: usize, selected: Option<(usize, Option<usize>)>) -> Camera {
    Camera { zoom, shown: 0, shift: 0.0, offsets: vec![0.0; n], pan: None, selected }
}

fn rows(s: &Standing, c: &Camera) -> Vec<Row> {
    s.rows(c)
}

fn ids(sc: &niriwin::shell::overview_scene::Scene) -> Vec<(u64, bool)> {
    sc.tiles.iter().map(|t| (t.id.0, t.float)).collect()
}

fn local(r: Rect) -> (i32, i32, i32, i32) {
    (r.x as i32 - ORIGIN.0, r.y as i32 - ORIGIN.1, r.right() as i32 - ORIGIN.0, r.bottom() as i32 - ORIGIN.1)
}

fn tup(r: windows::Win32::Foundation::RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

#[test]
fn column_tiles_come_first_then_the_floats_and_each_rect_is_screen_minus_origin() {
    let f = (WindowId(9), Rect::new(300.0, 200.0, 200.0, 150.0));
    let s = standing(MON, vec![vec![col(0.0, &[1], 0, None), col(400.0, &[2, 3], 0, None)]], vec![vec![f]]);
    let rs = rows(&s, &camera(0.5, 1, None));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    assert_eq!(ids(&sc), vec![(1, false), (2, false), (3, false), (9, true)]);
    let want: Vec<_> = rs[0].columns.iter().flat_map(|c| c.tiles.iter()).chain(rs[0].floats.iter()).collect();
    for (t, w) in sc.tiles.iter().zip(want) {
        assert_eq!(tup(t.rect), local(w.rect), "tile {}", t.id.0);
        assert_eq!(t.step, 0);
    }
    assert_eq!(sc.rows.len(), 1);
    assert_eq!(tup(sc.rows[0].1), local(rs[0].view));
}

#[test]
fn a_tabbed_column_steps_its_tile_down_and_has_one_spine_per_tab_riding_its_lead() {
    let s = standing(MON, vec![vec![col(0.0, &[1], 3, None), col(400.0, &[2], 0, None)]], vec![vec![]]);
    let rs = rows(&s, &camera(0.5, 1, None));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    assert_eq!(sc.tiles.iter().map(|t| t.step).collect::<Vec<_>>(), vec![SPINE_H, 0]);
    assert_eq!(sc.spines.len(), 3);
    let cell = &rs[0].columns[0];
    let lead = Some((WindowId(1), (cell.tiles[0].rect.y - cell.plate.y) as i32));
    let (l, t, r, _) = local(cell.rect);
    for (i, sp) in sc.spines.iter().enumerate() {
        assert_eq!((sp.i, sp.n, sp.lead), (i as i32, 3, lead));
        assert_eq!(sp.rect.top, t + 1);
        assert_eq!(sp.rect.bottom, t + SPINE_H);
        assert_eq!(sp.rect.left, l + i as i32 * (r - l) / 3 + 1);
        assert_eq!(sp.rect.right, l + (i as i32 + 1) * (r - l) / 3 - 1);
    }
    assert!(sc.spines.iter().all(|sp| sp.lead == lead) && sc.plates[1].lead.is_some());
}

#[test]
fn a_float_off_its_view_is_cut_to_shown_and_one_inside_is_not() {
    let off = (WindowId(8), Rect::new(1100.0, 200.0, 300.0, 150.0));
    let inside = (WindowId(9), Rect::new(300.0, 200.0, 200.0, 150.0));
    let s = standing(MON, vec![vec![col(0.0, &[1], 0, None)]], vec![vec![off, inside]]);
    let rs = rows(&s, &camera(0.5, 1, None));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    let (a, b) = (&sc.tiles[1], &sc.tiles[2]);
    assert_eq!((a.id.0, b.id.0), (8, 9));
    assert_eq!(a.cut, Some(rs[0].floats[0].shown()));
    assert!(a.cut.unwrap().w < 1.0);
    assert_eq!(b.cut, None);
    assert!(a.float && b.float);
}

#[test]
fn plates_carry_rectangle_lead_offset_and_the_ids_to_name_them() {
    let s = standing(MON, vec![vec![col(0.0, &[1, 2], 0, Some("mail")), col(400.0, &[3], 0, None)]], vec![vec![]]);
    let rs = rows(&s, &camera(0.5, 1, None));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    assert_eq!(sc.plates.len(), 2);
    for (p, c) in sc.plates.iter().zip(&rs[0].columns) {
        assert_eq!(tup(p.rect), local(c.plate));
        assert_eq!(p.lead, Some((c.tiles[0].id, (c.tiles[0].rect.y - c.plate.y) as i32)));
        assert_eq!((p.head, p.name.clone()), (c.head, c.name.clone()));
    }
    assert_eq!((sc.plates[0].head, sc.plates[0].name.as_deref()), (Some(WindowId(1)), Some("mail")));
    assert_eq!((sc.plates[1].head, sc.plates[1].name.as_deref()), (Some(WindowId(3)), None));
}

#[test]
fn tags_read_number_name_and_scale_of_view_over_surface() {
    let mut s = standing(MON, vec![vec![col(0.0, &[1], 0, None)], vec![]], vec![vec![], vec![]]);
    s.names[1] = Some("chat".into());
    let rs = rows(&s, &camera(0.5, 2, None));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    assert_eq!(sc.tags.len(), 2);
    assert_eq!(sc.tags[0].0, "1");
    assert_eq!(sc.tags[1].0, "2 \u{00B7} chat");
    for (t, r) in sc.tags.iter().zip(&rs) {
        assert_eq!(t.1, (r.view.w / f64::from(WIDTH)) as f32);
    }
}

#[test]
fn the_selected_rows_frames_are_its_view_and_its_focused_column() {
    let s = standing(MON, vec![vec![col(0.0, &[1], 0, None), col(400.0, &[2], 0, None)], vec![]], vec![vec![], vec![]]);
    let rs = rows(&s, &camera(0.5, 2, Some((0, Some(1)))));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    assert_eq!(sc.row_frame.map(tup), Some(local(rs[0].view)));
    assert_eq!(sc.column_frame.map(tup), Some(local(rs[0].columns[1].rect)));
    let none = scene(&rows(&s, &camera(0.5, 2, None)), MON, ORIGIN, WIDTH);
    assert_eq!((none.row_frame, none.column_frame), (None, None));
}

#[test]
fn a_hidden_tile_is_absent() {
    let mut s = standing(MON, vec![vec![col(0.0, &[1], 0, None), col(400.0, &[2], 0, None)]], vec![vec![(WindowId(9), Rect::new(300.0, 200.0, 200.0, 150.0))]]);
    s.hidden = vec![WindowId(2), WindowId(9)];
    let sc = scene(&rows(&s, &camera(0.5, 1, None)), MON, ORIGIN, WIDTH);
    assert_eq!(ids(&sc), vec![(1, false)]);
}

#[test]
fn only_this_monitors_rows_are_in_the_scene() {
    let a = standing(MON, vec![vec![col(0.0, &[1], 0, None)]], vec![vec![]]);
    let b = standing(MON2, vec![vec![col(0.0, &[2], 0, None)]], vec![vec![]]);
    let all: Vec<Row> = rows(&a, &camera(0.5, 1, None)).into_iter().chain(rows(&b, &camera(0.5, 1, None))).collect();
    assert_eq!(ids(&scene(&all, MON, ORIGIN, WIDTH)), vec![(1, false)]);
    assert_eq!(ids(&scene(&all, MON2, ORIGIN, WIDTH)), vec![(2, false)]);
}

#[test]
fn at_zoom_one_the_shown_row_gives_the_strips_rectangles() {
    // Equal widths, one DPI, whole pixels: away from stage 1's zoom-1 disagreements.
    let s = standing(MON, vec![vec![col(0.0, &[1], 0, None), col(400.0, &[2, 3], 0, None)]], vec![vec![]]);
    let rs = rows(&s, &camera(1.0, 1, None));
    let sc = scene(&rs, MON, ORIGIN, WIDTH);
    // The strip stands each column at the work area's left plus its x, each window at the
    // work area's top plus its own top, at its own height.
    let strip: Vec<(u64, (i32, i32, i32, i32))> = s.spaces[0]
        .iter()
        .flat_map(|c| c.windows.iter().map(move |&(id, top, h)| (c, id, top, h)))
        .map(|(c, id, top, h)| {
            let (x, y) = (WORK.x + c.x, WORK.y + top);
            (id.0, (x as i32, y as i32, (x + c.w) as i32, (y + h) as i32))
        })
        .collect();
    let shown: Vec<(u64, (i32, i32, i32, i32))> = sc
        .tiles
        .iter()
        .map(|t| (t.id.0, (t.rect.left + ORIGIN.0, t.rect.top + ORIGIN.1, t.rect.right + ORIGIN.0, t.rect.bottom + ORIGIN.1)))
        .collect();
    assert_eq!(shown, strip);
}
