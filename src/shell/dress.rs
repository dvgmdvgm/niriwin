//! **What every shell puts round the windows** (ADR 0022): the focus ring, the insertion hint, a tabbed
//! column's strip, the overview's room - and the bodies its own edges and drawers stand on. Each in the
//! idiom of the shell that is on; Amber's are the plain ones their own files have always drawn.
//!
//! One rule for all: nothing here is drawn inside a window's frame, and every shape is given in the
//! caller's units with `u`, one logical pixel in them.

use std::cell::RefCell;

use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D_RECT_F};
use windows::core::Interface;
use windows::Win32::Graphics::Direct2D::{
    ID2D1Geometry,
    D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT, D2D1_COLOR_SPACE_SRGB, D2D1_EXTEND_MODE_CLAMP,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows_numerics::Vector2;

use crate::model::bar_widgets::{Kind as WKind, Zone};
use crate::model::figure;
use crate::model::frame::{rounded, Box2, Cmd, Outline};
use crate::model::shell_config::Side;
use crate::model::skin::{Own, Skin};
use crate::shell::frame::gfx::{self, Align, Face, Font};
use crate::shell::frame::look::{self, showcase, stickers, Small};
use crate::shell::paint::Kit;

/// The shell that is on, and the colours it is painted in now (by night Stickers has its other page).
#[derive(Clone, Copy, PartialEq)]
pub struct Dress {
    pub skin: Skin,
    pub c: Own,
}

pub fn now() -> Dress {
    let skin = crate::shell::bar_panel::skin();
    Dress { skin, c: look::colours_now(skin) }
}

thread_local! {
    static UNIT: std::cell::Cell<f32> = const { std::cell::Cell::new(1.0) };
    /// The bodies of the edge being drawn: what is chosen on one stays inside it.
    static BODIES: RefCell<Vec<Box2>> = const { RefCell::new(Vec::new()) };
}

/// One logical pixel of the monitor whose shell this thread is drawing, for a body made deep in a widget.
pub fn unit() -> f32 {
    UNIT.with(std::cell::Cell::get)
}

pub fn set_unit(u: f32) {
    UNIT.with(|c| c.set(u));
}

impl Dress {
    /// Whether the surfaces round the windows are drawn here at all.
    pub fn on(&self) -> bool {
        self.skin != Skin::Amber
    }

    pub fn face(&self) -> Face {
        match self.skin {
            Skin::Notch | Skin::Shade => Face::Sans,
            Skin::Showcase => Face::Rubik,
            Skin::Stickers => Face::Mono,
            _ => Face::Segoe,
        }
    }

    /// The black line round everything Stickers has.
    fn line(&self) -> u32 {
        stickers::page(look::is_night()).line
    }
}

fn b(x: f32, y: f32, w: f32, h: f32) -> Box2 {
    Box2::new(x, y, x + w, y + h)
}

fn rr(kit: &Kit, x: Box2, r: f32, rgb: u32, a: f32) {
    kit.fill_round_rect(x.l, x.t, x.w(), x.h(), r.min(x.w() / 2.0).min(x.h() / 2.0).max(0.0), rgb, a);
}

/// A line `w` wide whose inner side runs along `x`, round corners concentric with `r` there.
fn round_line(kit: &Kit, x: Box2, r: f32, w: f32, rgb: u32, a: f32) {
    let y = x.grow(w / 2.0);
    kit.stroke_round_rect(y.l, y.t, y.w(), y.h(), if r > 0.0 { r + w / 2.0 } else { 0.0 }, w, rgb, a);
}

/// [`round_line`] lit from the top left: white there, almost gone in the middle, a little again at the far
/// corner. `at` moves the light along (0 to 1: across once).
fn lit_line(kit: &Kit, x: Box2, r: f32, w: f32, a: f32, at: f32) {
    let y = x.grow(w / 2.0);
    let drawn = (|| -> windows::core::Result<()> {
        unsafe {
            let dc = kit.dc();
            let white = |position: f32, a: f32| D2D1_GRADIENT_STOP { position, color: D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a } };
            let k = at.clamp(0.0, 1.0);
            let stops = [white(0.0, 0.95 * a * k), white((0.34 * k).max(0.01), 0.30 * a), white(0.62, 0.10 * a), white(1.0, 0.62 * a * k)];
            let stops = dc.CreateGradientStopCollection(&stops, D2D1_COLOR_SPACE_SRGB, D2D1_COLOR_SPACE_SRGB, D2D1_BUFFER_PRECISION_8BPC_UNORM, D2D1_EXTEND_MODE_CLAMP, D2D1_COLOR_INTERPOLATION_MODE_STRAIGHT)?;
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: Vector2 { X: y.l, Y: y.t }, endPoint: Vector2 { X: y.r, Y: y.b } };
            let brush = dc.CreateLinearGradientBrush(&props, None, &stops)?;
            let r = if r > 0.0 { r + w / 2.0 } else { 0.0 };
            dc.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: y.l, top: y.t, right: y.r, bottom: y.b }, radiusX: r, radiusY: r }, &brush, w, None);
            Ok(())
        }
    })();
    let _ = drawn;
}

/// The hairline of a pane of glass, just inside `x`.
pub fn lip(kit: &Kit, x: Box2, r: f32, a: f32) {
    let u = unit();
    lit_line(kit, x.grow(-u), (r - u).max(0.0), u, a, 1.0);
}

/// A round thing with `n` soft petals.
#[allow(clippy::too_many_arguments)]
pub fn petals(kit: &Kit, x: f32, y: f32, r: f32, n: f32, k: f32, turn: f32, rgb: u32) {
    let mut o: Outline = (0..96)
        .map(|i| {
            let a = i as f32 / 96.0 * std::f32::consts::TAU;
            let d = r * (1.0 - k + k * (n * a).cos());
            let (px, py) = (x + (a + turn).cos() * d, y + (a + turn).sin() * d);
            if i == 0 { Cmd::Move(px, py) } else { Cmd::Line(px, py) }
        })
        .collect();
    o.push(Cmd::Close);
    gfx::fill_outline(kit, &o, rgb, 1.0);
}

/// `x` moved down and right by `d`, seen only outside `x` itself: a hard shadow that leaves a hole alone.
fn hard_shadow(kit: &Kit, x: Box2, r: f32, d: f32, rgb: u32, a: f32) {
    if d <= 0.0 {
        return;
    }
    let mut body = Outline::new();
    rounded(&mut body, &x, r);
    let Some(g) = gfx::geometry(kit, &body, false) else { return };
    let Some(rest) = gfx::outside(kit, &g, x.r + d + 1.0, x.b + d + 1.0) else { return };
    gfx::layer(kit, a, Some(&rest), || rr(kit, Box2::new(x.l + d, x.t + d, x.r + d, x.b + d), r, rgb, 1.0));
}

/// What the worn skin lays on its ground, for a program that dresses itself the same ([`crate::shell::rustauncher`]):
/// a card there, and the line round things.
pub struct Surface {
    pub card: u32,
    pub line: u32,
}

pub fn surface() -> Surface {
    let d = now();
    let (card, line) = match d.skin {
        Skin::Showcase => (showcase::CARD2, showcase::CARD),
        Skin::Stickers => (stickers::page(look::is_night()).sheet, d.line()),
        _ => (gfx::mix(d.c.ground, d.c.ink, 0.10), gfx::mix(d.c.ground, d.c.ink, 0.18)),
    };
    Surface { card, line }
}

// ------------------------------------------------------------------------------ the ring

