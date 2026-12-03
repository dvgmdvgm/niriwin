//! **The drawers, painted**: each drawer that is out as one shape with the band it comes from,
//! then its content slid and faded with it. Laid out in device pixels from caelestia's logical
//! numbers times the monitor's scale; the numbers of the video (1920x1080 at 100 %) are the ones
//! measured, `research.md` fills the rest.

use crate::model::drawers::Kind;
use crate::model::frame::{self as fr, Box2, Edge, Measure};
use crate::model::material::Scheme;
use crate::model::shell_config::Side;
use crate::model::shell_layout::{self, Monitor};
use crate::shell::frame::gfx::{self, Align, Face, Font};
use crate::shell::frame::{Hit, State};
use crate::shell::paint::Kit;

/// What every painter of the frame is handed.
pub struct Ctx<'a> {
    pub kit: &'a Kit,
    pub c: Scheme,
    /// Device pixels per logical pixel.
    pub s: f32,
    pub now: f64,
    /// Where the content being drawn is offset from its rest place (a drawer sliding).
    pub dx: f32,
    pub dy: f32,
    pub hits: Vec<(Box2, Hit)>,
    pub hover: Option<Hit>,
    /// Whether hits may be recorded (a drawer still sliding takes no clicks).
    pub live: bool,
}

impl Ctx<'_> {
    /// Logical pixels to device pixels.
    pub fn px(&self, v: f32) -> f32 {
        v * self.s
    }
    /// A font of `pt` points (caelestia's sizes are Qt points: px = pt * 4/3).
    pub fn font(&self, face: Face, pt: f32, weight: u16) -> Font {
        Font::new(face, pt * 4.0 / 3.0 * self.s, weight)
    }
    pub fn hit(&mut self, b: Box2, h: Hit) {
        if self.live {
            self.hits.push((Box2::new(b.l + self.dx, b.t + self.dy, b.r + self.dx, b.b + self.dy), h));
        }
    }
    pub fn hovered(&self, h: &Hit) -> bool {
        self.hover.as_ref() == Some(h)
    }
    /// caelestia's hover state layer: onSurface at 8 %.
    pub fn state_layer(&self, b: Box2, radius: f32, h: &Hit) {
        if self.hovered(h) {
            gfx::fill_rrect(self.kit, b, radius, self.c.on_surface, 0.08);
        }
    }
    pub fn text(&self, s: &str, b: Box2, font: Font, align: Align, rgb: u32) {
        gfx::text(self.kit, s, b, font, align, rgb, 1.0);
    }
    pub fn icon(&self, name: &str, cx: f32, cy: f32, pt: f32, rgb: u32) {
        gfx::icon(self.kit, name, cx, cy, pt * 4.0 / 3.0 * self.s, rgb, 1.0);
    }
    pub fn icon_filled(&self, name: &str, cx: f32, cy: f32, pt: f32, rgb: u32) {
        gfx::icon_ex(self.kit, name, cx, cy, pt * 4.0 / 3.0 * self.s, rgb, 1.0, true);
    }
}

/// A drawer's place: where it rests out, which edge it slides from, how far out it is.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub kind: Kind,
    pub rest: Box2,
    pub edge: Edge,
    pub shown: f32,
    pub now: Box2,
}

