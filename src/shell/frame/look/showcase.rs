//! **Showcase**: on an empty desk the desktop itself is seen through a cut shape, among widgets; windows
//! open the cut to the whole screen; asked for a panel or a search, the cut becomes it (ADR 0020). The
//! cut is a hole: what shows in it is the live desktop, not a picture of it. The ground round it lies under
//! every window ([`stage`]); only a panel asked for over windows brings it up over them ([`paint`]).

use super::*;
use crate::model::figure::{self, RAYS};

const F: Face = Face::Sans;
/// Figures and headings: Rubik, wide at weight.
const N: Face = Face::Rubik;

/// What the panel takes, and what the desk is drawn for: the panel with the air it stands in.
const PANEL: (f32, f32) = (1100.0, 532.0);

fn scale(p: &P) -> f32 {
    p.fit(PANEL.0 + 52.0, PANEL.1 + 52.0)
}

pub(crate) const CARD: u32 = 0x74_34_3A;
pub(crate) const CARD2: u32 = 0x58_3A_3D;
pub(crate) const CARD3: u32 = 0x5D_45_20;

/// A round thing with `n` soft petals.
fn petals(p: &P, x: f32, y: f32, r: f32, n: f32, k: f32, turn: f32, rgb: u32) {
    crate::shell::dress::petals(p.kit, x * p.s, y * p.s, r * p.s, n, k, turn, rgb);
}

fn badge(p: &mut P, id: usize, glyph: &str, x: f32, y: f32, r: f32, hit: Option<Hit>) {
    let c = p.c;
    let over = hit.is_some_and(|h| p.hit(b(x - r, y - r, 2.0 * r, 2.0 * r), h));
    let t = p.yes("badge", id, over, BOUNCE);
    petals(p, x, y, r * (1.0 + 0.06 * t), 9.0, 0.09, t * 0.7, c.accent);
    p.ico(glyph, x, y, r * 0.95, c.on, true);
}

/// The empty desk: the ground with its cut, the sound along its foot, the widgets.
pub fn stage(p: &mut P) {
    p.zoom(scale(p), |p| {
        let t = cut(p);
        if t.bare || t.moving {
            ground(p, &t);
        }
        if t.bare && !t.asked {
            // The ground hides the desktop's icons, so it takes their clicks; the cut lets them through.
            let (n, goal) = (24, &t.goal);
            for i in 0..n {
                let (y0, y1) = (p.h * i as f32 / n as f32, p.h * (i + 1) as f32 / n as f32);
                let row = goal.iter().filter(|q| q.1 >= y0 - 12.0 && q.1 <= y1 + 12.0).fold((f32::MAX, f32::MIN), |m, q| (m.0.min(q.0), m.1.max(q.0)));
                let sides = if row.0 < row.1 { [Box2::new(0.0, y0, row.0, y1), Box2::new(row.1, y0, p.w, y1)] } else { [Box2::new(0.0, y0, p.w, y1), Box2::default()] };
                sides.into_iter().filter(|x| x.w() > 0.0).for_each(|x| p.solid(x));
            }
            let n = (p.w / 13.0) as usize;
            for (i, v) in p.sound(n).into_iter().enumerate() {
                if v > 0.004 {
                    p.rr(b(i as f32 * 13.0 + 2.0, p.h - 40.0 - v * 118.0, 8.6, v * 118.0 + 50.0), 4.0, p.c.accent, 0.20 + 0.34 * v);
                }
            }
        }
        widgets(p, t.bare && !t.asked, t.mx, t.my, t.r, t.active);
    });
}

pub fn paint(p: &mut P) {
    p.zoom(scale(p), over);
}

/// Where the cut is now, and what decides it.
struct Cut {
    at: Vec<(f32, f32)>,
    /// Where it is going, standing straight.
    goal: Vec<(f32, f32)>,
    /// The cut's middle now, the desk's middle, the figure's size.
    cx: f32,
    cy: f32,
    mx: f32,
    my: f32,
    r: f32,
    active: usize,
    bare: bool,
    asked: bool,
    moving: bool,
}

/// The ground, all but the cut.
fn ground(p: &mut P, t: &Cut) {
    let mut o: Outline = vec![Cmd::Move(0.0, 0.0), Cmd::Line(p.w, 0.0), Cmd::Line(p.w, p.h), Cmd::Line(0.0, p.h), Cmd::Close];
    // On its way every other point will do: the cut is out by a tenth of a pixel, and the ground is cut out
    // of the whole screen each frame.
    o.extend(t.at.iter().step_by(1 + t.moving as usize).enumerate().map(|(i, q)| if i == 0 { Cmd::Move(q.0, q.1) } else { Cmd::Line(q.0, q.1) }));
    o.push(Cmd::Close);
    if let Some(g) = p.shape(&o) {
        gfx::fill_geometry(p.kit, &g, p.c.ground, 1.0);
    }
    p.mark(b(0.0, 0.0, p.w, p.h));
}