/// How far past the ring's own thickness this shell's ring reaches, logical px.
pub fn reach(skin: Skin) -> f32 {
    match skin {
        Skin::Amber => 0.0,
        Skin::Glass | Skin::Notch | Skin::Drops => 6.0,
        Skin::Showcase => 9.0,
        Skin::Stickers => 9.0,
        Skin::Shade => 3.0,
    }
}

/// What a ring is drawn with: the window's box and corner, the line's thickness, how far it laps over the
/// window's own hairline, its colour, how much of it has arrived (0 to 1, past it on a bounce), its strength.
#[derive(Clone, Copy)]
pub struct Ring {
    pub hole: Box2,
    pub radius: f32,
    pub t: f32,
    pub lap: f32,
    pub rgb: u32,
    pub came: f32,
    pub a: f32,
}

/// **The focus ring in this shell's idiom**, all of it outside `hole`.
pub fn ring(kit: &Kit, d: &Dress, q: Ring, u: f32) {
    let Ring { hole, radius, t, lap, rgb, came, a } = q;
    let inner = hole.grow(-lap);
    let r = if radius > 0.0 { (radius - lap).max(0.0) } else { 0.0 };
    let w = t + lap;
    let cx = (hole.l + hole.r) / 2.0;
    let up = came.max(0.0);
    match d.skin {
        Skin::Amber => round_line(kit, inner, r, w, rgb, a),
        // A lip of glass: the colour under it, the light along it, a breath of it on what is around.
        Skin::Glass => {
            for (i, k) in [0.20, 0.11, 0.05].into_iter().enumerate() {
                let o = t + i as f32 * 2.0 * u;
                round_line(kit, hole.grow(o), if radius > 0.0 { radius + o } else { 0.0 }, 2.0 * u, rgb, k * a * up.min(1.0));
            }
            round_line(kit, inner, r, w, rgb, 0.62 * a);
            lit_line(kit, inner, r, w, a, up);
        }
        // The notch itself, turned outward: the line has a cut to take hold of.
        Skin::Notch => {
            round_line(kit, inner, r, w, rgb, a);
            let half = (46.0 * u).min(hole.w() / 6.0) * up;
            rr(kit, Box2::new(cx - half, hole.t - t - 4.0 * u, cx + half, hole.t - t + w), 4.0 * u, rgb, a);
        }
        // The line swells where a drop is about to come away.
        Skin::Drops => {
            round_line(kit, inner, r, w, rgb, a);
            let (half, high) = ((58.0 * u).min(hole.w() / 6.0), 5.5 * u * up);
            let base = hole.t - t + 0.5 * u;
            let mut o: Outline = vec![Cmd::Move(cx - half, base)];
            o.extend((0..=40).map(|i| {
                let k = i as f32 / 20.0 - 1.0;
                Cmd::Line(cx + k * half, base - high * (0.5 + 0.5 * (k * std::f32::consts::PI).cos()))
            }));
            o.push(Cmd::Close);
            gfx::fill_outline(kit, &o, rgb, a);
        }
        // A flower pinned to the corner; it turns in.
        Skin::Showcase => {
            round_line(kit, inner, r, w, rgb, a);
            let at = t / 2.0 + if radius > 0.0 { -radius * 0.29 } else { 0.0 };
            let (x, y, s) = (hole.l - at, hole.t - at, (9.5 * u + t / 2.0) * up);
            gfx::layer(kit, a, None, || {
                petals(kit, x, y, s, 9.0, 0.10, (1.0 - up) * 2.4, rgb);
                gfx::fill_circle(kit, x, y, s * 0.34, d.c.on, 1.0);
            });
        }
        // The window is stuck on: ink, a band of paper colour, ink, and a hard shadow it is lifted by.
        Skin::Stickers => {
            let ink = d.line();
            // Broader than a line: it is the sticker's own rim.
            let (t, edge) = (t + 1.5 * u, 1.5 * u);
            let out = hole.grow(t + 2.0 * edge);
            let ro = if radius > 0.0 { radius + t + 2.0 * edge } else { 0.0 };
            hard_shadow(kit, out, ro, 4.0 * u * up, ink, a);
            round_line(kit, inner, r, lap + t + 2.0 * edge, ink, a);
            round_line(kit, hole.grow(edge), if radius > 0.0 { radius + edge } else { 0.0 }, t, rgb, a);
        }
        // No frame: four corners that open, and the thinnest line between them.
        Skin::Shade => {
            round_line(kit, inner, r, lap + 1.0 * u, d.c.ink, 0.34 * a);
            let w = t + 1.0 * u;
            let (x, r) = (hole.grow(w / 2.0), if radius > 0.0 { radius + w / 2.0 } else { 0.0 });
            let arm = (30.0 * u).min(hole.w() / 5.0).min(hole.h() / 5.0) * up;
            for (rgb, w, a) in [(0x05_1A_2A, w + 2.0 * u, 0.34 * a), (rgb, w, a)] {
                for (cx, cy, sx, sy, turn) in [(x.l, x.t, 1.0, 1.0, 180.0), (x.r, x.t, -1.0, 1.0, 270.0), (x.r, x.b, -1.0, -1.0, 0.0), (x.l, x.b, 1.0, -1.0, 90.0)] {
                    gfx::line(kit, cx + sx * r, cy, cx + sx * (r + arm), cy, w, rgb, a, true);
                    gfx::line(kit, cx, cy + sy * r, cx, cy + sy * (r + arm), w, rgb, a, true);
                    if r > 0.0 {
                        gfx::arc(kit, cx + sx * r, cy + sy * r, r, turn, 90.0, w, rgb, a);
                    }
                }
            }
        }
    }
}

/// **Where a window will land**: a body of this shell's matter in the ring's idiom, over the whole of
/// `w` by `h`.
pub fn hint(kit: &Kit, d: &Dress, w: f32, h: f32, radius: f32, rgb: u32, u: f32) {
    let t = 2.5 * u;
    let hole = b(0.0, 0.0, w, h).grow(-(t + reach(d.skin) * u).min(w / 4.0).min(h / 4.0));
    let (fill, a) = match d.skin {
        Skin::Glass => (gfx::mix(rgb, 0xFF_FF_FF, 0.35), 0.30),
        Skin::Showcase => (rgb, 0.55),
        Skin::Stickers => (rgb, 0.80),
        Skin::Shade => (d.c.ground, 0.45),
        _ => (gfx::mix(d.c.ground, rgb, 0.30), 0.62),
    };
    rr(kit, hole, radius, fill, a);
    ring(kit, d, Ring { hole, radius, t, lap: 0.0, rgb, came: 1.0, a: 1.0 }, u);
}

// ------------------------------------------------------------------------------ bodies

