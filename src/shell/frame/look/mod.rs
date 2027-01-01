//! **The skins with an anatomy of their own** (ADR 0020): one painter each, on one small kit. It paints the
//! forms the skin has for drawers, each where the user stood it ([`P::place`], ADR 0024), and what an empty
//! desk is dressed with; the bands and their widgets are the shell's own painter's on the skin's bodies.
//!
//! A painter lays its picture out in logical pixels through [`P`], says what stands where with the
//! shell's own [`Hit`]s, and asks [`P::to`] where a thing that travels is now. What is open, the
//! keyboard, the readings and every action stay the shell's (`super`): nothing here decides.

mod drops;
mod glass;
mod notch;
mod shade;
pub(crate) mod showcase;
pub(crate) mod stickers;

pub use glass::{load_again, Stage};

use std::collections::HashMap;
use std::sync::Arc;

use windows::Win32::Graphics::Direct2D::ID2D1PathGeometry;

use super::gfx::{self, Align, Face, Font};
use super::panels::{Ctl, Level};
use super::{drawers_paint, paint as host, Hit, LocalTime, Mon, Slider, State};
use crate::model::drawers::Kind;
use crate::model::frame::{Box2, Cmd, Outline};
use crate::model::shell_config::Side;
use crate::model::shell_layout::{self, Layout};
use crate::model::skin::{Own, Skin};
use crate::model::spring::Spring;
use crate::shell::bar_data::{self, Data, Media};
use crate::shell::frame::sys_link::{self, Pixels};
use crate::shell::paint::Kit;

/// Passes its mark once and settles: a body that opens.
pub const BOUNCE: (f32, f32) = (190.0, 0.62);
/// Settles without passing: what closes, what follows a hand.
pub const SOFT: (f32, f32) = (230.0, 0.92);
/// A small thing under the pointer.
pub const QUICK: (f32, f32) = (560.0, 0.70);

/// Fractions travel in units where half of one is not seen ([`Spring`]).
const FINE: f32 = 256.0;

/// What of a monitor's shell outlives a frame.
#[derive(Default)]
pub struct Look {
    /// Each with the time it was last stepped at: a frame has two passes, and a thing in both moves once.
    springs: HashMap<(&'static str, u32), (Spring<1>, f64)>,
    /// Since when a thing waited for holds ([`P::held`]).
    since: HashMap<&'static str, f64>,
    /// The showcase's rays.
    pub rays: Vec<Spring<1>>,
    rays_at: f64,
    /// The showcase's ground stands over the windows too: a panel was asked for over them.
    lid: bool,
    pub last: f64,
    dt: f32,
    /// Something has not arrived, or something live is shown.
    pub moving: bool,
    /// Something has not arrived: every frame of it is wanted, where a thing merely live is content with half.
    pub springing: bool,
    /// The sound was asked for in the last frame.
    pub hears: bool,
    pub tab: usize,
    /// The desktop as it was when the panel over it came out, blurred, and the wallpaper's blur.
    shot: Option<Small>,
    wall: Option<Small>,
}

/// A blurred picture at a quarter of its size, and the part of the monitor it is of (its pixels).
#[derive(Clone)]
pub struct Small {
    pub at: Box2,
    pub w: u32,
    pub h: u32,
    pub px: Arc<Vec<u8>>,
    pub key: String,
}

/// **One frame of one monitor**, in logical pixels.
pub struct P<'a> {
    pub kit: &'a Kit,
    pub st: &'a State,
    pub m: &'a Mon,
    pub look: &'a mut Look,
    pub s: f32,
    pub w: f32,
    pub h: f32,
    pub now: f64,
    pub c: Own,
    pub d: Data,
    dt: f32,
    still: bool,
    /// Nothing of this pass is on the screen yet: what it shows comes in, it is not found there.
    arriving: bool,
    hits: Vec<(Box2, Hit)>,
    /// Where it takes the mouse, and what it painted on.
    region: Vec<Box2>,
    painted: Vec<Box2>,
    /// The desktop inside the edges, device px.
    hole: Box2,
    /// Where the forms it was asked for rest, device px.
    rests: Vec<(Kind, Box2)>,
}