/// The fixed drawers where they rest on their configured edges, in `hole`: dashboard,
/// launcher, session, OSD, utilities. The OSD steps in from the edge past any of those out
/// on the same one.
pub fn fixed_placed(m: &crate::shell::frame::Mon, sizes: &crate::shell::frame::drawers_paint::Sizes, hole: &Box2, s: f32, now: f64) -> Vec<Placed> {
    let l = shell_layout::Layout { edges: [None; 4], hole: *hole, rounding: 0.0, smoothing: 0.0, reserve: [0.0; 4] };
    let dims = [
        (Kind::Dashboard, sizes.dashboard),
        (Kind::Launcher, sizes.launcher),
        (Kind::Session, sizes.session),
        (Kind::Osd, sizes.osd),
        (Kind::Utilities, sizes.utilities),
    ];
    let mut out = Vec::new();
    for (kind, (w, h)) in dims {
        let side = m.drawers.edge(kind);
        let mut rest = shell_layout::fixed_rest_in(&l, side, m.drawers.zone(kind), w, h);
        if kind == Kind::Osd {
            for (o, (ow, oh)) in dims.iter().filter(|(o, _)| *o != Kind::Osd && *o != Kind::Utilities) {
                if m.drawers.edge(*o) != side {
                    continue;
                }
                let out_by = (m.drawers.get(*o).shown.at(now) as f32).clamp(0.0, 1.0);
                let by = (if matches!(side, Side::Left | Side::Right) { *ow } else { *oh } + 14.0 * s) * out_by;
                let (dx, dy) = match side {
                    Side::Right => (-by, 0.0),
                    Side::Left => (by, 0.0),
                    Side::Top => (0.0, by),
                    Side::Bottom => (0.0, -by),
                };
                rest = Box2::new(rest.l + dx, rest.t + dy, rest.r + dx, rest.b + dy);
            }
        }
        let edge = edge_of(side);
        let shown = m.drawers.get(kind).shown.at(now) as f32;
        out.push(Placed { kind, rest, edge, shown, now: fr::slid(&rest, edge, shown, s) });
    }
    out
}

/// A widget's drawer's size, logical px: its panel's, or the popout's for the item it shows.
fn widget_size(w: &crate::shell::frame::WidgetAt) -> (f32, f32) {
    if w.kind == Kind::Popout {
        crate::shell::frame::drawers_paint::popout_size(w.item, w.side)
    } else {
        crate::shell::frame::panels::size(w.kind, &w.text)
    }
}

/// The notifications' column: the corner of their edge, as tall as their cards.
fn notif_placed(m: &crate::shell::frame::Mon, sizes: &crate::shell::frame::drawers_paint::Sizes, hole: &Box2) -> Option<Placed> {
    let (nw, nh) = sizes.notifications;
    if nh <= 0.0 {
        return None;
    }
    let l = shell_layout::Layout { edges: [None; 4], hole: *hole, rounding: 0.0, smoothing: 0.0, reserve: [0.0; 4] };
    let side = m.drawers.edge(Kind::Notifications);
    let rest = shell_layout::fixed_rest_in(&l, side, m.drawers.zone(Kind::Notifications), nw, nh);
    Some(Placed { kind: Kind::Notifications, rest, edge: edge_of(side), shown: 1.0, now: rest })
}

fn edge_of(side: Side) -> Edge {
    match side {
        Side::Top => Edge::Top,
        Side::Bottom => Edge::Bottom,
        Side::Left => Edge::Left,
        Side::Right => Edge::Right,
    }
}

/// The hole inside the edges that are on: the bar's band on top, the others as the shell's
/// layout puts them (just the band while the shell's settings are not there).
fn hole_of(st: &State, idx: usize, band: f32) -> Box2 {
    let (mw, mh, s) = (st.mons[idx].w as f32, st.mons[idx].h as f32, st.mons[idx].scale);
    let ui = st.settings.ui_scale;
    let mon = Monitor { ui_scale: ui, ..Monitor::new(mw, mh, s / ui) };
    let l = shell_layout::layout(&st.settings.shell, &mon);
    // The top is the painted band's own bottom: in the Bar layout the band is in the monitor's
    // pixels while `s / ui` would grow the layout's top band by `[shell] scale`, leaving a strip.
    Box2::new(l.hole.l, if band > 0.0 { band } else { l.hole.t }, l.hole.r, l.hole.b)
}

/// Where `w`'s drawer rests (the monitor's pixels), as [`hosted_drawer`] places it.
pub fn widget_rest(st: &State, idx: usize, band: f32, w: &crate::shell::frame::WidgetAt) -> Box2 {
    let (pw, ph) = widget_size(w);
    let s = st.mons[idx].scale;
    shell_layout::drawer_place(&hole_of(st, idx, band), w.side, w.zone, w.anchor, pw * s, ph * s).0
}