/// **One body of this shell's matter**: what a zone of an edge, a tab strip or a drawer stands on.
/// `flat`: it is over something of the skin's own already, so it throws no shade. Glass's own bands and
/// panels are the shader's; this is its matter where the shader does not reach.
pub fn body(kit: &Kit, d: &Dress, x: Box2, r: f32, u: f32, flat: bool) {
    let r = r.min(x.w() / 2.0).min(x.h() / 2.0);
    let c = &d.c;
    match d.skin {
        Skin::Amber => rr(kit, x, r, c.ground, 1.0),
        Skin::Glass => {
            rr(kit, x, r, c.ground, 0.50);
            rr(kit, x, r, 0xFF_FF_FF, 0.09);
            lit_line(kit, x.grow(-u), r - u, u, 0.9, 1.0);
        }
        Skin::Notch => {
            rr(kit, x, r, c.ground, 0.86);
            round_line(kit, x.grow(-u), r - u, u, 0xFF_FF_FF, 0.10);
        }
        Skin::Drops => {
            rr(kit, x, r, c.ground, 1.0);
            round_line(kit, x.grow(-1.4 * u), r - 1.4 * u, 1.4 * u, gfx::mix(c.ground, c.ink, 0.26), 1.0);
        }
        Skin::Showcase => rr(kit, x, r, showcase::CARD2, 1.0),
        Skin::Stickers => {
            if !flat {
                rr(kit, Box2::new(x.l + 4.0 * u, x.t + 4.0 * u, x.r + 4.0 * u, x.b + 4.0 * u), r, d.line(), 1.0);
            }
            rr(kit, x, r, d.line(), 1.0);
            rr(kit, x.grow(-2.0 * u), r - 2.0 * u, c.ground, 1.0);
        }
        Skin::Shade => rr(kit, x, r, 0x00_00_00, if flat { 0.55 } else { 0.92 }),
    }
}

/// The corner a body of this shell has, logical px; a small thing is as round as it is high.
pub fn corner(skin: Skin) -> f32 {
    match skin {
        Skin::Stickers => 13.0,
        Skin::Drops => 20.0,
        _ => 99.0,
    }
}

/// The active workspace's pill where its edge's widgets put it, with air all round on the body it lies on.
pub fn chosen_on_edge(kit: &Kit, x: Box2) {
    let u = unit();
    let (cx, cy) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
    let on = BODIES.with(|v| v.borrow().iter().find(|b| b.contains(cx, cy)).copied());
    let d = now();
    // Stickers' own body is its buttons' height already.
    let rim = if d.skin == Skin::Stickers { 0.0 } else { 4.0 * u };
    chosen(kit, &d, on.map_or(x, |b| x.intersect(&b.grow(-rim))), u);
}

