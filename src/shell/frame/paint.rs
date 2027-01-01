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
    /// The accent where it is written with: on a ground as pale as itself it is taken toward the ink.
    pub fn accent_ink(&self) -> u32 {
        crate::model::skin::readable(self.c.primary, self.c.surface, self.c.on_surface, 3.0)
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
pub(super) fn hole_of(st: &State, idx: usize, band: f32) -> Box2 {
    let (mw, mh, s) = (st.mons[idx].w as f32, st.mons[idx].h as f32, st.mons[idx].scale);
    let ui = st.settings.ui_scale;
    let mon = Monitor { ui_scale: ui, ..Monitor::new(mw, mh, s / ui) };
    let l = shell_layout::layout_out(&st.settings.shell, &mon, st.mons[idx].out);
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
    // A skin's panels stand on its grid: off their edge and off the screen's sides.
    let floats = crate::shell::skin::drawing().is_some();
    let stand = |p: &mut Placed| {
        if floats {
            let gap = crate::model::skin::GAP * s;
            let r = p.rest;
            let along = |a: f32, b: f32, lo: f32, hi: f32| (lo + gap - a).max(0.0) + (hi - gap - b).min(0.0);
            let (dx, dy) = match p.edge {
                Edge::Top => (along(r.l, r.r, hole.l, hole.r), gap),
                Edge::Bottom => (along(r.l, r.r, hole.l, hole.r), -gap),
                Edge::Left => (gap, along(r.t, r.b, hole.t, hole.b)),
                Edge::Right => (-gap, along(r.t, r.b, hole.t, hole.b)),
            };
            p.rest = Box2::new(r.l + dx, r.t + dy, r.r + dx, r.b + dy);
            // Where it takes the mouse and the hover: whole, from the start.
            p.now = p.rest;
        }
    };
    // (Those a skin has a form for rest where that was painted.)
    let skin = st.settings.skin;
    if !skin.forms(Kind::Dashboard) {
        m.zones.dashboard = placed[0].rest;
        m.zones.osd = placed[3].rest;
    }
    m.zones.utilities = placed[4].rest;
    m.zones.slack = 20.0 * s;
    if let Some(w) = m.widget.clone() {
        let shown = m.drawers.get(w.kind).shown.at(now) as f32;
        let (pw, ph) = widget_size(&w);
        let (rest, edge) = shell_layout::drawer_place(&hole, w.side, w.zone, w.anchor, pw * s, ph * s);
        placed.push(Placed { kind: w.kind, rest, edge, shown, now: fr::slid(&rest, edge, shown, s) });
    }
    placed.extend(notif_placed(m, &sizes, &hole));
    placed.retain(|p| p.shown > 0.001 && !skin.forms(p.kind));
    placed.iter_mut().for_each(stand);
    if let Some(p) = m.widget.as_ref().and_then(|w| placed.iter().find(|p| p.kind == w.kind)) {
        m.zones.widget = p.rest;
    }
    // The preset's drawer: an 8 px fillet and corner, as the canvas draws it; the shell's corners
    // where two edges meet are `[shell] rounding`.
    let r = 8.0 * s;
    let screen = Box2::new(0.0, 0.0, m.w as f32, m.h as f32);
    let mut measure = Measure { left: band, top: band, thickness: band, bottom: band, rounding: st.settings.rounding * s, smoothing: r, drawer_rounding: r, corners: [0.0; 4] };
    measure.corners = fr::fused_corners(&hole, &screen, &measure, &[]);
    let (style, colours) = crate::shell::bar::style_now();
    let radii = fr::fused_corners(&hole, &screen, &measure, &placed.iter().map(|p| p.now).collect::<Vec<_>>());
    // On a skinned frame the shader makes the corners and every drawer's body, and moves what is
    // written on it: the writing itself is laid where the drawer rests.
    let skinned = crate::shell::skin::shaded();
    // A skin without the shader: the same place, a body of its own ([`crate::shell::dress`]).
    let dress = (floats && !skinned).then(crate::shell::dress::now);
    if !floats {
        let corners = fused_corners(kit, &hole, &screen, &radii, &colours, style.hairline);
        st.mons[idx].region.extend(corners);
    }
    if skinned {
        let m = &st.mons[idx];
        let outs = placed
            .iter()
            .map(|p| {
                let side = match p.edge {
                    Edge::Top => 0,
                    Edge::Left => 1,
                    Edge::Right => 2,
                    Edge::Bottom => 3,
                };
                // It opens across a breath before it opens away from its edge.
                let deep = if p.kind == Kind::Notifications { 1.0 } else { m.drawers.get(p.kind).shown.at(now - 45.0) as f32 };
                crate::shell::skin::Out { kind: p.kind, rest: p.rest, from: crate::shell::frame::grown_from(m, &st.settings.shell, p.kind, &p.rest, side), side, wide: p.shown, deep, round: crate::model::skin::PANEL_RADIUS * m.scale }
            })
            .collect();
        st.mons[idx].outs = outs;
    }
    if placed.is_empty() {
        return;
    }
    let look = crate::shell::frame::panels::Look::of_preset(colours);
    let mut ctx = Ctx { kit, c: amber_scheme(st.scheme, &colours), s, now, dx: 0.0, dy: 0.0, hits: Vec::new(), hover: st.mons[idx].hover.clone(), live: true };
    let mut region = Vec::new();
    for p in &placed {
        if let Some(d) = &dress {
            // It comes out of its edge as everything here does: from a little smaller, past its size, back.
            let r = p.rest;
            let (ox, oy) = match p.edge {
                Edge::Top => ((r.l + r.r) / 2.0, r.t),
                Edge::Bottom => ((r.l + r.r) / 2.0, r.b),
                Edge::Left => (r.l, (r.t + r.b) / 2.0),
                Edge::Right => (r.r, (r.t + r.b) / 2.0),
            };
            ctx.live = p.shown > 0.95;
            gfx::layer(kit, (p.shown * 1.7).clamp(0.0, 1.0), None, || {
                gfx::transformed(kit, 0.0, 0.0, 0.86 + 0.14 * p.shown, ox, oy, || {
                    crate::shell::dress::drawer(kit, d, r, s);
                    content(&mut ctx, st, idx, p, &look);
                })
            });
        } else {
            if let Some(o) = fr::drawer(&p.now, &hole, &measure).filter(|_| !floats) {
                // Clipped to the hole and the band's own hairline, so the drawer and the band are one
                // shape while its feet into the band never cover the bar's widgets.
                gfx::clip(kit, hole.grow(s.ceil()), || {
                    if let Some(g) = gfx::geometry(kit, &o, false) {
                        gfx::fill_geometry(kit, &g, colours.background, 1.0);
                    }
                    gfx::stroke_outline(kit, &o, 1.0, colours.stroke, 1.0);
                });
            }
            if !p.now.intersect(&hole).is_empty() {
                (ctx.dx, ctx.dy) = if skinned { (0.0, 0.0) } else { fr::content_offset(&p.rest, &p.now, p.edge) };
                ctx.live = p.shown > 0.95;
                gfx::clip(kit, if skinned { p.rest } else { p.now.intersect(&hole) }, || {
                    gfx::layer(kit, if skinned { 1.0 } else { p.shown.clamp(0.0, 1.0) }, None, || {
                        gfx::transformed(kit, ctx.dx, ctx.dy, 1.0, 0.0, 0.0, || content(&mut ctx, st, idx, p, &look));
                    });
                });
            }
        }
        let visible = if dress.is_some() { p.rest } else { p.now.intersect(&hole) };
        if visible.is_empty() {
            continue;
        }
        if ctx.live {
            ctx.hits.insert(0, (visible, Hit::Inert));
        }
        ctx.dx = 0.0;
        ctx.dy = 0.0;
        ctx.live = true;
        region.push(if dress.is_some() { visible } else { visible.grow(r) });
        // Where a widget's drawer stands: what a press "on it" is measured by.
        if let Some(w) = st.mons[idx].widget.as_mut().filter(|w| w.kind == p.kind) {
            w.at = visible;
        }
    }
    let m = &mut st.mons[idx];
    m.hits.extend(ctx.hits);
    m.region.extend(region);
}

/// What is written on a drawer, by its own painter.
fn content(ctx: &mut Ctx, st: &mut State, idx: usize, p: &Placed, look: &crate::shell::frame::panels::Look) {
    if crate::shell::frame::panels::is_panel(p.kind) {
        let text = st.mons[idx].widget.as_ref().map(|w| w.text.clone()).unwrap_or_default();
        crate::shell::frame::panels::paint(ctx, p.kind, &text, p.rest, look);
    } else {
        crate::shell::frame::drawers_paint::paint(ctx, st, idx, p);
    }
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
pub fn amber_scheme(base: Scheme, c: &crate::model::bar_style::Colours) -> Scheme {
    // The roles Amber leaves to the base table are the skin's own on a skin.
    let glass = crate::shell::skin::drawing().is_some_and(|(k, _)| k == crate::model::skin::Skin::Glass);
    let base = match crate::shell::skin::drawing() {
        None => base,
        Some(_) => Scheme {
            surface_container_high: gfx::mix(c.background, c.foreground, 0.09),
            // A slider's track has to show on glass that a white window lights from below.
            surface_container_highest: gfx::mix(c.background, c.foreground, if glass { 0.40 } else { 0.24 }),
            inverse_surface: c.foreground,
            inverse_on_surface: c.background,
            primary_container: gfx::mix(c.background, c.accent, 0.34),
            on_primary_container: c.foreground,
            tertiary: gfx::mix(c.accent, c.foreground, 0.55),
            ..base
        },
    };
    // Over glass the accent is also an ink, and red on a blurred red has to read: a step lighter.
    Scheme {
        primary: if glass { gfx::mix(c.accent, c.foreground, 0.22) } else { c.accent },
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