/// **The drawers in the Bar layout**: a panel's, and the fixed ones (dashboard, launcher,
/// session, OSD, utilities) on their configured edges, out over the desktop, filleted into the
/// edges, in the preset's colours - the same shape, curve and content painters as the Frame's.
/// The catcher takes each drawer and the fillets beside it.
pub fn hosted_drawer(kit: &Kit, st: &mut State, idx: usize, band: f32, now: f64) {
    let s = st.mons[idx].scale;
    let hole = hole_of(st, idx, band);
    let sizes = crate::shell::frame::drawers_paint::sizes(st, idx, s, now);
    let m = &mut st.mons[idx];
    // What the hover rules test against.
    m.zones.hole = hole;
    let mut placed = fixed_placed(m, &sizes, &hole, s, now);
    m.zones.dashboard = placed[0].rest;
    m.zones.osd = placed[3].rest;
    m.zones.utilities = placed[4].rest;
    m.zones.slack = 20.0 * s;
    if let Some(w) = m.widget.clone() {
        let shown = m.drawers.get(w.kind).shown.at(now) as f32;
        let (pw, ph) = widget_size(&w);
        let (rest, edge) = shell_layout::drawer_place(&hole, w.side, w.zone, w.anchor, pw * s, ph * s);
        placed.push(Placed { kind: w.kind, rest, edge, shown, now: fr::slid(&rest, edge, shown, s) });
    }
    placed.extend(notif_placed(m, &sizes, &hole));
    placed.retain(|p| p.shown > 0.001);
    // The preset's drawer: an 8 px fillet and corner, as the canvas draws it; the shell's corners
    // where two edges meet are `[shell] rounding`.
    let r = 8.0 * s;
    let screen = Box2::new(0.0, 0.0, m.w as f32, m.h as f32);
    let mut measure = Measure { left: band, top: band, thickness: band, bottom: band, rounding: st.settings.rounding * s, smoothing: r, drawer_rounding: r, corners: [0.0; 4] };
    measure.corners = fr::fused_corners(&hole, &screen, &measure, &[]);
    let (style, colours) = crate::shell::bar::style_now();
    let radii = fr::fused_corners(&hole, &screen, &measure, &placed.iter().map(|p| p.now).collect::<Vec<_>>());
    let corners = fused_corners(kit, &hole, &screen, &radii, &colours, style.hairline);
    st.mons[idx].region.extend(corners);
    if placed.is_empty() {
        return;
    }
    let look = crate::shell::frame::panels::Look::of_preset(colours);
    let mut ctx = Ctx { kit, c: amber_scheme(st.scheme, &colours), s, now, dx: 0.0, dy: 0.0, hits: Vec::new(), hover: st.mons[idx].hover.clone(), live: true };
    let mut region = Vec::new();
    for p in &placed {
        if let Some(o) = fr::drawer(&p.now, &hole, &measure) {
            // Clipped to the hole and the band's own hairline, so the drawer and the band are one
            // shape while its feet into the band never cover the bar's widgets.
            gfx::clip(kit, hole.grow(s.ceil()), || {
                if let Some(g) = gfx::geometry(kit, &o, false) {
                    gfx::fill_geometry(kit, &g, colours.background, 1.0);
                }
                gfx::stroke_outline(kit, &o, 1.0, colours.stroke, 1.0);
            });
        }
        let visible = p.now.intersect(&hole);
        if visible.is_empty() {
            continue;
        }
        (ctx.dx, ctx.dy) = fr::content_offset(&p.rest, &p.now, p.edge);
        ctx.live = p.shown > 0.95;
        gfx::clip(kit, visible, || {
            gfx::layer(kit, p.shown.clamp(0.0, 1.0), None, || {
                gfx::transformed(kit, ctx.dx, ctx.dy, 1.0, 0.0, 0.0, || {
                    if crate::shell::frame::panels::is_panel(p.kind) {
                        let text = st.mons[idx].widget.as_ref().map(|w| w.text.clone()).unwrap_or_default();
                        crate::shell::frame::panels::paint(&mut ctx, p.kind, &text, p.rest, &look);
                    } else {
                        crate::shell::frame::drawers_paint::paint(&mut ctx, st, idx, p);
                    }
                });
            });
        });
        if ctx.live {
            ctx.hits.insert(0, (visible, Hit::Inert));
        }
        ctx.dx = 0.0;
        ctx.dy = 0.0;
        ctx.live = true;
        region.push(visible.grow(r));
        // Where a widget's drawer stands: what a press "on it" is measured by.
        if let Some(w) = st.mons[idx].widget.as_mut().filter(|w| w.kind == p.kind) {
            w.at = visible;
        }
    }
    let m = &mut st.mons[idx];
    m.hits.extend(ctx.hits);
    m.region.extend(region);
}

