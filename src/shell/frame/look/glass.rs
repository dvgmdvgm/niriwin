//! **Glass on an empty desk** (ADR 0021): the time in figures of glass, and a few facts on drops that run
//! out of one another. Only the writing is drawn here; `matter.hlsl` makes the glass, on the layer under
//! every window.

use super::*;
use crate::shell::skin::Out;

const F: Face = Face::Sans;
/// What the shader takes for glass where [`Stage::figures`] stands: red, and nothing but red.
const FIGURE: u32 = 0xFF_00_00;

/// What the shader makes of the stage: the drops now, and where the figures of the clock are (device px).
#[derive(Clone, Default)]
pub struct Stage {
    pub outs: Vec<Out>,
    /// The time they say, and how much of them has come.
    pub figures: Option<(Box2, u32, f32)>,
    /// All of it at rest, there already or not.
    pub whole: Box2,
    /// The loads' drop as it was laid, and its zoom: the one thing that changes at rest.
    pub load: Option<(Box2, f32)>,
}

/// The user's palette, as Glass wears it.
pub fn colours() -> Own {
    let c = crate::shell::bar::style_now().1;
    Own { ground: c.background, ink: c.foreground, dim: gfx::mix(c.background, c.foreground, 0.72), accent: c.accent, on: c.on_accent, second: gfx::mix(c.accent, c.foreground, 0.55), third: c.foreground }
}

pub fn stage(p: &mut P) -> Stage {
    let on = p.empty_desk() && !crate::shell::overview_ui::is_up(p.m.id);
    // Between the edges the user has on.
    let edge = |i: usize| p.m.edges[i].map_or(0.0, |e| if i == 1 || i == 2 { e.w() } else { e.h() }) / p.s;
    let (t, l, r, d) = (edge(0), edge(1), edge(2), edge(3));
    let k = p.roomy();
    let mut out = Stage::default();
    p.zoom(k, |p| out = lay(p, on, Box2::new(l / k, t / k, p.w - r / k, p.h - d / k)));
    out.load = out.load.map(|(b, _)| (b, k));
    out
}

/// The loads again, where [`stage`] laid them. Where that is, device px.
pub fn load_again(p: &mut P, (at, k): (Box2, f32)) {
    p.zoom(k, |p| load(p, at));
}