/// **What is chosen** on such a body: the active workspace, the shown tab.
pub fn chosen(kit: &Kit, d: &Dress, x: Box2, u: f32) {
    let c = &d.c;
    match d.skin {
        Skin::Showcase if (x.w() - x.h()).abs() < x.h() * 0.25 => {
            petals(kit, (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, x.w().min(x.h()) * 0.54, 9.0, 0.08, 0.0, c.accent)
        }
        Skin::Stickers => {
            let r = 8.0 * u;
            rr(kit, Box2::new(x.l + 2.0 * u, x.t + 2.0 * u, x.r + 2.0 * u, x.b + 2.0 * u), r, d.line(), 1.0);
            rr(kit, x, r, d.line(), 1.0);
            rr(kit, x.grow(-1.5 * u), r - 1.5 * u, c.accent, 1.0);
        }
        _ => {
            let r = x.h().min(x.w()) / 2.0;
            rr(kit, x, r, c.accent, 1.0);
            if d.skin == Skin::Glass {
                lit_line(kit, x.grow(-u), r - u, u, 0.6, 1.0);
            }
        }
    }
}

/// One widget where it stands on its band: what it is (`None`: a zone's "+N"), its zone, its span along the edge.
#[derive(Clone, Copy)]
pub struct Seat {
    pub kind: Option<WKind>,
    pub zone: Zone,
    pub span: (f32, f32),
}

/// The air between what a widget writes and the end of its own body, logical px.
pub fn air(skin: Skin) -> f32 {
    match skin {
        Skin::Notch | Skin::Shade => 12.0,
        Skin::Showcase => 13.0,
        Skin::Stickers => 9.0,
        _ => 8.0,
    }
}

/// The room between what two neighbours write, in the caller's units: `gap` is the user's between their bodies,
/// 0 the skin's.
pub fn between(skin: Skin, gap: f32, u: f32) -> f32 {
    let own = match skin {
        Skin::Notch | Skin::Showcase => 8.0,
        Skin::Stickers => 9.0,
        Skin::Shade => 4.0,
        _ => 2.0,
    };
    (2.0 * air(skin) + if gap > 0.0 { gap } else { own }) * u
}

/// How far from the end of its edge the first widget writes.
pub fn end(skin: Skin, u: f32) -> f32 {
    let (off, body) = match skin {
        Skin::Notch => (8.0, 0.0),
        Skin::Drops => (8.0, 6.0),
        Skin::Showcase => (12.0, 0.0),
        Skin::Stickers => (16.0, 10.0),
        _ => (10.0, 0.0),
    };
    (off + body + air(skin)) * u
}

/// How much of a lane `deep` is its zones' own rim, where the widgets stand on a common body.
pub fn rim_of(skin: Skin, deep: f32) -> f32 {
    if skin == Skin::Stickers { deep * 0.15 } else { 0.0 }
}

/// Whether a workspace there is nothing to say of is a dot.
pub fn dots(skin: Skin) -> bool {
    matches!(skin, Skin::Notch | Skin::Drops | Skin::Shade)
}

/// What a widget of `kind` is given to stand on by itself, and what is written on it: the body's colour (`None`:
/// none, it is on its zone's), ink, quiet ink, accent, ink on the accent.
fn dressing(d: &Dress, kind: WKind) -> (Option<u32>, [u32; 4]) {
    let c = &d.c;
    let plain = [c.ink, c.dim, c.accent, c.on];
    match d.skin {
        Skin::Showcase => match kind {
            // The time is the one thing in the accent.
            WKind::Clock => (Some(c.accent), [c.on, gfx::mix(c.on, c.accent, 0.25), c.on, c.accent]),
            WKind::Media | WKind::Dashboard => (Some(showcase::CARD), [c.ink, gfx::mix(c.dim, c.ink, 0.5), c.accent, c.on]),
            WKind::Weather | WKind::Notifications => (Some(showcase::CARD), [c.ink, gfx::mix(c.dim, c.ink, 0.5), c.second, c.on]),
            WKind::Logo => (Some(showcase::CARD3), [c.second, c.dim, c.second, c.on]),
            _ => (Some(showcase::CARD2), [c.ink, gfx::mix(c.dim, c.ink, 0.4), c.accent, c.on]),
        },
        Skin::Stickers => {
            let k = stickers::page(look::is_night());
            let loud = |rgb: u32| (Some(rgb), [k.on, k.on, k.on, rgb]);
            match kind {
                WKind::Workspaces | WKind::Floats | WKind::Layer | WKind::Deaf => (None, plain),
                WKind::Logo => loud(k.b),
                WKind::Dashboard => loud(k.a),
                WKind::Notifications | WKind::Power => loud(k.r),
                WKind::Weather | WKind::Actions => loud(k.y),
                WKind::Custom | WKind::Shelf => loud(k.g),
                _ => (Some(k.sheet), plain),
            }
        }
        Skin::Shade => match kind {
            WKind::Workspaces | WKind::Tasks | WKind::Floats | WKind::Shelf => (Some(0x00_00_00), [0xFF_FF_FF, 0x8A_90_96, c.accent, c.on]),
            // Words on the wallpaper: the quiet ones too have to be read there.
            _ => (None, [c.ink, gfx::mix(c.dim, c.ink, 0.5), c.second, c.on]),
        },
        _ => (None, plain),
    }
}

/// The ink, quiet ink, accent and the ink on it of a widget of `kind`.
pub fn ink_of(d: &Dress, kind: WKind) -> (u32, u32, u32, u32) {
    let [fg, quiet, accent, on] = dressing(d, kind).1;
    (fg, quiet, accent, on)
}

/// **A cut in an edge**: `a` to `z` along it and `deep` from it inward, its shoulders of radius `e` running into
/// the edge, its far corners of radius `r`. `edge` is where the edge's own line is.
#[allow(clippy::too_many_arguments)]
pub fn cut(side: Side, edge: f32, a: f32, z: f32, deep: f32, e: f32, r: f32) -> Outline {
    let r = r.min(deep / 2.0).min((z - a) / 2.0).max(0.0);
    let e = e.min(deep - r).max(0.0);
    let at = |along: f32, d: f32| match side {
        Side::Top => (along, edge + d),
        Side::Bottom => (along, edge - d),
        Side::Left => (edge + d, along),
        Side::Right => (edge - d, along),
    };
    // A mirrored picture turns its arcs the other way.
    let flip = matches!(side, Side::Bottom | Side::Left);
    let line = |along, d| {
        let (x, y) = at(along, d);
        Cmd::Line(x, y)
    };
    let arc = |along, d, r, cw: bool| {
        let (x, y) = at(along, d);
        Cmd::Arc { x, y, r, cw: cw != flip }
    };
    let (x, y) = at(a - e, 0.0);
    vec![
        Cmd::Move(x, y),
        arc(a, e, e, true),
        line(a, deep - r),
        arc(a + r, deep, r, false),
        line(z - r, deep),
        arc(z, deep - r, r, false),
        line(z, e),
        arc(z + e, 0.0, e, true),
        Cmd::Close,
    ]
}

/// **The bodies of a band's widgets** in a skin of its own: one to each of them, or one to a zone, as the skin
/// has it; `band` is their lane, `seats` in the kit's units along it.
pub fn band(kit: &Kit, d: &Dress, side: Side, band: Box2, seats: &[Seat], u: f32) {
    let v = matches!(side, Side::Left | Side::Right);
    let across = |a: f32, z: f32, rim: f32| if v { Box2::new(band.l + rim, a, band.r - rim, z) } else { Box2::new(a, band.t + rim, z, band.b - rim) };
    let pad = air(d.skin) * u;
    let r = corner(d.skin) * u;
    let deep = if v { band.w() } else { band.h() };
    let mut out = Vec::new();
    for zone in crate::model::bar_widgets::ZONES {
        let here: Vec<&Seat> = seats.iter().filter(|s| s.zone == zone).collect();
        let Some((a, z)) = here.iter().map(|s| s.span).reduce(|x, y| (x.0.min(y.0), x.1.max(y.1))) else { continue };
        match d.skin {
            // In the middle of an edge the edge itself is cut.
            Skin::Notch if zone == Zone::Center => {
                let edge = match side {
                    Side::Top => band.t - 8.0 * u,
                    Side::Bottom => band.b + 8.0 * u,
                    Side::Left => band.l - 8.0 * u,
                    Side::Right => band.r + 8.0 * u,
                };
                let o = cut(side, edge, a - pad - 4.0 * u, z + pad + 4.0 * u, deep + 12.0 * u, 14.0 * u, 18.0 * u);
                gfx::fill_outline(kit, &o, d.c.ground, 0.94);
                out.push(across(a - pad, z + pad, 0.0));
            }
            Skin::Notch | Skin::Showcase | Skin::Shade => {
                for s in here {
                    let x = across(s.span.0 - pad, s.span.1 + pad, 0.0);
                    match (d.skin, s.kind.and_then(|k| dressing(d, k).0)) {
                        (Skin::Notch, _) => body(kit, d, x, r, u, false),
                        (_, Some(rgb)) => rr(kit, x, r, rgb, 1.0),
                        _ => {}
                    }
                    out.push(x);
                }
            }
            Skin::Stickers => {
                let whole = across(a - pad - 10.0 * u, z + pad + 10.0 * u, 0.0);
                body(kit, d, whole, r, u, false);
                let rim = rim_of(d.skin, deep);
                for s in here {
                    let x = across(s.span.0 - pad, s.span.1 + pad, rim);
                    if let Some(rgb) = s.kind.and_then(|k| dressing(d, k).0) {
                        let (rr2, line) = (9.0 * u, d.line());
                        rr(kit, Box2::new(x.l + 2.5 * u, x.t + 2.5 * u, x.r + 2.5 * u, x.b + 2.5 * u), rr2, line, 1.0);
                        rr(kit, x, rr2, line, 1.0);
                        rr(kit, x.grow(-2.0 * u), rr2 - 2.0 * u, rgb, 1.0);
                    }
                    out.push(x);
                }
            }
            _ => {
                // One body to a zone. A tab of Drops hangs from its edge: the edge cuts it.
                let i = if d.skin == Skin::Drops { 0.0 } else { (deep * 0.1).clamp(2.0 * u, 7.0 * u) };
                let mut x = across(a - pad - 6.0 * u, z + pad + 6.0 * u, i);
                if d.skin == Skin::Drops {
                    match side {
                        Side::Top => x.t -= 40.0 * u,
                        Side::Bottom => x.b += 40.0 * u,
                        Side::Left => x.l -= 40.0 * u,
                        Side::Right => x.r += 40.0 * u,
                    }
                }
                body(kit, d, x, r.min(deep * 0.5), u, false);
                out.push(x);
            }
        }
    }
    BODIES.with(|v| *v.borrow_mut() = out);
}

/// **A rim of a skin of its own**: the edge is there, and takes its drawers and its wheel.
pub fn rim(kit: &Kit, d: &Dress, side: Side, x: Box2, u: f32) {
    let v = matches!(side, Side::Left | Side::Right);
    // A line in the middle third to take hold of; the rest of the edge is the desktop's.
    let third = if v { x.h() } else { x.w() } / 3.0;
    let thick = (if v { x.w() } else { x.h() }).min(6.0 * u).max(2.0 * u);
    let m = if v { (x.l + x.r) / 2.0 } else { (x.t + x.b) / 2.0 };
    let at = if v { Box2::new(m - thick / 2.0, x.t + third, m + thick / 2.0, x.b - third) } else { Box2::new(x.l + third, m - thick / 2.0, x.r - third, m + thick / 2.0) };
    match d.skin {
        Skin::Stickers => {
            rr(kit, at, thick / 2.0, d.line(), 1.0);
            rr(kit, at.grow(-1.0 * u), thick / 2.0, d.c.accent, 1.0);
        }
        Skin::Shade => rr(kit, at, thick / 2.0, d.c.ink, 0.55),
        _ => rr(kit, at, thick / 2.0, gfx::mix(d.c.ground, d.c.accent, 0.55), 0.95),
    }
}

/// **The body of a drawer that comes out of an edge** in a skin of its own.
pub fn drawer(kit: &Kit, d: &Dress, x: Box2, u: f32) {
    sheet(kit, d, x, drawer_corner(d.skin) * u, u);
}

fn sheet(kit: &Kit, d: &Dress, x: Box2, r: f32, u: f32) {
    if d.skin == Skin::Stickers {
        rr(kit, Box2::new(x.l + 6.0 * u, x.t + 6.0 * u, x.r + 6.0 * u, x.b + 6.0 * u), r, d.line(), 1.0);
        rr(kit, x.grow(2.0 * u), r + 2.0 * u, d.line(), 1.0);
        rr(kit, x, r, d.c.ground, 1.0);
        return;
    }
    kit.shadow(x.l, x.t, x.w(), x.h(), r, 12.0 * u, (0.0, 5.0 * u), 0, 0.36);
    match d.skin {
        Skin::Showcase => rr(kit, x, r, d.c.ground, 1.0),
        Skin::Shade => {
            rr(kit, x, r, d.c.ground, 0.95);
            round_line(kit, x.grow(-u), r - u, u, d.c.ink, 0.08);
        }
        Skin::Notch => {
            rr(kit, x, r, d.c.ground, 0.96);
            round_line(kit, x.grow(-u), r - u, u, 0xFF_FF_FF, 0.10);
        }
        _ => body(kit, d, x, r, u, true),
    }
}

/// **A card or a row on such a drawer**, for the painters that know only its corner.
pub fn card(kit: &Kit, d: &Dress, x: Box2, r: f32) {
    let u = unit();
    match d.skin {
        Skin::Stickers => {
            rr(kit, Box2::new(x.l + 2.0 * u, x.t + 2.0 * u, x.r + 2.0 * u, x.b + 2.0 * u), r, d.line(), 1.0);
            rr(kit, x, r, d.line(), 1.0);
            rr(kit, x.grow(-1.5 * u), r - 1.5 * u, stickers::page(look::is_night()).sheet, 1.0);
        }
        Skin::Showcase => rr(kit, x, r, showcase::CARD2, 1.0),
        _ => rr(kit, x, r, 0xFF_FF_FF, 0.075),
    }
}

pub fn drawer_corner(skin: Skin) -> f32 {
    match skin {
        Skin::Stickers => 14.0,
        Skin::Showcase | Skin::Shade => 32.0,
        _ => 24.0,
    }
}

// ------------------------------------------------------------------------------ a pointer on an icon

/// Out past the mark and back to it: how a thing touched answers.
fn spring_out(a: f32) -> f32 {
    let x = a.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.6 * x * x * x + 1.6 * x * x
}

/// **What the pointer on a program's icon puts under it**, `a` of it there: `face` is the picture, `room` from
/// where to where the body it stands on reaches, `inks` that body's colour and what is written there. It is
/// this shell's own matter, and never a frame round the icon.
pub fn touch_under(kit: &Kit, d: &Dress, face: Box2, room: (f32, f32), (ground, ink): (u32, u32), a: f32) {
    let u = unit();
    let (cx, cy, k) = ((face.l + face.r) / 2.0, (face.t + face.b) / 2.0, spring_out(a));
    // Round an icon a circle, round a column of several a capsule.
    let halo = |air: f32| {
        // Round the dots under it too: its middle is the body's.
        let mid = (room.0 + room.1) / 2.0;
        let r = (face.h() / 2.0 + air * u + (mid - cy).abs()).min((room.1 - room.0) / 2.0) * k;
        let w = (face.w() - face.h()).max(0.0) / 2.0 + r;
        Box2::new(cx - w, mid - r, cx + w, mid + r)
    };
    match d.skin {
        // The accent's stripe, as under a task.
        Skin::Amber => {
            let (half, foot) = (face.w() * 0.36 * k, room.1 - 0.5 * u);
            rr(kit, Box2::new(cx - half, foot - 2.0 * u, cx + half, foot), u, ink, a);
        }
        // A lens laid over the glass.
        Skin::Glass => {
            let x = halo(4.0);
            rr(kit, x, x.h() / 2.0, 0xFF_FF_FF, 0.20 * a);
            lit_line(kit, x.grow(-u), x.h() / 2.0 - u, u, 0.9 * a, a);
        }
        // The notch, small, in the foot it rises from.
        Skin::Notch => {
            let (half, foot) = (face.w() * 0.30 * k, room.1 + u);
            let o = cut(Side::Bottom, foot, cx - half, cx + half, 4.0 * u * a, 3.0 * u, 2.0 * u);
            gfx::fill_outline(kit, &o, ink, a);
        }
        Skin::Drops => {
            let x = halo(3.5);
            rr(kit, x, x.h() / 2.0, gfx::mix(ground, ink, 0.34), a);
        }
        Skin::Showcase => {
            let (x, rgb) = (halo(5.0), gfx::mix(ground, ink, 0.48));
            if x.w() - x.h() > 1.0 {
                rr(kit, x, x.h() / 2.0, rgb, a);
            } else {
                gfx::layer(kit, a, None, || petals(kit, cx, (x.t + x.b) / 2.0, x.h() / 2.0, 9.0, 0.10, (1.0 - a) * 1.6, rgb));
            }
        }
        // It is a sticker, and comes half off.
        Skin::Stickers => {
            let x = halo(2.5);
            let (r, line) = (6.0 * u, d.line());
            gfx::layer(kit, a, None, || {
                gfx::turned(kit, -7.0 * k, 1.0, (0.0, 0.0), (cx, cy), || {
                    hard_shadow(kit, x, r, 2.0 * u, line, 1.0);
                    rr(kit, x, r, line, 1.0);
                    rr(kit, x.grow(-1.5 * u), r - 1.5 * u, stickers::page(look::is_night()).sheet, 1.0);
                });
            });
        }
        // The one light in the shade.
        Skin::Shade => {
            let x = halo(4.0);
            for (o, k) in [(0.0, 0.16), (-2.0, 0.14), (-4.0, 0.14)] {
                rr(kit, x.grow(o * u), x.h(), ink, k * a);
            }
        }
    }
}

/// **The icon itself under the pointer**: `draw` a little nearer, each shell in its own way.
pub fn touch(kit: &Kit, d: &Dress, face: Box2, a: f32, draw: impl FnOnce()) {
    let (k, u) = (spring_out(a), unit());
    let (grow, up, turn) = match d.skin {
        Skin::Amber => (0.12, 0.0, 0.0),
        Skin::Glass => (0.14, 0.0, 0.0),
        Skin::Notch => (0.04, 2.0, 0.0),
        Skin::Drops => (0.08, 0.0, 0.0),
        Skin::Showcase => (0.0, 0.0, 0.0),
        Skin::Stickers => (0.0, 0.0, -7.0),
        Skin::Shade => (0.06, 0.0, 0.0),
    };
    gfx::turned(kit, turn * k, 1.0 + grow * k, (0.0, -up * u * k), ((face.l + face.r) / 2.0, (face.t + face.b) / 2.0), draw);
}

// ------------------------------------------------------------------------------ a menu

/// The corner of a menu, logical px.
pub fn menu_corner(skin: Skin) -> f32 {
    match skin {
        Skin::Amber => 8.0,
        Skin::Stickers => 13.0,
        Skin::Showcase => 22.0,
        Skin::Notch => 16.0,
        _ => 18.0,
    }
}

/// How far past its body a menu throws anything, logical px.
pub const MENU_AIR: f32 = 34.0;

/// **What a menu stands on**: the drawers' body in this skin. `behind`: what is under it, small and out of
/// focus, for glass.
pub fn menu(kit: &Kit, d: &Dress, x: Box2, behind: Option<(&Small, Box2)>, u: f32) {
    let r = menu_corner(d.skin) * u;
    match d.skin {
        Skin::Amber => {
            kit.shadow(x.l, x.t, x.w(), x.h(), r, 9.0 * u, (0.0, 4.0 * u), 0, 0.38);
            rr(kit, x, r, d.c.ground, 1.0);
            round_line(kit, x.grow(-u), r - u, u, gfx::mix(d.c.ground, d.c.ink, 0.18), 1.0);
        }
        Skin::Glass => {
            // Its shade is seen round it and never through it.
            let mut o = Outline::new();
            rounded(&mut o, &x, r);
            let far = MENU_AIR * 2.0 * u;
            if let Some(rest) = gfx::geometry(kit, &o, false).and_then(|g| gfx::outside(kit, &g, x.r + far, x.b + far)) {
                gfx::layer(kit, 1.0, Some(&rest), || kit.shadow(x.l, x.t, x.w(), x.h(), r, 11.0 * u, (0.0, 5.0 * u), 0, 0.42));
            }
            if let Some((s, at)) = behind {
                gfx::clip_rrect(kit, x, r, || gfx::image(kit, &s.key, s.w, s.h, &s.px, at, 1.0, None));
            }
            rr(kit, x, r, d.c.ground, if behind.is_some() { 0.52 } else { 0.94 });
            rr(kit, x, r, 0xFF_FF_FF, 0.07);
            lit_line(kit, x.grow(-u), r - u, u, 0.9, 1.0);
        }
        _ => sheet(kit, d, x, r, u),
    }
}

/// What is written on a row: its words, its icon, what is quiet there.
#[derive(Clone, Copy)]
pub struct Inks {
    pub ink: u32,
    pub icon: u32,
    pub quiet: u32,
}

/// The inks of a row that is not pointed at.
pub fn row_inks(d: &Dress) -> Inks {
    Inks { ink: d.c.ink, icon: if d.skin == Skin::Stickers { d.c.ink } else { d.c.accent }, quiet: d.c.dim }
}

/// **The row that is pointed at**, `a` of it there, its icon's middle at `icon`; `alarm`: what it does cannot
/// be taken back. The inks to write on it come back.
pub fn pointed(kit: &Kit, d: &Dress, x: Box2, icon: f32, alarm: Option<u32>, a: f32, u: f32) -> Inks {
    let c = &d.c;
    let hot = alarm.unwrap_or(c.accent);
    let plain = Inks { ink: alarm.unwrap_or(c.ink), icon: hot, quiet: c.dim };
    let cy = (x.t + x.b) / 2.0;
    match d.skin {
        // The accent's own stripe, as on a bar's tile.
        Skin::Amber => {
            rr(kit, x, 4.0 * u, gfx::mix(c.ground, hot, 0.16), a);
            rr(kit, b(x.l, cy - 8.0 * u, 2.5 * u, 16.0 * u), 1.25 * u, hot, a);
            plain
        }
        Skin::Glass => {
            let r = 11.0 * u;
            rr(kit, x, r, if alarm.is_some() { hot } else { 0xFF_FF_FF }, if alarm.is_some() { 0.62 } else { 0.17 } * a);
            lit_line(kit, x.grow(-u), r - u, u, 0.75 * a, 1.0);
            // Red on a blurred red is not read: the row is red, its words are not.
            Inks { ink: c.ink, icon: if alarm.is_some() { c.ink } else { hot }, quiet: c.dim }
        }
        // A cut in its side, as the notch is one in the screen's.
        Skin::Notch => {
            rr(kit, x, 9.0 * u, 0xFF_FF_FF, 0.09 * a);
            let o = cut(Side::Left, x.l - 8.0 * u, cy - 7.0 * u, cy + 7.0 * u, 5.0 * u, 3.0 * u, 2.5 * u);
            gfx::fill_outline(kit, &o, hot, a);
            plain
        }
        // The icon is a drop the row runs together with.
        Skin::Drops => {
            rr(kit, x, x.h() / 2.0, gfx::mix(c.ground, hot, 0.26), a);
            gfx::fill_circle(kit, icon, cy, 15.0 * u, hot, a);
            Inks { ink: c.ink, icon: c.on, quiet: c.dim }
        }
        Skin::Showcase => {
            rr(kit, x, x.h() / 2.0, showcase::CARD, a);
            petals(kit, icon, cy, 14.5 * u * a, 9.0, 0.09, (1.0 - a) * 1.6, if alarm.is_some() { c.ink } else { c.accent });
            Inks { ink: c.ink, icon: c.on, quiet: gfx::mix(c.dim, c.ink, 0.5) }
        }
        Skin::Stickers => {
            let (r, line, up) = (8.0 * u, d.line(), 2.5 * u * a);
            gfx::layer(kit, a, None, || {
                rr(kit, x, r, line, 1.0);
                let y = Box2::new(x.l - up, x.t - up, x.r - up, x.b - up);
                rr(kit, y, r, line, 1.0);
                rr(kit, y.grow(-1.5 * u), r - 1.5 * u, if alarm.is_some() { stickers::page(look::is_night()).r } else { c.accent }, 1.0);
            });
            Inks { ink: c.on, icon: c.on, quiet: gfx::mix(c.on, c.accent, 0.25) }
        }
        // Everything is in the shade but this.
        Skin::Shade => {
            rr(kit, x, x.h() / 2.0, if alarm.is_some() { hot } else { c.ink }, a);
            Inks { ink: c.on, icon: c.on, quiet: gfx::mix(c.on, c.ink, 0.3) }
        }
    }
}

/// **A slider**: its groove along the middle of `x`, `frac` of it filled; `live`: it is not muted.
pub fn slider(kit: &Kit, d: &Dress, x: Box2, frac: f32, live: bool, u: f32) {
    let c = &d.c;
    let cy = (x.t + x.b) / 2.0;
    let at = x.l + x.w() * frac;
    let fill = if live { c.accent } else { c.dim };
    let line = |thick: f32| (Box2::new(x.l, cy - thick * u / 2.0, x.r, cy + thick * u / 2.0), Box2::new(x.l, cy - thick * u / 2.0, at.max(x.l + thick * u), cy + thick * u / 2.0));
    match d.skin {
        Skin::Stickers => {
            let (whole, part) = line(12.0);
            rr(kit, whole.grow(1.5 * u), 7.5 * u, d.line(), 1.0);
            rr(kit, whole, 6.0 * u, stickers::page(look::is_night()).sheet, 1.0);
            rr(kit, part, 6.0 * u, fill, 1.0);
            gfx::fill_circle(kit, at, cy, 9.0 * u, d.line(), 1.0);
            gfx::fill_circle(kit, at, cy, 7.0 * u, c.ground, 1.0);
        }
        // What is played runs in waves, what is muted lies still.
        Skin::Showcase => {
            let (_, part) = line(4.0);
            rr(kit, Box2::new(at + 8.0 * u, part.t, x.r, part.b), 2.0 * u, c.ink, 0.22);
            let (high, long) = (if live { 3.0 * u } else { 0.0 }, 22.0 * u);
            let y = |px: f32| cy + ((px - x.l) / long * std::f32::consts::TAU).sin() * high;
            let mut px = x.l;
            while px + 2.0 * u < at - 8.0 * u {
                gfx::line(kit, px, y(px), px + 2.0 * u, y(px + 2.0 * u), 4.0 * u, fill, 1.0, true);
                px += 2.0 * u;
            }
            petals(kit, at, cy, 9.0 * u, 9.0, 0.10, frac * 3.0, fill);
        }
        Skin::Amber => {
            let (whole, part) = line(4.0);
            rr(kit, whole, 2.0 * u, c.ink, 0.20);
            rr(kit, part, 2.0 * u, fill, 1.0);
            // As in its panels.
            gfx::fill_circle(kit, at.clamp(x.l + 6.0 * u, (x.r - 6.0 * u).max(x.l + 6.0 * u)), cy, 6.0 * u, c.ink, 1.0);
        }
        Skin::Drops => {
            let (whole, part) = line(6.0);
            rr(kit, whole, 3.0 * u, c.ink, 0.16);
            rr(kit, part, 3.0 * u, fill, 1.0);
            // The line swells into the drop that hangs on it.
            let mut o: Outline = vec![Cmd::Move(at - 15.0 * u, cy - 3.0 * u), Cmd::Line(at, cy - 8.0 * u), Cmd::Line(at, cy + 8.0 * u), Cmd::Line(at - 15.0 * u, cy + 3.0 * u)];
            o.push(Cmd::Close);
            if at - x.l > 15.0 * u {
                gfx::fill_outline(kit, &o, fill, 1.0);
            }
            gfx::fill_circle(kit, at, cy, 8.5 * u, fill, 1.0);
            gfx::fill_circle(kit, at, cy, 3.5 * u, c.ground, 1.0);
        }
        _ => {
            let (whole, part) = line(8.0);
            rr(kit, whole, 4.0 * u, if d.skin == Skin::Glass { 0xFF_FF_FF } else { c.ink }, 0.18);
            rr(kit, part, 4.0 * u, fill, 1.0);
            if d.skin == Skin::Glass {
                lit_line(kit, whole.grow(-0.5 * u), 3.5 * u, u, 0.5, 1.0);
            }
            gfx::fill_circle(kit, at, cy, 8.0 * u, c.ink, 1.0);
        }
    }
}

/// **A switch**: `on` runs from 0 to 1 while it is thrown; `ink`: what is written on the row it stands on.
pub fn switch(kit: &Kit, d: &Dress, x: Box2, on: f32, ink: u32, u: f32) {
    let c = &d.c;
    let r = if d.skin == Skin::Amber { 3.0 * u } else { x.h() / 2.0 };
    let knob = x.l + x.h() / 2.0 + (x.w() - x.h()) * on;
    let cy = (x.t + x.b) / 2.0;
    if d.skin == Skin::Stickers {
        rr(kit, x.grow(1.5 * u), r + 1.5 * u, d.line(), 1.0);
        rr(kit, x, r, gfx::mix(stickers::page(look::is_night()).sheet, stickers::page(look::is_night()).g, on), 1.0);
        gfx::fill_circle(kit, knob, cy, x.h() / 2.0 - 2.0 * u, d.line(), 1.0);
        return;
    }
    rr(kit, x, r, ink, 0.24 * (1.0 - on));
    rr(kit, x, r, c.accent, on);
    let ink = gfx::mix(ink, c.on, on);
    match d.skin {
        Skin::Amber => rr(kit, b(knob - 5.0 * u, cy - 5.0 * u, 10.0 * u, 10.0 * u), 2.0 * u, ink, 1.0),
        Skin::Showcase => petals(kit, knob, cy, x.h() / 2.0 - 2.0 * u, 9.0, 0.10 * on, on * 2.0, ink),
        _ => gfx::fill_circle(kit, knob, cy, x.h() / 2.0 - 3.0 * u, ink, 1.0),
    }
}

// ------------------------------------------------------------------------------ a tabbed column's strip

/// The strip's body, over a column's head.
pub fn strip(kit: &Kit, d: &Dress, w: f32, h: f32, u: f32) {
    let x = if d.skin == Skin::Stickers { Box2::new(1.0 * u, 1.0 * u, w - 4.0 * u, h - 4.0 * u) } else { b(0.0, 0.0, w, h).grow(-1.0 * u) };
    if d.skin == Skin::Stickers {
        rr(kit, Box2::new(x.l + 3.0 * u, x.t + 3.0 * u, x.r + 3.0 * u, x.b + 3.0 * u), 8.0 * u, d.line(), 1.0);
        body(kit, d, x, 8.0 * u, u, true);
    } else {
        body(kit, d, x, x.h() / 2.0, u, false);
    }
}

/// The shown tab's mark in its slot; quiet when the column is not the one in hand.
pub fn tab(kit: &Kit, d: &Dress, slot: Box2, focused: bool, u: f32) {
    let x = slot.grow(-3.0 * u);
    if d.skin == Skin::Showcase {
        let r = x.h() * 0.62;
        petals(kit, (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, r, 9.0, 0.09, 0.0, if focused { d.c.accent } else { showcase::CARD });
        return;
    }
    if focused {
        rr(kit, x, if d.skin == Skin::Stickers { 5.0 * u } else { x.h() / 2.0 }, d.c.accent, if d.skin == Skin::Glass { 0.85 } else { 1.0 });
        if d.skin == Skin::Glass {
            lit_line(kit, x.grow(-u), x.h() / 2.0 - u, u, 0.6, 1.0);
        }
    } else {
        rr(kit, x, if d.skin == Skin::Stickers { 5.0 * u } else { x.h() / 2.0 }, d.c.ink, 0.16);
    }
}

// ------------------------------------------------------------------------------ the overview's room

thread_local! {
    /// The wallpaper out of focus, per size of a monitor.
    static WALL: RefCell<Vec<Small>> = const { RefCell::new(Vec::new()) };
}

fn wall(w: f32, h: f32) -> Option<Small> {
    let key = format!("room:{}x{}:{}", w as u32, h as u32, crate::shell::overview_ui::wallpaper().map(|p| p.0).unwrap_or_default());
    WALL.with(|v| {
        let mut v = v.borrow_mut();
        if let Some(s) = v.iter().find(|s| s.key == key) {
            return Some(s.clone());
        }
        v.retain(|s| (s.at.r, s.at.b) != (w, h));
        let mut s = crate::shell::skin::wall_small(w as u32, h as u32, 1.0);
        s.key = key;
        v.push(s.clone());
        Some(s)
    })
}

/// **What the workspaces hang in**: the wallpaper out of focus in the shell's shade, Showcase's ground, a
/// squared page for Stickers.
pub fn room(kit: &Kit, d: &Dress, w: f32, h: f32, a: f32) {
    if a <= 0.0 {
        return;
    }
    let all = b(0.0, 0.0, w, h);
    match d.skin {
        Skin::Showcase => rr(kit, all, 0.0, d.c.ground, a),
        Skin::Stickers => {
            let k = stickers::page(look::is_night());
            kit.fill_rect(0.0, 0.0, w, h, k.well, a);
            let line = gfx::mix(k.well, k.ink, 0.10);
            (1..(w / 44.0) as i32 + 1).for_each(|i| kit.fill_rect(i as f32 * 44.0, 0.0, 1.0, h, line, a));
            (1..(h / 44.0) as i32 + 1).for_each(|i| kit.fill_rect(0.0, i as f32 * 44.0, w, 1.0, line, a));
        }
        _ => {
            // The ground under the picture: an alpha of one leaves nothing of the desktop's own windows.
            kit.fill_rect(0.0, 0.0, w, h, d.c.ground, a);
            if let Some(s) = wall(w, h) {
                gfx::image(kit, &s.key, s.w, s.h, &s.px, all, a, None);
            }
            let shade = match d.skin {
                Skin::Glass => 0.34,
                Skin::Shade => 0.50,
                Skin::Notch => 0.70,
                _ => 0.74,
            };
            kit.fill_rect(0.0, 0.0, w, h, d.c.ground, shade * a);
        }
    }
}

/// The corner of a workspace's picture: no tile's square corner may stand past it.
fn pane_corner(skin: Skin) -> f32 {
    if skin == Skin::Stickers { 7.0 } else { 11.0 }
}

/// One workspace: the pane it stands on and `picture` on it. `sel`: the keyboard's. `bare`: it holds nothing
/// and is this one; Showcase shows such a desk through its figure, as it does on the desk itself.
pub fn pane(kit: &Kit, d: &Dress, v: [f32; 4], sel: bool, bare: Option<usize>, a: f32, picture: impl FnOnce()) {
    let view = b(v[0], v[1], v[2], v[3]);
    let x = Box2::new(view.l - 9.0, view.t - 27.0, view.r + 9.0, view.b + 9.0);
    let r = pane_corner(d.skin) + 9.0;
    let c = &d.c;
    let edge = |rgb, a| round_line(kit, x.grow(-2.0), r - 2.0, 2.0, rgb, a);
    gfx::layer(kit, a, None, || {
        match d.skin {
            Skin::Glass => {
                rr(kit, x, r, 0xFF_FF_FF, 0.13);
                lit_line(kit, x.grow(-1.5), r - 1.5, 1.5, 0.8, 1.0);
            }
            Skin::Showcase => rr(kit, x, r + 6.0, if sel { showcase::CARD } else { showcase::CARD2 }, 1.0),
            Skin::Stickers => {
                rr(kit, Box2::new(x.l + 6.0, x.t + 6.0, x.r + 6.0, x.b + 6.0), r, d.line(), 1.0);
                rr(kit, x, r, d.line(), 1.0);
                rr(kit, x.grow(-2.0), r - 2.0, if sel { c.accent } else { c.ground }, 1.0);
            }
            Skin::Shade => rr(kit, x, r, 0x00_00_00, 0.42),
            _ => {
                rr(kit, x, r, c.ground, 0.92);
                edge(gfx::mix(c.ground, c.ink, 0.22), 1.0);
            }
        }
        if sel && !matches!(d.skin, Skin::Showcase | Skin::Stickers) {
            edge(c.accent, 0.9);
        }
        match bare.filter(|_| d.skin == Skin::Showcase) {
            Some(desk) => {
                rr(kit, view, pane_corner(d.skin), c.ground, 1.0);
                let (cx, cy) = ((view.l + view.r) / 2.0, (view.t + view.b) / 2.0);
                let shape = figure::of_desk(desk, view.h() * 0.36);
                let mut o: Outline = shape
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        let (x, y) = (cx + figure::angle(i).cos() * r, cy + figure::angle(i).sin() * r);
                        if i == 0 { Cmd::Move(x, y) } else { Cmd::Line(x, y) }
                    })
                    .collect();
                o.push(Cmd::Close);
                if let Some(g) = gfx::geometry(kit, &o, false).and_then(|g| g.cast::<ID2D1Geometry>().ok()) {
                    gfx::layer(kit, 1.0, Some(&g), picture);
                }
            }
            None => gfx::clip_rrect(kit, view, pane_corner(d.skin), picture),
        }
        if d.skin == Skin::Stickers {
            round_line(kit, view.grow(-1.5), pane_corner(d.skin) - 1.5, 1.5, d.line(), 1.0);
        }
    });
}