/// The cut, a step further on its way: once a frame, whichever pass asks first.
fn cut(p: &mut P) -> Cut {
    let up = crate::shell::overview_ui::is_up(p.m.id);
    let active = p.desks().iter().position(|d| d.active).unwrap_or(0);
    let bare = p.empty_desk() && !up;
    let main = p.open(Kind::Dashboard);
    let find = p.open(Kind::Launcher);
    let power = p.open(Kind::Session);
    let asked = main || find || power;

    // Where the cut is going.
    let free = p.free();
    let (mx, my) = ((free.l + free.r) / 2.0, (free.t + free.b) / 2.0);
    let r = (free.h() * 0.31).min(free.w() * 0.175);
    let mid = |x: Box2| ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
    // Asked for something, the cut is that, where the user stood it.
    let (to, (cx, cy)) = if main {
        (figure::plate(PANEL.0, PANEL.1, 60.0), mid(panel_at(p)))
    } else if find {
        (figure::plate(680.0, 78.0, 39.0), mid(field_at(p)))
    } else if power {
        (figure::plate(452.0, 148.0, 54.0), mid(verbs_at(p)))
    } else if bare {
        (figure::of_desk(active, r), (mx, my))
    } else {
        (figure::plate(p.w * 2.0 + 160.0, p.h * 2.0, 8.0), (mx, my))
    };
    let feel = (150.0, 0.60);
    if p.look.rays.len() != RAYS {
        p.look.rays = to.iter().map(|v| Spring::new([*v], [*v], feel)).collect();
    }
    let (still, dt) = (p.still, p.dt);
    let step = std::mem::replace(&mut p.look.rays_at, p.now) != p.now;
    let mut moving = false;
    for (s, v) in p.look.rays.iter_mut().zip(&to) {
        if still {
            s.snap([*v]);
            continue;
        }
        s.aim([*v], feel);
        if step && !s.settled() {
            s.step(dt);
        }
        moving |= !s.settled();
    }
    p.look.moving |= moving;
    p.look.springing |= moving;
    let goal = to.iter().enumerate().map(|(i, v)| (cx + figure::angle(i).cos() * v, cy + figure::angle(i).sin() * v)).collect();
    let (cx, cy) = (p.to("cx", 0, cx, feel), p.to("cy", 0, cy, feel));
    // A new desk's figure comes in on a turn.
    if p.look.tab != active + 1 {
        if p.look.tab > 0 && bare && !still {
            let way = if active + 1 > p.look.tab { -1.0 } else { 1.0 };
            p.look.springs.insert(("turn", 0), (Spring::new([way * 0.6 * FINE], [0.0], (90.0, 0.7)), f64::NAN));
        }
        p.look.tab = active + 1;
    }
    let turn = p.frac("turn", 0, 0.0, (90.0, 0.7));
    let at = p
        .look
        .rays
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let a = figure::angle(i) + turn;
            (cx + a.cos() * s.pos()[0], cy + a.sin() * s.pos()[0])
        })
        .collect();
    Cut { at, goal, cx, cy, mx, my, r, active, bare, asked, moving }
}

fn panel_at(p: &mut P) -> Box2 {
    p.place(Kind::Dashboard, PANEL.0, PANEL.1, 26.0)
}

/// The search field: the programs found stand under it.
fn field_at(p: &mut P) -> Box2 {
    let x = p.place(Kind::Launcher, 680.0, 392.0, 26.0);
    b(x.l, x.t, 680.0, 78.0)
}

fn verbs_at(p: &mut P) -> Box2 {
    p.place(Kind::Session, 452.0, 148.0, 26.0)
}