fn lay(p: &mut P, on: bool, free: Box2) -> Stage {
    let mut out = Stage::default();
    let cx = (free.l + free.r) / 2.0;
    let big = (free.h() * 0.30).min(free.w() * 0.24).min(290.0);
    let (tile, pill) = (142.0, 52.0);
    let y = free.t + ((free.h() - big - 34.0 - 40.0 - tile - 18.0 - pill) * 0.42).max(8.0);

    // The time, and the day over it.
    let a = p.yes("time", 0, on, if on { (95.0, 0.84) } else { (420.0, 1.0) }).clamp(0.0, 1.0);
    if a > 0.01 {
        let w = (big * 3.4).min(free.w());
        let at = b(cx - w / 2.0, y - 6.0 + 34.0 * (1.0 - a), w, big + 50.0);
        let day = p.date();
        let c = p.c;
        let t = p.time();
        out.figures = Some((p.px(&at), t.hour * 60 + t.minute, a));
        p.scene(a, 1.0, 0.0, 0.0, |p| {
            p.text(&day, b(at.l, at.t + 6.0, w, 34.0), (F, 24.0, 600), Align::Center, c.ink, 1.0);
            // The two halves stand off a colon of drops.
            let (t, f, y) = (p.time(), (Face::Rubik, big, 600), at.t + 42.0);
            let half = big * 0.16;
            p.text(&format!("{:02}", t.hour), Box2::new(at.l, y, cx - half, y + big), f, Align::End, FIGURE, 1.0);
            p.text(&format!("{:02}", t.minute), Box2::new(cx + half, y, at.r, y + big), f, Align::Start, FIGURE, 1.0);
            for dy in [0.36, 0.70] {
                p.dot(cx, y + big * dy, big * 0.082, FIGURE, 1.0);
            }
        });
    }

    // As many of the facts as the monitor is wide enough for, the most asked for first.
    let song = p.media().is_some();
    let all: [(f32, bool, fn(&mut P, Box2)); 4] = [(232.0, true, sky), (372.0, song, track), (312.0, true, week), (232.0, true, load)];
    let gap = 14.0;
    let mut room = free.w() - 48.0;
    let shown: Vec<bool> = [2, 1, 0, 3].into_iter().fold(vec![false; 4], |mut v, i| {
        if all[i].1 && all[i].0 + gap <= room {
            room -= all[i].0 + gap;
            v[i] = true;
        }
        v
    });
    let wide: f32 = all.iter().zip(&shown).filter(|x| *x.1).map(|x| x.0.0 + gap).sum::<f32>() - gap;
    let row = y + 34.0 + big + 40.0;
    let mut x = cx - wide / 2.0;
    let half = (wide / 2.0).max(big * 1.7).max(190.0);
    out.whole = p.px(&Box2::new(cx - half, y - 6.0, cx + half, row + tile + 18.0 + pill));
    let from = b(cx, row + tile / 2.0, 0.0, 0.0);
    for (i, (w, _, draw)) in all.into_iter().enumerate() {
        let left = p.to("glass.x", i, x, SOFT);
        pour(p, &mut out, i, on && shown[i], from, b(left, row, w, tile), draw);
        if shown[i] {
            if i == 3 && on {
                out.load = Some((b(left, row, w, tile), 1.0));
            }
            x += w + gap;
        }
    }
    pour(p, &mut out, 4, on, from, b(cx - 190.0, row + tile + 18.0, 380.0, pill), find);
    out
}

/// One drop: out of the point all of them come from, its width a little ahead of its height, and what is
/// written on it once there is room.
fn pour(p: &mut P, out: &mut Stage, i: usize, on: bool, from: Box2, rest: Box2, draw: fn(&mut P, Box2)) {
    let late = (i as f32 - 1.5).abs() * 6.0;
    let wide = p.yes("glass.w", i, on, if on { (84.0 - late, 0.70) } else { (300.0, 1.0) });
    let deep = p.yes("glass.d", i, on, if on { (72.0 - late, 0.68) } else { (260.0, 1.0) });
    if deep.max(wide) < 0.01 {
        return;
    }
    out.outs.push(Out { kind: Kind::Dashboard, rest: p.px(&rest), from: p.px(&from), side: 0, wide: wide.max(0.0), deep: deep.max(0.0), round: 26.0 * p.s });
    if on {
        p.solid(rest);
    }
    draw(p, rest);
}

fn sky(p: &mut P, x: Box2) {
    let c = p.c;
    let Some(s) = p.weather() else {
        p.ico("cloud", x.l + 46.0, x.t + x.h() / 2.0, 34.0, c.dim, true);
        p.text("No weather yet", b(x.l + 80.0, x.t, x.w() - 92.0, x.h()), (F, 15.0, 550), Align::Start, c.dim, 1.0);
        return;
    };
    p.text(&format!("{:.0}°", s.temp), b(x.l + 24.0, x.t + 18.0, 130.0, 60.0), (Face::Rubik, 50.0, 450), Align::Start, c.ink, 1.0);
    p.ico(&s.icon, x.r - 48.0, x.t + 48.0, 40.0, c.second, true);
    p.text(&s.description, b(x.l + 25.0, x.b - 48.0, x.w() - 44.0, 26.0), (F, 15.5, 550), Align::Start, c.ink, 0.86);
}