/// A workspace's number and name over its pane's left end, in the `room` px there are above it.
#[allow(clippy::too_many_arguments)]
pub fn tag(kit: &Kit, d: &Dress, text: &str, x: f32, foot: f32, pt: f32, room: f32, sel: bool, a: f32) {
    // The pane reaches five pixels over the plates' band.
    let h = (pt * 1.75).min(room - 7.0);
    if h < 13.0 {
        return;
    }
    let pt = pt.min(h / 1.6);
    let foot = foot - 6.0;
    let (number, name) = text.split_once(" · ").unwrap_or((text, ""));
    let (fat, thin) = (Font::new(d.face(), pt, 750), Font::new(d.face(), pt, 480));
    let (nw, tw) = (gfx::measure(kit, number, fat).0, if name.is_empty() { 0.0 } else { gfx::measure(kit, name, thin).0 + pt * 0.55 });
    let c = &d.c;
    let y = b(x, foot - h, (nw + tw + pt * 1.5).max(h), h);
    let on = sel && d.skin != Skin::Shade;
    let (fat_ink, ink) = match (d.skin, on) {
        (_, true) => (c.on, c.on),
        (Skin::Glass, _) => (c.ink, c.ink),
        (Skin::Shade, _) => (c.accent, c.ink),
        _ => (c.accent, c.ink),
    };
    let fat_ink = if d.skin == Skin::Stickers && !on { c.ink } else { fat_ink };
    let words = |dx: f32| {
        gfx::text(kit, number, b(y.l + dx, y.t, nw + 2.0, h), fat, Align::Start, fat_ink, 1.0);
        gfx::text(kit, name, b(y.l + dx + nw + pt * 0.55, y.t, tw + 2.0, h), thin, Align::Start, ink, if d.skin == Skin::Shade { 0.9 } else { 1.0 });
    };
    gfx::layer(kit, a, None, || match d.skin {
        // Words on the desktop, as everywhere in Shade.
        Skin::Shade => {
            gfx::text(kit, number, b(y.l + 4.0, y.t + 1.0, nw + 2.0, h), fat, Align::Start, 0x05_1A_2A, 0.5);
            gfx::text(kit, name, b(y.l + 4.0 + nw + pt * 0.55, y.t + 1.0, tw + 2.0, h), thin, Align::Start, 0x05_1A_2A, 0.5);
            words(4.0);
        }
        // The number is the flower's.
        Skin::Showcase => {
            petals(kit, y.l + h / 2.0, y.t + h / 2.0, h * 0.60, 9.0, 0.08, 0.0, if sel { c.accent } else { showcase::CARD });
            gfx::text(kit, number, b(y.l, y.t, h, h), fat, Align::Center, if sel { c.on } else { c.ink }, 1.0);
            gfx::text(kit, name, b(y.l + h * 1.25, y.t, tw + 2.0, h), thin, Align::Start, c.ink, 1.0);
        }
        _ => {
            if on {
                if d.skin == Skin::Stickers { chosen(kit, d, y, 1.0) } else { rr(kit, y, h / 2.0, c.accent, 1.0) }
            } else {
                body(kit, d, y, if d.skin == Skin::Stickers { 8.0 } else { h / 2.0 }, 1.0, true);
            }
            words((y.w() - nw - tw) / 2.0);
        }
    });
}