/// Over the windows: what is asked for.
fn over(p: &mut P) {
    let c = p.c;
    let t = cut(p);
    let (main, find, power) = (p.open(Kind::Dashboard), p.open(Kind::Launcher), p.open(Kind::Session));
    let Cut { at: ref cut, cx, cy, asked, moving, bare, .. } = t;
    // On an empty desk the ground below does it, and what floats there stays in sight.
    p.look.lid = if asked { p.look.lid || !bare } else { p.look.lid && !bare && moving };
    if p.look.lid {
        ground(p, &t);
    }
    if asked {
        let all = p.px(&b(0.0, 0.0, p.w, p.h));
        p.region.push(all);
        p.hits.push((all, Hit::Away));
    }
    // Under a panel the hole is frosted.
    let frost = p.yes("frost", 0, asked, SOFT);
    if frost > 0.01 {
        let mut o: Outline = cut.iter().enumerate().map(|(i, q)| if i == 0 { Cmd::Move(q.0, q.1) } else { Cmd::Line(q.0, q.1) }).collect();
        o.push(Cmd::Close);
        if let (Some(g), Some(w)) = (p.shape(&o), p.wall()) {
            p.mark(b(0.0, 0.0, p.w, p.h));
            p.glass(&w, &g, frost.min(1.0));
            gfx::fill_geometry(p.kit, &g, c.ground, frost.min(1.0) * if find { 0.34 } else { 0.60 });
        }
    }

    volume(p, cut, (asked || bare) && !moving, (cx, cy));
    let a = p.yes("pan", 0, main, if main { (120.0, 1.0) } else { (900.0, 1.0) });
    let x = panel_at(p);
    p.scene(a.powi(3), 0.95 + 0.05 * a, (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, |p| panel(p, x));
    let a = p.yes("fnd", 0, find, if find { (120.0, 1.0) } else { (900.0, 1.0) });
    let x = field_at(p);
    p.scene(a.powi(3), 1.0, 0.0, 0.0, |p| search(p, x.l + 340.0, x.t + 39.0, a));
    let a = p.yes("pow", 0, power, if power { (120.0, 1.0) } else { (900.0, 1.0) });
    let x = verbs_at(p);
    p.scene(a.powi(3), 0.95 + 0.05 * a, (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, |p| verbs(p, x.grow(-20.0)));
    letter(p);
}

/// The volume runs round the cut; with windows, round the screen. The sliders are on a card of their own.
fn volume(p: &mut P, cut: &[(f32, f32)], closed: bool, (mx, cy): (f32, f32)) {
    let c = p.c;
    let on = p.open(Kind::Osd);
    let a = p.yes("rim", 0, on, SOFT);
    if a < 0.01 {
        return;
    }
    let o = p.osd();
    let k = p.frac("vol", 0, o.levels.first().map_or(0.0, |l| l.3), BOUNCE).clamp(0.0, 1.0);
    let path: Vec<(f32, f32)> = if closed {
        cut.iter().map(|q| (q.0 + (q.0 - mx) / (q.0 - mx).hypot(q.1 - cy).max(1.0) * 13.0, q.1 + (q.1 - cy) / (q.0 - mx).hypot(q.1 - cy).max(1.0) * 13.0)).collect()
    } else {
        let f = figure::plate(p.w - 9.0, p.h - 9.0, 16.0);
        (0..RAYS).map(|i| (p.w / 2.0 + figure::angle(i).cos() * f[i], p.h / 2.0 + figure::angle(i).sin() * f[i])).collect()
    };
    let n = path.len();
    // From the top, the way a clock goes.
    let at = |i: usize| path[(i + n * 3 / 4) % n];
    let lit = (n as f32 * k) as usize;
    for i in 0..n {
        let (q, w) = (at(i), at(i + 1));
        if o.notice.is_none() && i < lit {
            p.bar(q.0, q.1, w.0, w.1, 7.0, c.second, a);
        } else if i % 2 == 0 {
            p.bar(q.0, q.1, w.0, w.1, 3.0, c.ink, 0.16 * a);
        }
    }
    if closed {
        let (l, t) = cut.iter().fold((f32::MAX, f32::MAX), |m, q| (m.0.min(q.0), m.1.min(q.1)));
        let (r, d) = cut.iter().fold((0.0f32, 0.0f32), |m, q| (m.0.max(q.0), m.1.max(q.1)));
        p.mark(Box2::new(l - 24.0, t - 24.0, r + 24.0, d + 24.0));
    } else {
        for x in [b(0.0, 0.0, p.w, 12.0), b(0.0, 0.0, 12.0, p.h), b(p.w - 12.0, 0.0, 12.0, p.h), b(0.0, p.h - 12.0, p.w, 12.0)] {
            p.mark(x);
        }
    }
    if let Some((glyph, text)) = &o.notice {
        let w = p.wide(text, (N, 20.0, 700)) + 78.0;
        let q = p.place(Kind::Osd, w, 48.0, 22.0);
        let q = p.back(Kind::Osd, q, 16.0 * (1.0 - a));
        p.mark(q.grow(18.0));
        p.scene(a, 1.0, 0.0, 0.0, |p| {
            p.rr(q, 24.0, c.second, 1.0);
            p.ico(glyph, q.l + 28.0, q.t + 24.0, 22.0, 0x3A_24_08, true);
            p.text(text, b(q.l + 48.0, q.t, w - 64.0, 48.0), (N, 20.0, 700), Align::Center, 0x3A_24_08, 1.0);
        });
        return;
    }
    let q = p.place(Kind::Osd, 400.0, o.deep(64.0) + 20.0, 22.0);
    let q = p.back(Kind::Osd, q, 16.0 * (1.0 - a));
    p.scene(a, 1.0, 0.0, 0.0, |p| {
        p.shade(q, 32.0, 14.0, 7.0, 0.34);
        p.solid(q);
        p.rr(q, 32.0, c.ground, 1.0);
        for (i, (s, l, glyph, v)) in o.levels.iter().enumerate() {
            let y = q.t + 17.0 + i as f32 * 64.0;
            fat(p, b(q.l + 20.0, y, 270.0, 50.0), *l, glyph);
            p.text(&format!("{:.0}", v * 100.0), b(q.l + 292.0, y, 48.0, 50.0), (N, 20.0, 700), Align::Center, c.ink, 1.0);
            if *s == Slider::Brightness {
                p.timer(q.r - 36.0, y + 25.0, if o.schedule { (c.accent, 1.0) } else { (c.ink, 0.12) }, if o.schedule { c.on } else { c.ink });
            }
        }
        if o.schedule {
            p.schedule(b(q.l + 16.0, q.t + 10.0 + o.levels.len() as f32 * 64.0, q.w() - 24.0, SCHEDULE.1));
        }
    });
}

/// The widgets come in from the sides one after another, and leave together.
fn widgets(p: &mut P, on: bool, mx: f32, my: f32, r: f32, active: usize) {
    let free = p.free();
    if free.w() < 1180.0 {
        return;
    }
    let w = 352.0f32.min(free.w() * 0.23);
    let l = free.l + (free.w() * 0.022).max(24.0);
    let right = free.l + free.r - l - w;
    let top = (my - 330.0).max(free.t + 28.0);
    let one = |p: &mut P, i: usize, side: f32, x: Box2, f: &dyn Fn(&mut P, Box2)| {
        let k = p.yes("wd", i, on, if on { (210.0 - (i % 6) as f32 * 26.0, 0.64) } else { (420.0, 1.0) });
        if k < 0.01 {
            return;
        }
        let at = b(x.l + side * 190.0 * (1.0 - k), x.t, x.w(), x.h());
        // (The clock's petals and the badges stand a little out of their cards.)
        p.flight(("wd", i), at.grow(48.0), k.clamp(0.0, 1.0), 0.86 + 0.14 * k, (at.l + at.r) / 2.0, (at.t + at.b) / 2.0, &|p| f(p, at));
    };
    one(p, 0, -1.0, b(l + (w - 236.0) / 2.0, top, 236.0, 236.0), &clock);
    one(p, 1, -1.0, b(l, top + 262.0, w, 86.0), &me);
    one(p, 2, -1.0, b(l, top + 360.0, w, 112.0), &song);
    one(p, 3, -1.0, b(l, top + 484.0, w, 56.0), &uptime);
    one(p, 6, 1.0, b(right, top, w, 112.0), &sky);
    let g = (w - 20.0) / 3.0;
    for i in 0..3 {
        one(p, 7 + i, 1.0, b(right + i as f32 * (g + 10.0), top + 124.0, g, 114.0), &move |p, x| load(p, i, x));
    }
    one(p, 10, 1.0, b(right, top + 250.0, w, 124.0), &week);
    one(p, 11, 1.0, b(right, top + 386.0, w, 86.0), &news);
    // The desk's number stands on the figure's shoulder.
    let k = p.yes("num", 0, on, if on { (170.0, 0.55) } else { (500.0, 1.0) });
    if k > 0.01 {
        let (x, y) = (mx + r * 0.86, my + r * 0.78);
        p.flight(("num", 0), b(x - 54.0, y - 54.0, 108.0, 108.0).grow(8.0), k.clamp(0.0, 1.0), k.max(0.05), x, y, &|p| {
            petals(p, x, y, 54.0, [9.0, 6.0, 12.0, 7.0][active % 4], 0.07, (1.0 - k) * 2.0, CARD3);
            p.text(&(active + 1).to_string(), b(x - 54.0, y - 54.0, 108.0, 108.0), (N, 44.0, 800), Align::Center, p.c.second, 1.0);
        });
    }
}

/// One of the machine's three loads.
fn load(p: &mut P, i: usize, x: Box2) {
    let (v, name, icon, rgb) = [(p.d.cpu, "Processor", "memory", CARD), (p.d.ram, "Memory", "memory_alt", CARD2), (sys_link::gpu().0, "Graphics", "developer_board", CARD3)][i];
    p.rr(x, 28.0, rgb, 1.0);
    badge(p, 10 + i, icon, x.r - 30.0, x.t + 30.0, 19.0, None);
    p.text(&v.map_or("--".into(), |v| format!("{v:.0}%")), b(x.l + 14.0, x.b - 62.0, x.w() - 20.0, 32.0), (N, 23.0, 700), Align::Start, p.c.ink, 1.0);
    p.text(name, b(x.l + 14.0, x.b - 34.0, x.w() - 20.0, 22.0), (F, 13.0, 500), Align::Start, p.c.dim, 1.0);
}

fn clock(p: &mut P, x: Box2) {
    let c = p.c;
    let (cx, cy) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
    petals(p, cx, cy, 116.0, 12.0, 0.055, 0.0, CARD);
    for (n, dx, dy) in [("12", 0.0, -72.0), ("3", 74.0, 0.0), ("6", 0.0, 72.0), ("9", -74.0, 0.0)] {
        p.text(n, b(cx + dx - 40.0, cy + dy - 28.0, 80.0, 56.0), (N, 38.0, 700), Align::Center, c.accent, 0.20);
    }
    let t = p.time();
    let hand = |p: &P, turn: f32, len: f32, w: f32, rgb: u32| {
        let a = (turn - 0.25) * std::f32::consts::TAU;
        p.bar(cx, cy, cx + a.cos() * len, cy + a.sin() * len, w, rgb, 1.0);
    };
    hand(p, (t.hour as f32 % 12.0 + t.minute as f32 / 60.0) / 12.0, 48.0, 17.0, c.accent);
    hand(p, t.minute as f32 / 60.0, 74.0, 13.0, c.second);
    p.dot(cx, cy, 4.0, CARD, 1.0);
    petals(p, x.l + 22.0, x.t + 26.0, 30.0, 5.0, 0.10, -0.31, CARD3);
    p.text(&t.day.to_string(), b(x.l - 8.0, x.t - 4.0, 60.0, 60.0), (N, 18.0, 700), Align::Center, c.second, 1.0);
    p.dot(x.r - 26.0, x.b - 28.0, 28.0, CARD2, 1.0);
    p.text(&format!("{:02}", t.month), b(x.r - 56.0, x.b - 58.0, 60.0, 60.0), (N, 18.0, 700), Align::Center, c.ink, 1.0);
}

fn me(p: &mut P, x: Box2) {
    let c = p.c;
    p.rr(x, 28.0, CARD2, 1.0);
    p.avatar(b(x.l + 16.0, x.t + 16.0, 54.0, 54.0), 27.0);
    let part = match p.time().hour {
        5..=11 => "Good morning",
        12..=17 => "Good afternoon",
        18..=22 => "Good evening",
        _ => "Good night",
    };
    p.text(part, b(x.l + 86.0, x.t + 16.0, x.w() - 96.0, 28.0), (F, 18.5, 700), Align::Start, c.ink, 1.0);
    p.text(&p.date(), b(x.l + 86.0, x.t + 43.0, x.w() - 96.0, 24.0), (F, 14.0, 450), Align::Start, c.dim, 1.0);
}

fn song(p: &mut P, x: Box2) {
    let c = p.c;
    p.solid(x);
    p.rr(x, 28.0, CARD, 1.0);
    let Some(m) = p.media() else {
        petals(p, x.l + 56.0, x.t + 56.0, 32.0, 6.0, 0.10, 0.0, CARD2);
        p.ico("music_note", x.l + 56.0, x.t + 56.0, 28.0, c.dim, false);
        p.text("Nothing is playing", b(x.l + 106.0, x.t, x.w() - 116.0, x.h()), (F, 15.0, 550), Align::Start, c.dim, 1.0);
        return;
    };
    p.cover(b(x.l, x.t, 112.0, 112.0), 28.0);
    let t = b(x.l + 126.0, x.t + 13.0, x.w() - 140.0, 24.0);
    p.text(&m.title, t, (F, 16.0, 700), Align::Start, c.ink, 1.0);
    p.text(&m.artist, b(t.l, t.b - 1.0, t.w(), 21.0), (F, 13.5, 450), Align::Start, c.dim, 1.0);
    p.wave(t.l, t.r, x.t + 61.0, 2.5, c.accent, gfx::mix(CARD, c.ink, 0.26), false);
    let q = b(x.r - 146.0, x.b - 40.0, 134.0, 36.0);
    p.rr(q, 18.0, CARD2, 1.0);
    let mid = q.t + 18.0;
    for (dx, g, h) in [(22.0, "skip_previous", Ctl::Previous), (112.0, "skip_next", Ctl::Next)] {
        p.hit(b(q.l + dx - 16.0, mid - 16.0, 32.0, 32.0), Hit::Panel(h));
        p.ico(g, q.l + dx, mid, 20.0, c.ink, true);
    }
    badge(p, 1, if m.playing { "pause" } else { "play_arrow" }, q.l + 67.0, mid, 25.0, Some(Hit::Panel(Ctl::PlayPause)));
}

fn uptime(p: &mut P, x: Box2) {
    p.rr(x, 28.0, CARD3, 1.0);
    p.ico("timer", x.l + 30.0, x.t + 28.0, 21.0, p.c.second, false);
    let t = sys_link::uptime();
    let mut s = t.chars();
    let t = s.next().map(|c| c.to_uppercase().collect::<String>() + s.as_str()).unwrap_or_default();
    p.text(&t, b(x.l + 54.0, x.t, x.w() - 64.0, 56.0), (F, 14.5, 600), Align::Start, p.c.second, 1.0);
}

fn sky(p: &mut P, x: Box2) {
    let c = p.c;
    p.rr(x, 28.0, CARD, 1.0);
    let Some(s) = p.weather() else {
        p.ico("cloud", x.l + 44.0, x.t + 56.0, 34.0, c.dim, true);
        p.text("No weather yet", b(x.l + 82.0, x.t, x.w() - 90.0, x.h()), (F, 15.0, 550), Align::Start, c.dim, 1.0);
        return;
    };
    p.text(&format!("{:.0}°", s.temp), b(x.l + 20.0, x.t + 16.0, 130.0, 52.0), (N, 44.0, 700), Align::Start, c.second, 1.0);
    p.text(&s.description, b(x.l + 20.0, x.t + 72.0, x.w() - 40.0, 24.0), (F, 15.0, 600), Align::Start, c.ink, 1.0);
    badge(p, 2, &s.icon, x.r - 46.0, x.t + 46.0, 30.0, None);
}

fn week(p: &mut P, x: Box2) {
    let c = p.c;
    p.rr(x, 28.0, CARD2, 1.0);
    let t = p.time();
    let name = MONTHS[(t.month as usize + 11) % 12];
    let w = p.wide(name, (F, 14.0, 700)) + 28.0;
    p.rr(b(x.l + 16.0, x.t + 14.0, w, 29.0), 14.5, c.accent, 1.0);
    p.text(name, b(x.l + 16.0, x.t + 14.0, w, 29.0), (F, 14.0, 700), Align::Center, c.on, 1.0);
    let (days, today) = p.month();
    let at = days.iter().position(|d| *d == today).unwrap_or(0);
    let g = (x.w() - 24.0) / 7.0;
    for i in 0..7 {
        let d = days[at - at % 7 + i];
        let q = b(x.l + 12.0 + i as f32 * g, x.t + 50.0, g, 20.0);
        p.text(WEEK[i], q, (F, 12.5, 500), Align::Center, c.dim, 1.0);
        if d == today {
            petals(p, q.l + g / 2.0, x.t + 92.0, 19.0, 8.0, 0.08, 0.0, c.accent);
        }
        if d > 0 {
            p.text(&d.to_string(), b(q.l, x.t + 74.0, g, 36.0), (F, 15.0, if d == today { 800 } else { 500 }), Align::Center, if d == today { c.on } else { c.ink }, 1.0);
        }
    }
}

fn news(p: &mut P, x: Box2) {
    let c = p.c;
    p.rr(x, 28.0, CARD, 1.0);
    match p.notes().into_iter().next() {
        Some(n) => {
            badge(p, 3, "notifications", x.l + 45.0, x.t + 43.0, 27.0, None);
            p.text(&n.summary, b(x.l + 86.0, x.t + 18.0, x.w() - 100.0, 26.0), (F, 16.0, 700), Align::Start, c.ink, 1.0);
            p.text(&n.body, b(x.l + 86.0, x.t + 43.0, x.w() - 100.0, 24.0), (F, 14.0, 450), Align::Start, c.dim, 1.0);
        }
        None => {
            badge(p, 3, "notifications_off", x.l + 45.0, x.t + 43.0, 27.0, None);
            p.text("All quiet", b(x.l + 86.0, x.t, x.w() - 100.0, x.h()), (F, 16.0, 650), Align::Start, c.ink, 1.0);
        }
    }
}

fn panel(p: &mut P, all: Box2) {
    let c = p.c;
    p.solid(all);
    // The song and the month on the right, the sky and the loads under the switches, as an empty desk has them.
    let (l, r, foot) = (all.l + 30.0, all.l + 740.0, all.b - 140.0);
    sky(p, b(l, foot, 320.0, 112.0));
    (0..3).for_each(|i| load(p, i, b(l + 332.0 + i as f32 * 118.0, foot, 112.0, 112.0)));
    let w = all.r - 30.0 - r;
    song(p, b(r, all.t + 28.0, w, 112.0));
    let m = Box2::new(r, all.t + 152.0, r + w, foot + 112.0);
    p.rr(m, 28.0, CARD2, 1.0);
    p.calendar(Box2::new(m.l + 16.0, m.t + 14.0, m.r - 16.0, m.b - 12.0), (F, 14.5), (c.ink, c.dim, c.on), |p, x, y| petals(p, x, y, 18.0, 8.0, 0.08, 0.0, c.accent));
    let x = b(all.l, all.t, 740.0, 392.0);
    // Four stand two by two; any other number three to a row.
    let sw = p.switches();
    let n = if sw.len() == 4 { 2 } else { 3 };
    let g = (x.w() - 60.0 - 10.0 * (n - 1) as f32) / n as f32;
    for (i, s) in sw.iter().take(6).enumerate() {
        let q = b(x.l + 30.0 + (i % n) as f32 * (g + 10.0), x.t + 28.0 + (i / n) as f32 * 88.0, g, 78.0);
        let over = p.hit(q, Hit::Panel(s.act));
        let on = p.yes("sw", i, s.on, BOUNCE).clamp(0.0, 1.1);
        p.rr(q, lerp(39.0, 24.0, on), c.ink, if over { 0.17 } else { 0.10 } * (1.0 - on.min(1.0)));
        p.rr(q, lerp(39.0, 24.0, on), c.accent, on.min(1.0));
        let ink = if s.on { c.on } else { c.ink };
        p.ico(s.icon, q.l + 34.0, q.t + 39.0, 24.0, ink, s.on);
        let two = !s.note.is_empty();
        p.text(s.name, b(q.l + 62.0, q.t + if two { 18.0 } else { 27.0 }, g - 72.0, 24.0), (F, 15.0, 700), Align::Start, ink, 1.0);
        if two {
            p.text(&s.note, b(q.l + 62.0, q.t + 40.0, g - 72.0, 21.0), (F, 13.0, 450), Align::Start, ink, 0.78);
        }
    }
    let mut y = x.t + 210.0;
    let list: Vec<_> = if p.has_brightness() { vec![(Level::Brightness, "light_mode"), (Level::Volume, "volume_up")] } else { vec![(Level::Volume, "volume_up")] };
    for (l, icon) in list {
        fat(p, b(x.l + 30.0, y, x.w() - 60.0, 54.0), l, icon);
        y += 66.0;
    }
    // Power and the settings, at the foot.
    let y = x.b - 48.0;
    for (i, (g, h, t)) in [("power_settings_new", Hit::Power, "Power"), ("settings", Hit::Panel(Ctl::Configurator), "Settings")].into_iter().enumerate() {
        let q = b(x.l + 30.0 + i as f32 * 124.0, y, 116.0, 32.0);
        let over = p.hit(q, h);
        p.rr(q, 16.0, c.ink, if over { 0.20 } else { 0.10 });
        p.ico(g, q.l + 20.0, y + 16.0, 17.0, c.ink, false);
        p.text(t, b(q.l + 36.0, y, 78.0, 32.0), (F, 13.5, 600), Align::Start, c.ink, 1.0);
    }
}

/// A slider in two parts with a bar between them.
fn fat(p: &mut P, x: Box2, l: Level, icon: &str) {
    let c = p.c;
    let v = p.level(l);
    let k = p.frac("lev", (l == Level::Brightness) as usize, v, BOUNCE).clamp(0.0, 1.0);
    let at = x.l + 52.0 + (x.w() - 66.0) * k;
    let left = Box2::new(x.l, x.t, at, x.b);
    p.rr(left, 22.0, c.accent, 1.0);
    p.rr(Box2::new((at - 24.0).max(x.l + 24.0), x.t, at, x.b), 7.0, c.accent, 1.0);
    p.rr(b(at + 6.0, x.t - 7.0, 5.0, x.h() + 14.0), 2.5, c.second, 1.0);
    if at + 17.0 < x.r {
        p.rr(Box2::new(at + 17.0, x.t, x.r, x.b), 16.0, c.ink, 0.13);
    }
    p.ico(icon, x.l + 27.0, x.t + x.h() / 2.0, 23.0, c.on, true);
    p.hit(x, Hit::Level(l, p.px(&x)));
}

fn search(p: &mut P, mx: f32, cy: f32, a: f32) {
    let c = p.c;
    let f = b(mx - 340.0, cy - 39.0, 680.0, 78.0);
    p.solid(f);
    p.ico("search", f.l + 42.0, cy, 26.0, c.ink, false);
    p.field(b(f.l + 72.0, f.t, 560.0, 78.0), (F, 21.0, 600), c.ink, c.ink);
    let rows = p.rows();
    let sel = p.st.launcher.selected.min(rows.len().saturating_sub(1));
    for (i, r) in rows.iter().take(8).enumerate() {
        let q = b(mx - 340.0 + (i % 4) as f32 * 173.0, f.b + 18.0 + (i / 4) as f32 * 148.0 + 40.0 * (1.0 - a), 161.0, 136.0);
        p.solid(q);
        let over = p.hit(q, Hit::LauncherItem(i));
        let k = p.yes("app", i, i == sel, BOUNCE);
        let (cx, y) = ((q.l + q.r) / 2.0, q.t + 54.0);
        p.rr(q.grow(3.0 * k), lerp(34.0, 54.0, k.min(1.0)), gfx::mix(if over { gfx::mix(CARD, c.ink, 0.10) } else { CARD }, c.accent, k.clamp(0.0, 1.0)), 1.0);
        petals(p, cx, y, 34.0 + 3.0 * k, 9.0, 0.08, k * 0.8, gfx::mix(CARD2, c.on, k.clamp(0.0, 1.0)));
        p.row_icon(r, b(cx - 17.0, y - 17.0, 34.0, 34.0), c.ink);
        p.text(&r.name, b(q.l + 10.0, q.b - 40.0, q.w() - 20.0, 24.0), (F, 14.0, 650), Align::Center, if i == sel { c.on } else { c.ink }, 1.0);
    }
    if rows.is_empty() {
        p.text("Nothing found", b(f.l, f.b + 20.0, 680.0, 50.0), (F, 16.0, 550), Align::Center, c.dim, 1.0);
    }
}

fn verbs(p: &mut P, x: Box2) {
    let c = p.c;
    p.solid(x);
    let sel = p.st.session_selected;
    let w = x.w() / 4.0;
    for (i, (g, name)) in p.verbs().into_iter().enumerate() {
        let q = b(x.l + i as f32 * w, x.t, w, x.h());
        let over = p.hit(q, Hit::SessionButton(i));
        let k = p.yes("verb", i, i == sel, BOUNCE);
        let (cx, y) = (q.l + w / 2.0, q.t + 42.0);
        petals(p, cx, y, 34.0 + 4.0 * k, 9.0, 0.08, k * 0.8, gfx::mix(if over { gfx::mix(CARD, c.ink, 0.14) } else { CARD }, c.accent, k.clamp(0.0, 1.0)));
        p.ico(g, cx, y, 25.0, if i == sel { c.on } else { c.ink }, false);
        p.text(name, b(q.l, q.b - 26.0, w, 24.0), (F, 13.5, 600), Align::Center, c.ink, 1.0);
    }
}

/// A message slides in from the corner on its side and stands up straight.
fn letter(p: &mut P) {
    let c = p.c;
    let notes = p.letters(88.0, 12.0, BOUNCE);
    if notes.is_empty() {
        return;
    }
    let all = p.place(Kind::Notifications, 376.0, column(&notes, 12.0), 20.0);
    let far = if matches!(p.side(Kind::Notifications), Side::Left | Side::Right) { 430.0 } else { 150.0 };
    for l in &notes {
        let (n, k) = (&l.n, l.come);
        let x = p.back(Kind::Notifications, l.at(all), far * (1.0 - k));
        p.shade(x, 34.0, 14.0, 7.0, 0.34);
        p.solid(x);
        p.hit(x, Hit::Notif(n.id));
        p.rr(x, 34.0, c.second, 1.0);
        petals(p, x.l + 48.0, x.t + 44.0, 30.0, 9.0, 0.09, (1.0 - k) * 2.0, 0x8A_3A_2A);
        p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), b(x.l + 18.0, x.t + 14.0, 60.0, 60.0), (N, 22.0, 700), Align::Center, c.second, 1.0);
        p.text(&n.summary, b(x.l + 92.0, x.t + 18.0, 230.0, 27.0), (F, 16.5, 750), Align::Start, 0x3A_24_08, 1.0);
        p.says(l, b(x.l + 92.0, x.t + 44.0, 240.0, 24.0), (F, 14.0, 480), 0x3A_24_08, 0.85);
        let q = b(x.r - 44.0, x.t + 28.0, 32.0, 32.0);
        p.hit(q, Hit::NotifClose(n.id));
        p.ico("close", q.l + 16.0, q.t + 16.0, 17.0, 0x3A_24_08, false);
    }
}
