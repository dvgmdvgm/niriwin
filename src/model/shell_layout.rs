//! **The shell's one layout function** (unified-shell spec, Model → One layout function):
//! the shell settings and one monitor in; each edge's rectangle, the hole, and the work-area
//! reservation per side out - in device pixels. Today's frame measure lives here. Two rules
//! ride along: the floating rule and the taskbar rule. Pure.
//!
//! Drawer anchors, shapes and input regions are at the end. Not here yet: widget slots (ticket 06).

use crate::model::bar_style::{self, Shape};
use crate::model::bar_widgets::Zone;
use crate::model::frame::{self, Box2, Measure, Outline};
use crate::model::ids::MonitorId;
use crate::model::shell_config::{Edge, EdgeState, ShellSettings, Side, SIDES};

const BAND_VERTICAL: f64 = 60.0;
const RIM: f64 = 10.0;

/// One monitor: its size in device pixels and the two scales.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub w: f32,
    pub h: f32,
    /// DPI / 96: what sizes a horizontal band (the bar is sized by the DPI alone).
    pub dpi_scale: f32,
    /// `[frame] scale`, on top of the DPI for everything else.
    pub ui_scale: f32,
    /// The hole's corner radius and the fillet radius, logical px.
    pub rounding: f32,
    pub smoothing: f32,
}

impl Monitor {
    pub fn new(w: f32, h: f32, dpi_scale: f32) -> Monitor {
        Monitor { w, h, dpi_scale, ui_scale: 1.0, rounding: 25.0, smoothing: 20.0 }
    }
}

/// A monitor's shell geometry, device pixels. Side-indexed arrays follow [`SIDES`].
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// `None`: the edge is off.
    pub edges: [Option<Box2>; 4],
    pub hole: Box2,
    /// The hole's corner radius.
    pub rounding: f32,
    pub smoothing: f32,
    /// What each side takes from the work area.
    pub reserve: [f32; 4],
}

impl Layout {
    /// The frame painter's measure.
    pub fn measure(&self) -> Measure {
        let r = |s: Side| self.reserve[s as usize];
        Measure {
            left: r(Side::Left),
            top: r(Side::Top),
            thickness: r(Side::Right),
            bottom: r(Side::Bottom),
            rounding: self.rounding,
            smoothing: self.smoothing,
            // caelestia's 28 beside its 25: drawers and pop-ups follow the corner rounding.
            drawer_rounding: self.rounding * (28.0 / 25.0),
            corners: {
                let on = [r(Side::Top), r(Side::Right), r(Side::Bottom), r(Side::Left)].map(|v| v > 0.0);
                std::array::from_fn(|k| if on[k] && on[(k + 3) % 4] { self.rounding } else { 0.0 })
            },
        }
    }
}

fn thickness(s: &ShellSettings, side: Side, e: &Edge, m: &Monitor) -> f32 {
    let ui = m.ui_scale * m.dpi_scale;
    match (e.state, side) {
        (EdgeState::Off, _) => 0.0,
        (EdgeState::Rim, _) => e.thickness.unwrap_or(RIM) as f32 * ui,
        (EdgeState::Band, Side::Left | Side::Right) => e.thickness.unwrap_or(BAND_VERTICAL) as f32 * ui,
        // A horizontal band is as high as the preset's bar (DPI alone), never thinner than a rim.
        (EdgeState::Band, _) => {
            let h = e.thickness.unwrap_or(bar_style::preset_height(s.preset)) as f32 * m.dpi_scale;
            h.max(RIM as f32 * ui)
        }
    }
}

/// **The layout** of `s` on `m`, every edge that is on out whole.
pub fn layout(s: &ShellSettings, m: &Monitor) -> Layout {
    layout_out(s, m, [1.0; 4])
}

/// What each side takes from the work area: an edge that hides itself takes none (ADR 0023).
pub fn reserved(s: &ShellSettings, m: &Monitor) -> [f32; 4] {
    layout_out(s, m, SIDES.map(|side| !s.edge(side).hides() as u8 as f32)).reserve
}