/// A column's plate: the shell's small body; the ink its words are written in comes back.
pub fn plate(kit: &Kit, d: &Dress, x: Box2, a: f32) -> u32 {
    let y = Box2::new(x.l + 1.0, x.t + 1.0, x.r - 1.0, x.b - 2.0);
    let c = &d.c;
    match d.skin {
        Skin::Glass => rr(kit, y, 9.5, 0x00_00_00, 0.30 * a),
        Skin::Shade => rr(kit, y, 9.5, 0x00_00_00, 0.45 * a),
        Skin::Showcase => rr(kit, y, 9.5, gfx::mix(showcase::CARD2, c.ink, 0.14), a),
        Skin::Stickers => {
            rr(kit, y, 6.0, d.line(), a);
            rr(kit, y.grow(-1.5), 4.5, stickers::page(look::is_night()).sheet, a);
        }
        _ => rr(kit, y, 9.5, gfx::mix(c.ground, c.ink, 0.13), a),
    }
    c.ink
}

/// What stands under a window's picture: a mat a little larger than it.
pub fn mat(kit: &Kit, d: &Dress, r: [f32; 4]) {
    let x = b(r[0], r[1], r[2], r[3]);
    match d.skin {
        Skin::Stickers => {
            rr(kit, Box2::new(x.l, x.t, x.r + 4.0, x.b + 4.0), 4.0, d.line(), 1.0);
            rr(kit, x.grow(2.0), 4.0, d.line(), 1.0);
        }
        Skin::Glass => rr(kit, x.grow(1.5), 4.0, 0xFF_FF_FF, 0.34),
        Skin::Shade => rr(kit, x.grow(1.5), 4.0, d.c.ink, 0.22),
        _ => rr(kit, x.grow(1.5), 4.0, gfx::mix(d.c.ground, d.c.ink, 0.30), 1.0),
    }
    kit.fill_rect(x.l, x.t, x.w(), x.h(), d.c.ground, 1.0);
}