fn track(p: &mut P, x: Box2) {
    let c = p.c;
    let Some(m) = p.media() else { return };
    p.cover(b(x.l + 16.0, x.t + 16.0, 110.0, 110.0), 14.0);
    let (l, w) = (x.l + 144.0, x.w() - 164.0);
    p.text(&m.title, b(l, x.t + 18.0, w, 26.0), (F, 16.5, 700), Align::Start, c.ink, 1.0);
    p.text(&m.artist, b(l, x.t + 43.0, w, 22.0), (F, 14.0, 450), Align::Start, c.ink, 0.74);
    p.wave(l, l + w, x.t + 73.0, 3.0, c.accent, gfx::mix(c.ground, c.ink, 0.35), false);
    let mid = x.b - 37.0;
    for (i, (g, act)) in [("skip_previous", Ctl::Previous), (if m.playing { "pause" } else { "play_arrow" }, Ctl::PlayPause), ("skip_next", Ctl::Next)].into_iter().enumerate() {
        let cx = l + 22.0 + i as f32 * 58.0;
        let over = p.hit(b(cx - 23.0, mid - 23.0, 46.0, 46.0), Hit::Panel(act));
        let k = p.yes("glass.b", i, over, QUICK);
        if i == 1 {
            p.dot(cx, mid, 23.0 + 1.5 * k, c.accent, 1.0);
        } else {
            p.dot(cx, mid, 21.0, c.ink, 0.10 + 0.12 * k);
        }
        p.ico(g, cx, mid, 23.0, if i == 1 { c.on } else { c.ink }, true);
    }
}

fn week(p: &mut P, x: Box2) {
    let c = p.c;
    let t = p.time();
    p.text(MONTHS[(t.month as usize + 11) % 12], b(x.l + 24.0, x.t + 16.0, 200.0, 26.0), (F, 16.5, 700), Align::Start, c.ink, 1.0);
    let (days, today) = p.month();
    let at = days.iter().position(|d| *d == today).unwrap_or(0);
    let g = (x.w() - 28.0) / 7.0;
    for i in 0..7 {
        let d = days[at - at % 7 + i];
        let q = b(x.l + 14.0 + i as f32 * g, x.t + 56.0, g, 22.0);
        p.text(WEEK[i], q, (F, 13.0, 500), Align::Center, c.ink, 0.62);
        if d == today {
            p.dot(q.l + g / 2.0, x.t + 102.0, 17.5, c.accent, 1.0);
        }
        if d > 0 {
            p.text(&d.to_string(), b(q.l, x.t + 84.0, g, 36.0), (F, 15.5, if d == today { 750 } else { 500 }), Align::Center, if d == today { c.on } else { c.ink }, 1.0);
        }
    }
}

fn load(p: &mut P, x: Box2) {
    let c = p.c;
    for (i, (name, v, rgb)) in [("Processor", p.d.cpu, c.accent), ("Memory", p.d.ram, c.second)].into_iter().enumerate() {
        let (cx, cy) = (x.l + 62.0 + i as f32 * 108.0, x.t + 58.0);
        // Simply there: it is on screen for hours, and a busy machine would keep it gliding for all of them.
        let k = v.unwrap_or(0.0) / 100.0;
        p.ring(cx, cy, 33.0, 1.0, 7.0, c.ink, 0.16);
        p.ring(cx, cy, 33.0, k.max(0.01), 7.0, rgb, 1.0);
        p.text(&v.map_or("--".into(), |v| format!("{v:.0}")), b(cx - 30.0, cy - 16.0, 60.0, 32.0), (Face::Rubik, 20.0, 600), Align::Center, c.ink, 1.0);
        p.text(name, b(cx - 52.0, x.b - 40.0, 104.0, 24.0), (F, 13.5, 550), Align::Center, c.ink, 0.80);
    }
}

fn find(p: &mut P, x: Box2) {
    let c = p.c;
    let over = p.hit(x, Hit::Logo);
    let k = p.yes("glass.f", 0, over, QUICK);
    p.ico("search", x.l + 30.0, x.t + x.h() / 2.0, 21.0, c.ink, false);
    p.text("Search programs", b(x.l + 54.0, x.t, x.w() - 70.0, x.h()), (F, 16.0, 550), Align::Start, c.ink, 0.72 + 0.28 * k);
}