/// How much of a band `full` thick is on the screen when it is `out` of the way out: whole pixels while it moves.
pub fn seen(full: f32, out: f32) -> f32 {
    if out >= 1.0 { full } else { (full * out.max(0.0)).round() }
}

/// [`layout`] with each edge as far out as `out` says, 0 away to 1 whole: a band slides off the screen
/// whole, and away it is no edge at all.
pub fn layout_out(s: &ShellSettings, m: &Monitor, out: [f32; 4]) -> Layout {
    let full = SIDES.map(|side| thickness(s, side, s.edge(side), m));
    let reserve: [f32; 4] = std::array::from_fn(|i| seen(full[i], out[i]));
    let [t, l, r, b] = reserve;
    let ui = m.ui_scale * m.dpi_scale;
    let rect = |side: Side| {
        let box_ = match side {
            Side::Top => Box2::new(0.0, t - full[0], m.w, t),
            Side::Bottom => Box2::new(0.0, m.h - b, m.w, m.h - b + full[3]),
            Side::Left => Box2::new(l - full[1], t, l, m.h - b),
            Side::Right => Box2::new(m.w - r, t, m.w - r + full[2], m.h - b),
        };
        (reserve[side as usize] > 0.0).then_some(box_)
    };
    Layout {
        edges: SIDES.map(rect),
        hole: Box2::new(l, t, m.w - r, m.h - b),
        rounding: m.rounding * ui,
        smoothing: m.smoothing * ui,
        reserve,
    }
}

/// **The floating rule**: a floating shape (the preset's, not a plank) is honoured only for a
/// lone band edge with no rim present; otherwise the band is a plank joined to the rim.
pub fn floating(s: &ShellSettings, side: Side) -> bool {
    s.tokens.shape != Shape::Plank
        && s.edge(side).state == EdgeState::Band
        && SIDES.iter().all(|o| *o == side || s.edge(*o).state == EdgeState::Off)
}

/// **The taskbar rule**: whether Explorer's taskbar is hidden. `hide-taskbar` when the file
/// wrote it; otherwise when the tray widget is placed or an edge is on on the taskbar's side.
pub fn hides_taskbar(explicit: Option<bool>, tray_placed: bool, edge_on: [bool; 4], taskbar_side: Side) -> bool {
    explicit.unwrap_or(tray_placed || edge_on[taskbar_side as usize])
}

/// Which side of the monitor `mon` Explorer's taskbar `bar` sits on (the nearest edge).
pub fn taskbar_side(bar: Rc, mon: Rc) -> Side {
    let (w, h) = (bar.2 - bar.0, bar.3 - bar.1);
    if w >= h {
        if bar.1 - mon.1 <= mon.3 - bar.3 { Side::Top } else { Side::Bottom }
    } else if bar.0 - mon.0 <= mon.2 - bar.2 {
        Side::Left
    } else {
        Side::Right
    }
}

// ---- The work area, side by side (ticket 12) ----

/// A rectangle as (left, top, right, bottom), device pixels.
pub type Rc = (i32, i32, i32, i32);

/// One application bar the shell is asked to hold: `thickness` is the layout's reservation of
/// `side`, `rect` the edge's full-length strip at the monitor's side (the shell may move it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want {
    pub monitor: MonitorId,
    pub side: Side,
    pub rect: Rc,
    pub thickness: i32,
}

/// **Every edge that is on and stays there, as an application bar** on `monitors` (id, bounds, DPI): the top is
/// one like the rest.
pub fn appbar_wants(monitors: &[(MonitorId, Rc, u32)], s: &ShellSettings, ui_scale: f32) -> Vec<Want> {
    let mut out = Vec::new();
    for &(monitor, b, dpi) in monitors {
        let m = Monitor { ui_scale, ..Monitor::new((b.2 - b.0) as f32, (b.3 - b.1) as f32, dpi as f32 / 96.0) };
        let reserve = reserved(s, &m);
        for side in SIDES {
            let t = reserve[side as usize].round() as i32;
            if t <= 0 {
                continue;
            }
            let rect = match side {
                Side::Top => (b.0, b.1, b.2, b.1 + t),
                Side::Bottom => (b.0, b.3 - t, b.2, b.3),
                Side::Left => (b.0, b.1, b.0 + t, b.3),
                Side::Right => (b.2 - t, b.1, b.2, b.3),
            };
            out.push(Want { monitor, side, rect, thickness: t });
        }
    }
    out
}