pub fn b(l: f32, t: f32, w: f32, h: f32) -> Box2 {
    Box2::new(l, t, l + w, t + h)
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

impl<'a> P<'a> {
    // -------------------------------------------------------------------------- motion

    /// Where `id` (the `n`th of its name) is now on its way to `to`. The first time it is asked, it is there.
    pub fn to(&mut self, id: &'static str, n: usize, to: f32, feel: (f32, f32)) -> f32 {
        self.from(id, n, to, to, feel)
    }

    /// [`P::to`] for a thing that starts from `from` when it is first seen.
    pub fn from(&mut self, id: &'static str, n: usize, from: f32, to: f32, feel: (f32, f32)) -> f32 {
        let (s, at) = self.look.springs.entry((id, n as u32)).or_insert_with(|| (Spring::new([from], [from], feel), f64::NAN));
        if self.still {
            s.snap([to]);
        } else {
            s.aim([to], feel);
            if !s.settled() && std::mem::replace(at, self.now) != self.now {
                s.step(self.dt);
            }
        }
        self.look.springing |= !s.settled();
        self.look.moving |= !s.settled();
        s.pos()[0]
    }

    /// [`P::to`] for a share of one.
    pub fn frac(&mut self, id: &'static str, n: usize, to: f32, feel: (f32, f32)) -> f32 {
        self.to(id, n, to * FINE, feel) / FINE
    }

    /// [`P::frac`] for a reading: it glides to a value far off, and one a few points away - every second
    /// one of an idle machine - is simply there. A glide is a hundred frames, and no eye follows that one.
    /// (For a panel, which is open a moment; an empty desk's readings never glide.)
    pub fn gauge(&mut self, id: &'static str, n: usize, to: f32, feel: (f32, f32)) -> f32 {
        const NEAR: f32 = 0.06 * FINE;
        if let Some((s, _)) = self.look.springs.get_mut(&(id, n as u32)).filter(|(s, _)| s.settled() && (s.pos()[0] - to * FINE).abs() < NEAR) {
            s.snap([to * FINE]);
        }
        self.frac(id, n, to, feel)
    }

    /// 0 to 1 as `on` holds, travelling.
    pub fn yes(&mut self, id: &'static str, n: usize, on: bool, feel: (f32, f32)) -> f32 {
        let to = on as u8 as f32 * FINE;
        self.from(id, n, if self.arriving { 0.0 } else { to }, to, feel) / FINE
    }

    /// Something live is on the picture: the next frame is wanted.
    pub fn live(&mut self) {
        self.look.moving |= !self.still;
    }

    /// A box on its way to `x`, its sides one spring each.
    pub fn body(&mut self, id: &'static str, x: Box2, feel: (f32, f32)) -> Box2 {
        let (l, t, w, h) = (self.to(id, 0, x.l, feel), self.to(id, 1, x.t, feel), self.to(id, 2, x.w(), feel), self.to(id, 3, x.h(), feel));
        b(l, t, w.max(0.0), h.max(0.0))
    }

    /// Whether the pointer is in `x` (and in no drawer over it).
    pub fn over(&self, x: Box2) -> bool {
        self.m.pointer.is_some_and(|(a, c)| x.contains(a / self.s, c / self.s))
    }

    /// Whether `on` has held for `ms`.
    pub fn held(&mut self, id: &'static str, on: bool, ms: f64) -> bool {
        if self.still {
            return on;
        }
        if !on {
            self.look.since.remove(id);
            return false;
        }
        let since = *self.look.since.entry(id).or_insert(self.now);
        let done = self.now - since >= ms;
        if !done {
            self.live();
        }
        done
    }

    /// Whether the drawer `k` is out.
    pub fn open(&self, k: Kind) -> bool {
        self.m.drawers.get(k).is_open()
    }

    /// The desktop inside the edges.
    pub fn free(&self) -> Box2 {
        Box2::new(self.hole.l / self.s, self.hole.t / self.s, self.hole.r / self.s, self.hole.b / self.s)
    }

    /// The edge the user stood `k` on.
    pub fn side(&self, k: Kind) -> Side {
        self.m.drawers.edge(k)
    }

    /// **Where the drawer `k` rests**, `w` by `h`: in the zone of the edge the user gave it, `gap` off the edge
    /// and off the desktop's other sides.
    pub fn place(&mut self, k: Kind, w: f32, h: f32, gap: f32) -> Box2 {
        let l = Layout { edges: [None; 4], hole: self.free().grow(-gap), rounding: 0.0, smoothing: 0.0, reserve: [0.0; 4] };
        let x = shell_layout::fixed_rest_in(&l, self.side(k), self.m.drawers.zone(k), w, h);
        let at = self.px(&x);
        self.rests.push((k, at));
        x
    }

    /// `x` moved back toward the edge `k` comes out of by `d`.
    pub fn back(&self, k: Kind, x: Box2, d: f32) -> Box2 {
        let (dx, dy) = match self.side(k) {
            Side::Top => (0.0, -d),
            Side::Bottom => (0.0, d),
            Side::Left => (-d, 0.0),
            Side::Right => (d, 0.0),
        };
        Box2::new(x.l + dx, x.t + dy, x.r + dx, x.b + dy)
    }

    /// What the widgets in the zone `k` comes out of stand on, if there are any: where it grows from.
    pub fn seat(&self, k: Kind) -> Option<Box2> {
        let (side, zone) = (self.side(k), self.m.drawers.zone(k));
        let slots = crate::shell::widgets::preset::hits(self.m.id).0;
        let x = slots.iter().filter(|s| s.side == side && s.zone == zone).map(|s| s.at).reduce(|a, b| Box2::new(a.l.min(b.l), a.t.min(b.t), a.r.max(b.r), a.b.max(b.b)))?;
        Some(Box2::new(x.l / self.s, x.t / self.s, x.r / self.s, x.b / self.s))
    }

    /// **The messages that are up**, the newest first, one under another `gap` apart: `high` each, and one opened
    /// by a press as much higher as its whole text takes.
    // shortcut: the five newest; a scrolling list when more than that come within their five seconds.
    pub fn letters(&mut self, high: f32, gap: f32, feel: (f32, f32)) -> Vec<Letter> {
        let list = self.notes();
        self.look.springs.retain(|k, _| !k.0.starts_with("note.") || list.iter().any(|n| n.id as u32 == k.1));
        let mut y = 0.0;
        list.into_iter()
            .take(5)
            .map(|n| {
                let h = high + if n.expanded { WHOLE } else { 0.0 };
                let l = Letter { come: self.from("note.in", n.id as usize, 0.0, FINE, feel) / FINE, x: n.drag / self.s, y: self.to("note.y", n.id as usize, y, SOFT), h, n };
                y += h + gap;
                l
            })
            .collect()
    }

    /// What a message says: one line, or all of it where it was opened.
    pub fn says(&self, l: &Letter, x: Box2, (face, size, weight): (Face, f32, u16), rgb: u32, a: f32) {
        let x = if l.n.expanded { Box2::new(x.l, x.t + 2.0, x.r, x.b + WHOLE) } else { x };
        gfx::text_ex(self.kit, &l.n.body, self.px(&x), Font::new(face, size * self.s, weight), Align::Start, rgb, a, l.n.expanded);
    }

    // -------------------------------------------------------------------------- the picture

    fn px(&self, x: &Box2) -> Box2 {
        Box2::new(x.l * self.s, x.t * self.s, x.r * self.s, x.b * self.s)
    }

    /// `x` is painted on.
    pub fn mark(&mut self, x: Box2) {
        let p = self.px(&x);
        self.painted.push(p);
    }

    /// `x` takes the mouse (and is painted on).
    pub fn solid(&mut self, x: Box2) {
        let p = self.px(&x);
        self.region.push(p);
        self.painted.push(p.grow(2.0));
        self.hits.push((p, Hit::Inert));
    }

    /// A click in `x` is `hit`; whether the pointer is on it.
    pub fn hit(&mut self, x: Box2, hit: Hit) -> bool {
        let over = self.m.hover.as_ref() == Some(&hit);
        let p = self.px(&x);
        self.hits.push((p, hit));
        over
    }

    pub fn rr(&self, x: Box2, r: f32, rgb: u32, a: f32) {
        gfx::fill_rrect(self.kit, self.px(&x), r.min(x.w() / 2.0).min(x.h() / 2.0) * self.s, rgb, a);
    }
    pub fn stroke(&self, x: Box2, r: f32, w: f32, rgb: u32, a: f32) {
        gfx::stroke_rrect(self.kit, self.px(&x), r.min(x.w() / 2.0).min(x.h() / 2.0) * self.s, w * self.s, rgb, a);
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, rgb: u32, a: f32) {
        gfx::fill_circle(self.kit, x * self.s, y * self.s, r * self.s, rgb, a);
    }
    pub fn ring(&self, x: f32, y: f32, r: f32, share: f32, w: f32, rgb: u32, a: f32) {
        gfx::arc(self.kit, x * self.s, y * self.s, r * self.s, -90.0, 360.0 * share.clamp(0.0, 0.9999), w * self.s, rgb, a);
    }
    pub fn bar(&self, x0: f32, y0: f32, x1: f32, y1: f32, w: f32, rgb: u32, a: f32) {
        gfx::line(self.kit, x0 * self.s, y0 * self.s, x1 * self.s, y1 * self.s, w * self.s, rgb, a, true);
    }
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, s: &str, x: Box2, (face, size, weight): (Face, f32, u16), align: Align, rgb: u32, a: f32) {
        gfx::text(self.kit, s, self.px(&x), Font::new(face, size * self.s, weight), align, rgb, a);
    }
    pub fn wide(&self, s: &str, (face, size, weight): (Face, f32, u16)) -> f32 {
        gfx::measure(self.kit, s, Font::new(face, size * self.s, weight)).0 / self.s
    }
    pub fn ico(&self, name: &str, x: f32, y: f32, size: f32, rgb: u32, filled: bool) {
        gfx::icon_ex(self.kit, name, x * self.s, y * self.s, size * self.s, rgb, 1.0, filled);
    }
    pub fn pic(&self, key: &str, p: &Pixels, x: Box2, r: f32) {
        // Cut to cover: a cover is square, a frame may not be.
        let (pw, ph) = (p.0 as f32, p.1 as f32);
        let k = (x.w() / pw).max(x.h() / ph);
        let (cx, cy) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
        let all = Box2::new(cx - pw * k / 2.0, cy - ph * k / 2.0, cx + pw * k / 2.0, cy + ph * k / 2.0);
        self.within(x, r, || gfx::image(self.kit, key, p.0, p.1, &p.2, self.px(&all), 1.0, None));
    }
    /// `draw` cut to a rounded box.
    pub fn within(&self, x: Box2, r: f32, draw: impl FnOnce()) {
        gfx::clip_rrect(self.kit, self.px(&x), r.min(x.w() / 2.0).min(x.h() / 2.0) * self.s, draw);
    }
    pub fn shape(&self, o: &Outline) -> Option<ID2D1PathGeometry> {
        let k = self.s;
        let o: Outline = o
            .iter()
            .map(|c| match *c {
                Cmd::Move(x, y) => Cmd::Move(x * k, y * k),
                Cmd::Line(x, y) => Cmd::Line(x * k, y * k),
                Cmd::Arc { x, y, r, cw } => Cmd::Arc { x: x * k, y: y * k, r: r * k, cw },
                Cmd::Close => Cmd::Close,
            })
            .collect();
        gfx::geometry(self.kit, &o, false)
    }
    pub fn poly(&self, pts: &[(f32, f32)], rgb: u32, a: f32) {
        let mut o: Outline = pts.iter().enumerate().map(|(i, p)| if i == 0 { Cmd::Move(p.0, p.1) } else { Cmd::Line(p.0, p.1) }).collect();
        o.push(Cmd::Close);
        if let Some(g) = self.shape(&o) {
            gfx::fill_geometry(self.kit, &g, rgb, a);
        }
    }
    /// A soft dark light under `x`, `drop` below it.
    pub fn shade(&mut self, x: Box2, r: f32, blur: f32, drop: f32, a: f32) {
        let mut o = Outline::new();
        crate::model::frame::rounded(&mut o, &Box2::new(x.l, x.t + drop, x.r, x.b + drop), r.min(x.w() / 2.0).min(x.h() / 2.0));
        let area = x.grow(blur * 2.0 + drop);
        let screen = b(0.0, 0.0, self.w, self.h);
        if a > 0.0 {
            gfx::shadow(self.kit, gfx::key_of(&[&o], &[self.s, blur, a]), || self.shape(&o), self.px(&area.intersect(&screen)), blur * self.s, 0, a);
        }
        self.mark(area);
    }

    /// `f` drawn at `a` of its strength, grown or shrunk by `k` round (`ox`, `oy`).
    pub fn scene(&mut self, a: f32, k: f32, ox: f32, oy: f32, f: impl FnOnce(&mut Self)) {
        if a <= 0.004 {
            return;
        }
        let kit = self.kit;
        let (ox, oy) = (ox * self.s, oy * self.s);
        // What is still on its way takes no click.
        let from = self.hits.len();
        let ink = self.painted.len();
        gfx::layer(kit, a.min(1.0), None, || gfx::transformed(kit, 0.0, 0.0, k, ox, oy, || f(self)));
        if a < 0.6 {
            self.hits.truncate(from);
        }
        self.reach(ink, (ox, oy), (k - 1.0).max(0.0));
    }

    /// [`P::scene`] of one of many things that fly in at once, all it draws within `area`
    /// ([`gfx::pictured`]); inside no clip and no other scene.
    #[allow(clippy::too_many_arguments)]
    pub fn flight(&mut self, id: (&'static str, usize), area: Box2, a: f32, k: f32, ox: f32, oy: f32, f: &dyn Fn(&mut Self)) {
        if a <= 0.004 {
            return;
        }
        let (kit, from, ink) = (self.kit, self.hits.len(), self.painted.len());
        let (whole, about) = (self.px(&area), (ox * self.s, oy * self.s));
        if (k - 1.0).abs() < 1e-3 || !gfx::pictured(kit, id, whole, a.min(1.0), k, about, &mut || f(self)) {
            kit.drop_canvas(id);
            return self.scene(a, k, ox, oy, |p| f(p));
        }
        if a < 0.6 {
            self.hits.truncate(from);
        }
        self.reach(ink, about, (k - 1.0).max(0.0));
    }

    /// What was painted since `from` was turned or grown round a point (device px): it may stand further out,
    /// by `share` of how far from there it is.
    fn reach(&mut self, from: usize, (ox, oy): (f32, f32), share: f32) {
        for x in &mut self.painted[from..] {
            let far = (ox - x.l).abs().max((x.r - ox).abs()).hypot((oy - x.t).abs().max((x.b - oy).abs()));
            *x = x.grow(far * share);
        }
    }

    /// How much larger what fills the screen is drawn on a roomy one: a panel made for 1700 logical pixels
    /// is lost in the middle of 2560. The bands keep their size, which the windows are kept out of.
    pub fn roomy(&self) -> f32 {
        (self.w / 1707.0).min(self.h / 960.0).clamp(1.0, 1.5)
    }

    /// [`P::roomy`] for forms the largest of which takes `w` by `h` with its air: smaller on a screen it would not
    /// stand whole on. Never nothing: a picture of a screen may have no room between its edges at all.
    pub fn fit(&self, w: f32, h: f32) -> f32 {
        self.roomy().min(self.free().w() / w).min(self.free().h() / h).max(0.1)
    }

    /// `f` drawn in a logical pixel `k` times as large.
    pub fn zoom(&mut self, k: f32, f: impl FnOnce(&mut Self)) {
        let (s, w, h) = (self.s, self.w, self.h);
        (self.s, self.w, self.h) = (s * k, w / k, h / k);
        f(self);
        (self.s, self.w, self.h) = (s, w, h);
    }

    /// `f` drawn turned by `deg` round (`ox`, `oy`).
    pub fn tilt(&mut self, deg: f32, ox: f32, oy: f32, f: impl FnOnce(&mut Self)) {
        let (x, y) = (ox * self.s, oy * self.s);
        let ink = self.painted.len();
        gfx::turned(self.kit, deg, 1.0, (0.0, 0.0), (x, y), || f(self));
        self.reach(ink, (x, y), deg.to_radians().sin().abs());
    }

    // -------------------------------------------------------------------------- what is behind

    /// The wallpaper's blur, the whole monitor.
    pub fn wall(&mut self) -> Option<Small> {
        let key = crate::shell::overview_ui::wallpaper().map(|p| p.0).unwrap_or_default();
        let (w, h) = (self.m.w as u32, self.m.h as u32);
        if self.look.wall.as_ref().is_none_or(|x| x.key != format!("wall:{}:{key}", self.m.id.0) || x.at.r != w as f32) {
            let mut s = crate::shell::skin::wall_small(w, h, self.s);
            s.key = format!("wall:{}:{key}", self.m.id.0);
            self.look.wall = Some(s);
        }
        self.look.wall.clone()
    }

    /// The desktop under `x`, blurred, as it was the moment `on` became so.
    pub fn behind(&mut self, on: bool, gone: bool, x: Box2) -> Option<Small> {
        if self.m.id == crate::shell::mock::MOCK_MONITOR {
            // The configurator's picture has no screen behind it.
            return if on { self.wall() } else { None };
        }
        if on && self.look.shot.is_none() {
            let at = self.px(&x).intersect(&Box2::new(0.0, 0.0, self.m.w as f32, self.m.h as f32));
            self.look.shot = crate::shell::skin::screen_small((self.m.w as u32, self.m.h as u32), self.s, (self.m.bounds.left, self.m.bounds.top), at).map(|mut s| {
                s.key = format!("shot{}@{}", self.m.id.0, self.now);
                s
            });
        }
        if !on && gone {
            self.look.shot = None;
        }
        self.look.shot.clone()
    }

    /// A blurred picture laid where it was taken, inside `g`.
    pub fn glass(&self, p: &Small, g: &ID2D1PathGeometry, a: f32) {
        use windows::core::Interface;
        let Ok(g) = g.cast::<windows::Win32::Graphics::Direct2D::ID2D1Geometry>() else { return };
        gfx::layer(self.kit, a, Some(&g), || gfx::image(self.kit, &p.key, p.w, p.h, &p.px, p.at, 1.0, None));
    }

    // -------------------------------------------------------------------------- what is shown

    pub fn time(&self) -> LocalTime {
        super::local_time()
    }

    pub fn media(&self) -> Option<Media> {
        self.d.media.clone().flatten()
    }

    /// Played so far, 0 to 1.
    pub fn played(&self) -> f32 {
        self.media().and_then(|m| Some((m.position? / m.length.filter(|l| *l > 0.0)?) as f32)).unwrap_or(0.0).clamp(0.0, 1.0)
    }

    /// The track's cover; a plate with a note where there is none.
    pub fn cover(&self, x: Box2, r: f32) {
        match sys_link::cover() {
            Some(p) => {
                let key = format!("cover:{:p}", Arc::as_ptr(&p.2));
                self.pic(&key, &p, x, r);
            }
            None => {
                self.rr(x, r, gfx::mix(self.c.ground, self.c.accent, 0.32), 1.0);
                self.ico("music_note", (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, x.h().min(x.w()) * 0.42, self.c.ink, true);
            }
        }
    }

    pub fn avatar(&self, x: Box2, r: f32) {
        match sys_link::avatar(&self.st.settings.avatar) {
            Some(p) => {
                let key = format!("me:{:p}", Arc::as_ptr(&p.2));
                self.pic(&key, &p, x, r);
            }
            None => {
                self.rr(x, r, self.c.accent, 1.0);
                let n = sys_link::user_name().chars().next().unwrap_or('N').to_uppercase().to_string();
                self.text(&n, x, (Face::Rubik, x.h() * 0.46, 600), Align::Center, self.c.on, 1.0);
            }
        }
    }

    /// A line that waves as far as the track has played, and runs straight on.
    /// `runs`: it moves with the music, which costs a frame every frame; at rest it stands.
    #[allow(clippy::too_many_arguments)]
    pub fn wave(&mut self, x0: f32, x1: f32, y: f32, amp: f32, rgb: u32, rest: u32, runs: bool) {
        let playing = self.media().is_some_and(|m| m.playing);
        let amp = amp * self.yes("wave.on", 0, playing, SOFT);
        let mid = lerp(x0, x1, self.played().max(0.04));
        let run = if playing && runs { (self.now / 180.0 % 6283.0) as f32 } else { 0.0 };
        let n = ((mid - x0) / 2.0).max(1.0) as usize;
        let at = |i: usize| {
            let x = lerp(x0, mid, i as f32 / n as f32);
            (x, y + (x * 0.30 - run).sin() * amp)
        };
        (0..n).for_each(|i| {
            let (p, q) = (at(i), at(i + 1));
            self.bar(p.0, p.1, q.0, q.1, 2.6, rgb, 1.0)
        });
        if mid + 7.0 < x1 {
            self.bar(mid + 7.0, y, x1, y, 2.6, rest, 1.0);
        }
        if playing && runs {
            self.live();
        }
        self.seeks(b(x0, y - 10.0, x1 - x0, 20.0));
    }

    /// The track's line in `x`: pressed or dragged, it plays from there.
    pub fn seeks(&mut self, x: Box2) {
        if self.media().is_some_and(|m| crate::shell::frame::panels::seek(&m).is_some()) {
            let at = self.px(&x);
            self.hit(x, Hit::Level(Level::Track, at));
        }
    }

    /// The sound now, `n` bars of it, 0 to 1.
    pub fn sound(&mut self, n: usize) -> Vec<f32> {
        self.look.hears = true;
        let v = sys_link::visualiser();
        if v.is_empty() || v.iter().all(|x| *x <= 0.001) {
            return vec![0.0; n];
        }
        self.live();
        (0..n)
            .map(|i| {
                let t = i as f32 / n.max(2) as f32 * (v.len() - 1) as f32;
                let k = t as usize;
                lerp(v[k], v[(k + 1).min(v.len() - 1)], t.fract()).clamp(0.0, 1.0)
            })
            .collect()
    }

    /// The month's days by week from Monday (0: no day), and today.
    pub fn month(&self) -> (Vec<u32>, u32) {
        let t = self.time();
        (weeks(t.year as i32, t.month), t.day)
    }

    /// **The dashboard's calendar** in `x`: the month's name, the days of the week, the weeks. The wheel turns it
    /// to another month. `mark` draws what today stands on, about a point; `size` is the days'.
    pub fn calendar(&mut self, x: Box2, (face, size): (Face, f32), (ink, dim, on): (u32, u32, u32), mark: impl Fn(&P, f32, f32)) {
        self.hit(x, Hit::Calendar);
        let t = self.time();
        let at = t.year as i32 * 12 + t.month as i32 - 1 + self.m.month_offset;
        let (year, month) = (at.div_euclid(12), at.rem_euclid(12) as u32 + 1);
        let name = MONTHS[month as usize - 1];
        let name = if year == t.year as i32 { name.to_string() } else { format!("{name} {year}") };
        self.text(&name, b(x.l + 4.0, x.t, x.w() - 8.0, 24.0), (face, size + 1.0, 650), Align::Start, ink, 1.0);
        let days = weeks(year, month);
        let (w, h) = (x.w() / 7.0, (x.h() - 45.0) / (days.len() / 7) as f32);
        for (i, d) in WEEK.iter().enumerate() {
            self.text(d, b(x.l + i as f32 * w, x.t + 25.0, w, 20.0), (face, size - 1.0, 500), Align::Center, dim, 1.0);
        }
        for (i, d) in days.into_iter().enumerate().filter(|v| v.1 > 0) {
            let q = b(x.l + (i % 7) as f32 * w, x.t + 45.0 + (i / 7) as f32 * h, w, h);
            let today = self.m.month_offset == 0 && d == t.day;
            if today {
                mark(self, q.l + w / 2.0, q.t + h / 2.0);
            }
            self.text(&d.to_string(), q, (face, size, if today { 750 } else { 450 }), Align::Center, if today { on } else { ink }, 1.0);
        }
    }

    /// The workspaces of this monitor: whether each is shown, and its windows' programs with a window to land on.
    pub fn desks(&self) -> Vec<Desk> {
        let Some(s) = self.st.snaps.iter().find(|s| s.monitor == self.m.id) else { return Vec::new() };
        s.pills
            .iter()
            .map(|p| Desk {
                label: p.label.clone(),
                active: p.active,
                apps: p
                    .columns
                    .iter()
                    .map(|c| match c {
                        crate::model::bar::Pip::Same { exe, window, .. } => (exe.clone().unwrap_or_default(), *window),
                        crate::model::bar::Pip::Mixed { exes, window, .. } => (exes.first().cloned().flatten().unwrap_or_default(), *window),
                    })
                    .collect(),
            })
            .collect()
    }

    /// No column stands on the workspace shown. What floats over it or sticks to the screen stands over the
    /// empty desk's shell as over the wallpaper.
    pub fn empty_desk(&self) -> bool {
        self.st.settings.shell.desk && self.st.snaps.iter().find(|s| s.monitor == self.m.id).is_some_and(|s| s.pills.iter().any(|p| p.active && p.columns.is_empty()))
    }

    /// The focused window's title.
    pub fn title(&self) -> &str {
        &self.st.focus_title
    }

    /// A program's icon by its executable.
    pub fn exe(&self, exe: &str, x: Box2) {
        match crate::shell::icons::icon_for(exe) {
            Some((w, h, px)) => gfx::image(self.kit, &format!("exe:{exe}"), w as u32, h as u32, &px, self.px(&x), 1.0, None),
            None => self.ico("web_asset", (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, x.h() * 0.9, self.c.ink, false),
        }
    }

    /// The switches a quick panel has: glyph, name, what it says, whether it is on, what a click does.
    pub fn switches(&self) -> Vec<Switch> {
        let d = &self.d;
        let mut v = Vec::new();
        let mut add = |icon, name, note: String, on: Option<bool>, act| {
            if let Some(on) = on {
                v.push(Switch { icon, name, note, on, act });
            }
        };
        let net = d.network.clone().flatten().unwrap_or_default();
        add("wifi", "Wi-Fi", net, d.wifi.flatten(), Ctl::Wifi);
        let bt = sys_link::bt_devices().into_iter().find(|x| x.connected).map(|x| x.name).unwrap_or_default();
        add("bluetooth", "Bluetooth", bt, d.bluetooth.flatten(), Ctl::Bluetooth);
        add("bedtime", "Night light", String::new(), d.night_light, Ctl::NightLight);
        add("do_not_disturb_on", "Quiet", String::new(), d.dnd, Ctl::Dnd);
        add("mic", "Microphone", String::new(), d.mic.map(|m| !m.1), Ctl::MicMute);
        add("volume_up", "Sound", String::new(), d.volume.map(|m| !m.1), Ctl::Mute);
        v
    }

    pub fn level(&self, l: Level) -> f32 {
        drawers_paint::slider_value(if l == Level::Brightness { Slider::Brightness } else { Slider::Volume })
    }

    /// (The configurator's picture has all a drawer may have: nothing is read for one not placed yet.)
    pub fn has_brightness(&self) -> bool {
        self.d.brightness.flatten().is_some() || self.m.id == crate::shell::mock::MOCK_MONITOR
    }

    /// **What the volume display has on it**, in whatever form: a notice, or a slider for the volume and one for
    /// the brightness where a monitor has it, and the brightness by the hour when that was asked for.
    pub fn osd(&self) -> Osd {
        let notice = super::notice(self.m);
        let both = [(Slider::Volume, Level::Volume), (Slider::Brightness, Level::Brightness)];
        let n = if notice.is_some() { 0 } else { 1 + self.has_brightness() as usize };
        let levels: Vec<_> = both.into_iter().take(n).map(|(s, l)| (s, l, drawers_paint::slider_glyph(s), self.level(l))).collect();
        Osd { schedule: self.m.schedule_open && levels.len() > 1, notice, levels }
    }

    /// The button beside the brightness that brings its schedule, about (`x`, `y`): `body` and `ink` of it.
    pub fn timer(&mut self, x: f32, y: f32, (body, a): (u32, f32), ink: u32) {
        let over = self.hit(b(x - 15.0, y - 15.0, 30.0, 30.0), Hit::BrightnessSchedule);
        self.dot(x, y, 15.0, body, a + if over { 0.10 } else { 0.0 });
        self.ico("schedule", x, y, 17.0, ink, false);
    }

    /// The brightness by the hour in `x` ([`SCHEDULE`]): the plain shell's own, in this skin's face and ink.
    pub fn schedule(&mut self, x: Box2) {
        let colours = crate::shell::bar::style_now().1;
        let (kit, skin, at) = (self.kit, self.st.settings.skin, self.px(&x));
        let hits = crate::shell::skin::dressed(skin, colours, || {
            let mut ctx = host::Ctx { kit, c: host::amber_scheme(self.st.scheme, &colours), s: self.s, now: self.now, dx: 0.0, dy: 0.0, hits: Vec::new(), hover: self.m.hover.clone(), live: true };
            drawers_paint::schedule(&mut ctx, at);
            ctx.hits
        });
        self.hits.extend(hits);
    }

    /// The launcher's rows for what is typed: a name, a line under it, its picture.
    pub fn rows(&self) -> Vec<Row> {
        use crate::model::launcher::Item;
        let apps = crate::shell::apps::apps();
        super::launcher_ui::rows(self.st)
            .into_iter()
            .map(|it| match it {
                Item::App(k) => Row { name: apps[k].name.clone(), note: apps[k].detail.clone(), app: Some(apps[k].id.clone()), icon: "apps" },
                Item::Action(a) => Row { name: a.name().into(), note: a.description().into(), app: None, icon: a.icon() },
                Item::Calc(Ok(v)) => Row { name: crate::model::launcher::format(v), note: "Enter copies the result".into(), app: None, icon: "function" },
                Item::Calc(Err(e)) => Row { name: "--".into(), note: e, app: None, icon: "function" },
            })
            .collect()
    }

    pub fn row_icon(&self, r: &Row, x: Box2, rgb: u32) {
        let px = (x.h() * self.s).round() as u32;
        match r.app.as_ref().and_then(|id| crate::shell::apps::icon(id, px).map(|p| (id, p))) {
            Some((id, (w, h, p))) => gfx::image(self.kit, &format!("app:{id}:{px}"), w, h, &p, self.px(&x), 1.0, None),
            None => self.ico(r.icon, (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, x.h() * 0.8, rgb, false),
        }
    }

    /// What is typed with its caret, or what to type; at its end a word on the row that is chosen, and the cross
    /// that empties it.
    pub fn field(&mut self, x: Box2, f: (Face, f32, u16), ink: u32, dim: u32) {
        let q = &self.st.launcher.query;
        let m = (x.t + x.b) / 2.0;
        let typed = if q.is_empty() { 0.0 } else { self.wide(q, f).min(x.w() - 24.0) };
        if q.is_empty() {
            self.text("Search, or > for commands", x, f, Align::Start, dim, 1.0);
        } else {
            self.text(q, Box2::new(x.l, x.t, x.r - 24.0, x.b), f, Align::Start, ink, 1.0);
            let note = self.rows().into_iter().nth(self.st.launcher.selected).map(|r| r.note).unwrap_or_default();
            let small = (f.0, f.1 * 0.8, 450);
            let room = Box2::new(x.l + typed + 16.0, x.t, x.r - 30.0, x.b);
            if room.w() > 90.0 {
                self.text(&note, room, small, Align::End, dim, 1.0);
            }
            self.hit(b(x.r - 24.0, m - 14.0, 28.0, 28.0), Hit::LauncherClear);
            self.ico("close", x.r - 10.0, m, 17.0, dim, false);
        }
        if (self.now / 530.0) as i64 % 2 == 0 {
            let at = x.l + typed + 1.5;
            self.bar(at, m - f.1 * 0.55, at, m + f.1 * 0.55, 1.6, ink, 1.0);
        }
        self.live();
    }

    /// The power verbs, as the shell has them: glyph, name; the `n`th is [`Hit::SessionButton`]`(n)`.
    pub fn verbs(&self) -> [(&'static str, &'static str); 4] {
        super::drawers_paint::SESSION
    }

    /// The notifications that are not over: the newest first.
    pub fn notes(&self) -> Vec<super::notifs::Notif> {
        let mut v = super::notifs::list();
        v.retain(|n| !n.leaving);
        v
    }

    pub fn weather(&self) -> Option<sys_link::Weather> {
        sys_link::weather()
    }

    /// The hour and minute, and the day written out.
    pub fn date(&self) -> String {
        let t = self.time();
        format!("{}, {} {}", DAYS[t.weekday as usize % 7], t.day, MONTHS[(t.month as usize + 11) % 12])
    }
    pub fn clock(&self) -> String {
        let t = self.time();
        format!("{:02}:{:02}", t.hour, t.minute)
    }
}

pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEK: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];

/// A month's days by week from Monday; 0: no day.
fn weeks(year: i32, month: u32) -> Vec<u32> {
    let lead = (super::weekday(year, month, 1) + 6) % 7;
    let n = super::days_in_month(year, month);
    (0..(lead + n).div_ceil(7) * 7).map(|i| if i < lead || i >= lead + n { 0 } else { i - lead + 1 }).collect()
}

/// How much higher a message stands with its whole text.
const WHOLE: f32 = 54.0;

/// A message where it stands among the others ([`P::letters`]).
pub struct Letter {
    pub n: super::notifs::Notif,
    /// How far it has come in, 0 to 1 and a little past it.
    pub come: f32,
    /// How far a hand has pulled it aside, how far under the first one it is, its height.
    x: f32,
    y: f32,
    pub h: f32,
}

impl Letter {
    /// Its place on a column of them that starts in `all`'s corner.
    pub fn at(&self, all: Box2) -> Box2 {
        b(all.l + self.x, all.t + self.y, all.w(), self.h)
    }
}

/// The height of a column of messages.
pub fn column(list: &[Letter], gap: f32) -> f32 {
    list.iter().map(|l| l.h + gap).sum::<f32>() - gap
}

/// The volume display ([`P::osd`]).
pub struct Osd {
    pub notice: Option<(&'static str, String)>,
    /// A slider, the level it sets, its glyph, how full it is.
    pub levels: Vec<(Slider, Level, &'static str, f32)>,
    pub schedule: bool,
}

impl Osd {
    /// The height of its lines, `row` each, with the schedule under them.
    pub fn deep(&self, row: f32) -> f32 {
        self.levels.len().max(1) as f32 * row + if self.schedule { SCHEDULE.1 } else { 0.0 }
    }
}

/// What the brightness by the hour takes.
pub const SCHEDULE: (f32, f32) = (290.0, 362.0);

/// The pages of a dashboard that has them (Notch).
pub const TABS: usize = 3;

/// The stickers' night: `None` until the hand says, and then by the clock.
static NIGHT: std::sync::Mutex<Option<bool>> = std::sync::Mutex::new(None);

pub fn is_night() -> bool {
    let h = super::local_time().hour;
    NIGHT.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(!(7..20).contains(&h))
}

pub fn turn_night() {
    let to = !is_night();
    *NIGHT.lock().unwrap_or_else(|e| e.into_inner()) = Some(to);
}

/// The colours `skin` is painted in now: Glass has the user's accent, Stickers a page for the night.
pub fn colours_now(skin: Skin) -> Own {
    match skin {
        Skin::Amber | Skin::Glass => glass::colours(),
        Skin::Stickers => {
            let k = stickers::page(is_night());
            Own { ground: k.paper, ink: k.ink, dim: k.dim, accent: k.a, on: k.on, second: k.b, third: k.g }
        }
        _ => skin.colours(),
    }
}

pub struct Desk {
    pub label: String,
    pub active: bool,
    pub apps: Vec<(String, crate::model::ids::WindowId)>,
}

impl Desk {
    /// Its number, without the name the config gave it.
    pub fn number(&self) -> &str {
        self.label.split(" · ").next().unwrap_or(&self.label)
    }
}

pub struct Switch {
    pub icon: &'static str,
    pub name: &'static str,
    pub note: String,
    pub on: bool,
    pub act: Ctl,
}

pub struct Row {
    pub name: String,
    pub note: String,
    pub app: Option<String>,
    pub icon: &'static str,
}

/// What an empty desk's dress shows of the readings, the loads in whole per cent: at rest nothing else is
/// worth a frame.
pub fn signature() -> u64 {
    use std::hash::{Hash, Hasher};
    let d = bar_data::current();
    let load = [d.cpu, d.ram, sys_link::gpu().0].map(|v| v.map(|v| v.round() as i32));
    // Where the track is, by the hundredth: its line on the desk goes on, a frame every few seconds.
    let song = d.media.map(|m| m.map(|m| Media { position: m.position.zip(m.length).map(|(p, l)| (p / l * 100.0).floor()), ..m }));
    let mut h = std::hash::DefaultHasher::new();
    format!("{song:?}{load:?}{:?}{}", sys_link::weather().map(|w| (w.temp, w.icon, w.description)), sys_link::visualiser().iter().any(|v| *v > 0.001)).hash(&mut h);
    h.finish()
}

/// What a pass laid out: what answers where, where it takes the mouse, where it painted, where its forms rest.
struct Laid {
    hits: Vec<(Box2, Hit)>,
    region: Vec<Box2>,
    painted: Vec<Box2>,
    rests: Vec<(Kind, Box2)>,
}

/// One pass of a frame: `draw` with the painter of `st`'s monitor `idx`.
fn pass<R>(kit: &Kit, st: &mut State, idx: usize, now: f64, arriving: bool, draw: impl FnOnce(&mut P) -> R) -> (Laid, R) {
    let mut look = std::mem::take(&mut st.mons[idx].look);
    if look.last != now {
        let dt = ((now - std::mem::replace(&mut look.last, now)) / 1000.0) as f32;
        // A frame after a rest starts the motion; it does not jump over the time the thread slept.
        look.dt = if (0.0..0.1).contains(&dt) { dt } else { 1.0 / 120.0 };
        look.moving = false;
        look.springing = false;
        look.hears = false;
    }
    let out = {
        let m = &st.mons[idx];
        let hole = host::hole_of(st, idx, m.edges[0].map_or(0.0, |e| e.b));
        let mut p = P {
            kit,
            st,
            m,
            s: m.scale,
            w: m.w as f32 / m.scale,
            h: m.h as f32 / m.scale,
            now,
            c: colours_now(st.settings.skin),
            d: bar_data::current(),
            dt: look.dt,
            still: st.settings.anim_scale <= 0.0 || now >= f64::MAX / 2.0,
            arriving,
            hits: Vec::new(),
            region: Vec::new(),
            painted: Vec::new(),
            hole,
            rests: Vec::new(),
            look: &mut look,
        };
        let r = draw(&mut p);
        (Laid { hits: p.hits, region: p.region, painted: p.painted, rests: p.rests }, r)
    };
    st.mons[idx].look = look;
    out
}

/// Whether monitor `idx` has an empty desk to dress, or is still undressing it.
pub fn stage_wanted(st: &State, idx: usize) -> bool {
    let m = &st.mons[idx];
    let empty = || st.snaps.iter().any(|s| s.monitor == m.id && s.pills.iter().any(|p| p.active && p.columns.is_empty()));
    st.settings.skin.stage() && (m.low.shown || st.settings.shell.desk) && (m.low.shown || (empty() && !crate::shell::overview_ui::is_up(m.id)))
}

/// **The empty desk's shell**, on the layer under every window; for Glass what is written on it, and the
/// bodies its shader makes. The painted rectangles come back (device px). Before [`paint`] in a frame.
pub fn paint_low(kit: &Kit, st: &mut State, idx: usize, now: f64) -> (Vec<Box2>, glass::Stage) {
    let skin = st.settings.skin;
    let arriving = !st.mons[idx].low.shown;
    let (laid, stage) = pass(kit, st, idx, now, arriving, |p| match skin {
        Skin::Glass => glass::stage(p),
        Skin::Showcase => {
            showcase::stage(p);
            Default::default()
        }
        _ => {
            shade::stage(p);
            Default::default()
        }
    });
    let m = &mut st.mons[idx];
    // Out of sight is not at rest: the passes go on until nothing moves, or it would be asked for ever.
    m.low.shown = !laid.painted.is_empty() || !stage.outs.is_empty() || m.look.moving;
    m.low.hits = laid.hits;
    m.low.region = laid.region;
    (laid.painted, stage)
}

/// The loads of Glass's empty desk written again where they stand; nothing else is asked for.
pub fn paint_load(kit: &Kit, st: &mut State, idx: usize, now: f64, at: (Box2, f32)) {
    pass(kit, st, idx, now, false, |p| load_again(p, at));
}

/// What of the readings that drop shows.
pub fn loads() -> [Option<i32>; 2] {
    let d = bar_data::current();
    [d.cpu, d.ram].map(|v| v.map(|v| v.round() as i32))
}

/// **One frame of the forms of a skin of its own**: painted, and what stands where said to the shell. The
/// painted rectangles come back (device px).
pub fn paint(kit: &Kit, st: &mut State, idx: usize, now: f64) -> Vec<Box2> {
    let skin = st.settings.skin;
    let (laid, ()) = pass(kit, st, idx, now, false, |p| match skin {
        Skin::Notch => notch::paint(p),
        Skin::Drops => drops::paint(p),
        Skin::Showcase => showcase::paint(p),
        Skin::Stickers => stickers::paint(p),
        _ => shade::paint(p),
    });
    let m = &mut st.mons[idx];
    m.hits = laid.hits;
    m.region = laid.region;
    m.dirty = false;
    // What the pointer has to leave for a drawer it opened to go.
    for (k, at) in laid.rests {
        match k {
            Kind::Dashboard => m.zones.dashboard = at,
            Kind::Osd => m.zones.osd = at,
            _ => {}
        }
    }
    laid.painted
}