/// **The shell's fused corners** (fused-edges): each corner of `hole` with a radius is filled with
/// the band colour as a concave arc, the bands' hairlines cut where they would cross the other band
/// and run along the arc instead. The boxes painted come back for the catcher.
fn fused_corners(kit: &Kit, hole: &Box2, screen: &Box2, radii: &[f32; 4], c: &crate::model::bar_style::Colours, hairline: bool) -> Vec<Box2> {
    use crate::model::frame::Cmd;
    let span = |a: f32, b: f32, x: f32, y: f32| Box2::new(a.min(x), b.min(y), a.max(x), b.max(y));
    let mut out = Vec::new();
    // Top-left, top-right, bottom-right, bottom-left, with the directions into the hole.
    let at = [(hole.l, hole.t, 1.0, 1.0), (hole.r, hole.t, -1.0, 1.0), (hole.r, hole.b, -1.0, -1.0), (hole.l, hole.b, 1.0, -1.0)];
    let fused = fr::fused(hole, screen);
    for (k, (&(hx, hy, dx, dy), &r)) in at.iter().zip(radii).enumerate() {
        if !fused[k] {
            continue;
        }
        let sx = if dx > 0.0 { screen.l } else { screen.r };
        if hairline {
            // The hairline pixels just outside the hole: the top or bottom band's across the side band
            // (those run the monitor's width), and the side band's along the arc's run.
            for b in [span(sx, hy - dy, hx + dx * r, hy), span(hx - dx, hy - dy, hx, hy + dy * r)] {
                kit.fill_rect(b.l, b.t, b.w(), b.h(), c.background, 1.0);
            }
        }
        if r < 0.5 {
            // A square corner: the two hairlines meet at the pixel diagonal to the hole's corner.
            if hairline {
                let b = span(hx, hy, hx - dx, hy - dy);
                kit.fill_rect(b.l, b.t, b.w(), b.h(), c.stroke, 1.0);
            }
            out.push(span(hx - dx, hy - dy, hx, hy));
            continue;
        }
        let fill = vec![Cmd::Move(hx, hy), Cmd::Line(hx + dx * r, hy), Cmd::Arc { x: hx, y: hy + dy * r, r, cw: dx * dy < 0.0 }, Cmd::Close];
        gfx::fill_outline(kit, &fill, c.background, 1.0);
        if hairline {
            // There and back: an outline's figure is always closed, and this one must not get a chord.
            let (ax, ay, bx, by, cw) = (hx + dx * r, hy - dy * 0.5, hx - dx * 0.5, hy + dy * r, dx * dy < 0.0);
            let arc = vec![Cmd::Move(ax, ay), Cmd::Arc { x: bx, y: by, r: r + 0.5, cw }, Cmd::Arc { x: ax, y: ay, r: r + 0.5, cw: !cw }, Cmd::Close];
            gfx::stroke_outline(kit, &arc, 1.0, c.stroke, 1.0);
        }
        out.push(span(hx - dx, hy - dy, hx + dx * r, hy + dy * r));
    }
    out
}

/// The roles the drawers' painters read, set to the preset's colours (Amber).
fn amber_scheme(base: Scheme, c: &crate::model::bar_style::Colours) -> Scheme {
    Scheme {
        primary: c.accent,
        on_primary: c.on_accent,
        on_surface: c.foreground,
        on_surface_variant: c.muted,
        outline: c.muted,
        outline_variant: c.stroke,
        surface: c.background,
        surface_container: c.surface,
        secondary: c.muted,
        secondary_container: c.surface,
        on_secondary_container: c.foreground,
        ..base
    }
}

/// Used by painters: a card (surfaceContainer, radius) at `b`.
pub fn card(ctx: &Ctx, b: Box2, radius: f32) {
    gfx::fill_rrect(ctx.kit, b, radius, ctx.c.surface_container, 1.0);
}

/// A label with no data: dashes of the same width, quiet.
pub const NO_DATA: &str = "--";
