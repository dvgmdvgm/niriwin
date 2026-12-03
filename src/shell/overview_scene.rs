//! What overview shows of each workspace, as one pure function of the published rows:
//! no Win32 call, no lock, no global read. Titles, icons and DWM thumbnails are attached
//! by the caller ([`crate::shell::overview_ui`]).

use windows::Win32::Foundation::RECT;

use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::overview::{Row, Tile};

/// How far a tabbed column's thumbnails step down out of the spine band, and its height.
/// Not scaled with the row: a sign that says "tabs live here", not a miniature tab strip.
/// The band comes out of the thumbnail's destination only, so no model rectangle moves.
pub const SPINE_H: i32 = 5;

/// One window's tile: window-local rectangle, its spine step, its source cut.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneTile {
    pub id: WindowId,
    pub rect: RECT,
    /// A tabbed column's tile steps down by [`SPINE_H`]; 0 otherwise and for floats.
    pub step: i32,
    /// A float whose full rectangle is not its shown one: the part to show (`Tile::shown`).
    pub cut: Option<Rect>,
    pub float: bool,
}

/// One column's plate. The name-before-title choice stays with the caller.
#[derive(Clone, Debug, PartialEq)]
pub struct ScenePlate {
    pub rect: RECT,
    /// Its column's top tile and how far below the plate's top that tile starts.
    pub lead: Option<(WindowId, i32)>,
    /// The id whose title names the plate when `name` is none.
    pub head: Option<WindowId>,
    pub name: Option<String>,
}

/// One tab mark: the `i`-th of `n` along the top of its cell, riding `lead` (its column's
/// top tile) as the plate does, at `rect` at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneSpine {
    pub rect: RECT,
    pub lead: Option<(WindowId, i32)>,
    pub i: i32,
    pub n: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    /// Every row's view, by workspace index.
    pub rows: Vec<(usize, RECT)>,
    /// Each row's `number · name` and its scale (view width / surface width), parallel to `rows`.
    pub tags: Vec<(String, f32)>,
    /// Per row: its column tiles, then its floats above them.
    pub tiles: Vec<SceneTile>,
    pub plates: Vec<ScenePlate>,
    pub spines: Vec<SceneSpine>,
    pub row_frame: Option<RECT>,
    pub column_frame: Option<RECT>,
}

/// The scene of `monitor`'s rows, window-local to `origin`, on a surface `width` wide.
pub fn scene(rows: &[Row], monitor: MonitorId, origin: (i32, i32), width: i32) -> Scene {
    let (x, y) = origin;
    let local = |r: Rect| RECT {
        left: r.x as i32 - x,
        top: r.y as i32 - y,
        right: r.right() as i32 - x,
        bottom: r.bottom() as i32 - y,
    };
    let tile = |t: &Tile, step: i32, float: bool| SceneTile {
        id: t.id,
        rect: local(t.rect),
        step,
        cut: (t.full != t.rect).then(|| t.shown()),
        float,
    };
    let mut s = Scene::default();
    for row in rows.iter().filter(|r| r.monitor == monitor) {
        s.rows.push((row.workspace, local(row.view)));
        s.tags.push((
            crate::model::settings::slot_label(row.number - 1, row.name.as_deref()),
            (row.view.w / f64::from(width)) as f32,
        ));
        if row.selected {
            s.row_frame = Some(local(row.view));
            s.column_frame = row.focus.and_then(|i| row.columns.get(i)).map(|c| local(c.rect));
        }
        for cell in &row.columns {
            let step = if cell.tabs == 0 { 0 } else { SPINE_H };
            s.tiles.extend(cell.tiles.iter().map(|t| tile(t, step, false)));
            let lead = cell.tiles.first().map(|t| (t.id, (t.rect.y - cell.plate.y) as i32));
            let band = local(cell.rect);
            s.plates.push(ScenePlate { rect: local(cell.plate), lead, head: cell.head, name: cell.name.clone() });
            for i in 0..cell.tabs as i32 {
                let n = cell.tabs as i32;
                s.spines.push(SceneSpine { rect: spine_rect([band.left as f32, band.top as f32, (band.right - band.left) as f32, (band.bottom - band.top) as f32], i, n), lead, i, n });
            }
        }
        s.tiles.extend(row.floats.iter().map(|t| tile(t, 0, true)));
    }
    s
}

/// The `i`-th of `n` tab marks along the top of a cell `band` (x, y, w, h) wide.
pub fn spine_rect(band: [f32; 4], i: i32, n: i32) -> RECT {
    let [x, y, w, _] = band;
    let (x, y, w) = (x as i32, y as i32, w as i32);
    RECT { left: x + i * w / n + 1, top: y + 1, right: x + (i + 1) * w / n - 1, bottom: y + SPINE_H }
}