/// Whether a pointer at `p`, as the mouse hook has it (unclipped), may be at the edge of one of `monitors`:
/// a coarse sieve, the real place is read after.
pub fn at_edge(p: (f64, f64), monitors: &[crate::model::geom::Rect]) -> bool {
    let near = |v: f64, a: f64, b: f64| v - a < EDGE_NEAR || b - v <= EDGE_NEAR;
    monitors.iter().find(|m| m.holds(p)).is_none_or(|m| near(p.0, m.x, m.right()) || near(p.1, m.y, m.bottom()))
}

const EDGE_NEAR: f64 = 8.0;

// ---- Drawers (ticket 07) ----

fn frame_edge(side: Side) -> frame::Edge {
    match side {
        Side::Top => frame::Edge::Top,
        Side::Left => frame::Edge::Left,
        Side::Right => frame::Edge::Right,
        Side::Bottom => frame::Edge::Bottom,
    }
}

/// Where a `w` x `h` drawer rests against `side` of the hole, centred on `along` (a coordinate
/// along that edge), kept inside the hole. A widget's drawer: its widget's side and centre.
pub fn drawer_rest(l: &Layout, side: Side, w: f32, h: f32, along: f32) -> Box2 {
    frame::rest(&l.hole, frame_edge(side), w, h, along)
}

/// **Where a drawer rests and which way it slides**, from its `side`, the `zone` of the widget
/// that opened it, that widget's `anchor` span along the edge, and the `hole` (in the pixel space
/// the band is painted in). Start aligns the drawer's start with the anchor's start, end aligns
/// ends, centre centres; always clamped inside the hole and flush with the band's inner side.
pub fn drawer_place(hole: &Box2, side: Side, zone: Zone, anchor: (f32, f32), w: f32, h: f32) -> (Box2, frame::Edge) {
    let horizontal = matches!(side, Side::Top | Side::Bottom);
    let len = if horizontal { w } else { h };
    // A widget pressed against an end of the edge (only its pill's margin between) opens its
    // drawer flush with that end, not a margin short of it.
    const FLUSH: f32 = 32.0;
    let (lo, hi) = if horizontal { (hole.l, hole.r) } else { (hole.t, hole.b) };
    let anchor = (if anchor.0 - lo < FLUSH { lo.min(anchor.0) } else { anchor.0 }, if hi - anchor.1 < FLUSH { hi.max(anchor.1) } else { anchor.1 });
    let start = match zone {
        Zone::Left => anchor.0,
        Zone::Center => (anchor.0 + anchor.1 - len) / 2.0,
        Zone::Right => anchor.1 - len,
    };
    let edge = frame_edge(side);
    (frame::rest(hole, edge, w, h, start + len / 2.0), edge)
}

/// Where a fixed drawer rests on `side` in its `zone`: [`drawer_place`] with the hole's whole span
/// along the edge as the anchor (start, centre or end of the band).
pub fn fixed_rest_in(l: &Layout, side: Side, zone: Zone, w: f32, h: f32) -> Box2 {
    let span = if matches!(side, Side::Top | Side::Bottom) { (l.hole.l, l.hole.r) } else { (l.hole.t, l.hole.b) };
    drawer_place(&l.hole, side, zone, span, w, h).0
}

/// A drawer's outline at `rect`, filleted into every band or rim it touches.
pub fn drawer_outline(l: &Layout, rect: &Box2) -> Option<Outline> {
    frame::drawer(rect, &l.hole, &l.measure())
}

/// **The input regions** (what the catcher takes): the edges that are on, and the drawers that
/// are out (`out`: their rectangles now).
pub fn input_regions(l: &Layout, out: &[Box2]) -> Vec<Box2> {
    let drawers = out.iter().filter_map(|r| frame::drawer_hit(r, &l.hole));
    l.edges.iter().flatten().copied().chain(drawers).collect()
}
