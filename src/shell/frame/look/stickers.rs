//! **Stickers**: paper with an ink outline and a hard shadow (ADR 0020). Things are stuck on one by one,
//! a little askew until they lie flat; by night the paper is dark and the ink stays ink.

use super::*;

const F: Face = Face::Mono;

/// The book's colours, by day and by night.
#[derive(Clone, Copy)]
pub(crate) struct Book {
    pub paper: u32,
    pub sheet: u32,
    pub well: u32,
    pub line: u32,
    pub ink: u32,
    pub dim: u32,
    pub a: u32,
    pub b: u32,
    pub r: u32,
    pub g: u32,
    pub y: u32,
    pub on: u32,
    rim: f32,
}

fn book(p: &mut P) -> Book {
    turning(p.yes("night", 0, is_night(), SOFT).clamp(0.0, 1.0))
}

/// The page as it lies, by day or by night.
pub(crate) fn page(night: bool) -> Book {
    turning(night as u8 as f32)
}

fn turning(t: f32) -> Book {
    let m = |day, night| gfx::mix(day, night, t);
    Book {
        paper: m(0xF6_E8_DD, 0x1B_22_30),
        sheet: m(0xFF_FA_F4, 0x26_30_43),
        well: m(0xEC_D8_C9, 0x10_15_1F),
        line: m(0x1B_13_0D, 0x03_05_0A),
        ink: m(0x1B_13_0D, 0xE9_ED_F7),
        dim: m(0x75_62_56, 0x8D_97_AB),
        a: m(0xF0_A2_7A, 0xFF_9F_86),
        b: m(0x8F_B2_EE, 0x9B_BC_F5),
        r: m(0xFF_A9_A4, 0xF2_97_B4),
        g: m(0xBF_D0_8A, 0xB9_D3_8A),
        y: m(0xF6_D2_71, 0xF2_D0_7A),
        on: 0x1B_13_0D,
        rim: 0.14 * t,
    }
}

fn sticker(p: &mut P, k: &Book, x: Box2, rgb: u32) {
    p.rr(b(x.l + 5.0, x.t + 5.0, x.w(), x.h()), 13.0, k.line, 1.0);
    p.rr(x, 13.0, k.line, 1.0);
    p.rr(x.grow(-2.0), 11.0, rgb, 1.0);
    if k.rim > 0.0 {
        p.stroke(x, 13.0, 1.0, 0xFF_FF_FF, k.rim);
    }
    p.mark(Box2::new(x.l - 1.0, x.t - 1.0, x.r + 7.0, x.b + 7.0));
}

/// A button: it stands off the paper, more under the pointer; what is on is pressed in.
fn button(p: &mut P, k: &Book, n: usize, x: Box2, rgb: u32, hit: Option<Hit>, pressed: bool) -> Box2 {
    let over = hit.is_some_and(|h| p.hit(x, h));
    let up = p.to("btn", n, if pressed { 0.0 } else if over { 5.0 } else { 3.0 }, QUICK);
    let d = 3.0 - up;
    let at = Box2::new(x.l + d, x.t + d, x.r + d, x.b + d);
    p.rr(b(x.l + 3.0, x.t + 3.0, x.w(), x.h()), 9.0, k.line, 1.0);
    p.rr(at, 9.0, k.line, 1.0);
    p.rr(at.grow(-2.0), 7.0, rgb, 1.0);
    at
}

pub fn paint(p: &mut P) {
    let k = book(p);
    let main = p.open(Kind::Dashboard);
    let find = p.open(Kind::Launcher);
    let power = p.open(Kind::Session);
    let a = p.yes("scrim", 0, main, SOFT);
    if a > 0.01 {
        // The page under the cards.
        p.rr(b(0.0, 0.0, p.w, p.h), 0.0, k.well, 0.78 * a);
        p.mark(b(0.0, 0.0, p.w, p.h));
    }
    if main {
        let all = p.px(&b(0.0, 0.0, p.w, p.h));
        p.region.push(all);
        p.hits.push((all, Hit::Away));
    }
    // The cards' 1112 by 560, with the air a form stands in.
    let z = p.fit(1148.0, 596.0);
    p.zoom(z, |p| opened(p, &k, main, find, power));
}

/// What is stuck on when it is asked for, each where the user stood it.
fn opened(p: &mut P, k: &Book, main: bool, find: bool, power: bool) {
    cards(p, k, main);
    let t = p.yes("find", 0, find, if find { (230.0, 0.55) } else { (700.0, 1.0) });
    let x = p.place(Kind::Launcher, 620.0, 474.0, 18.0);
    let (cx, cy) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
    p.scene(t.clamp(0.0, 1.0), 1.0 + 0.20 * (1.0 - t), cx, cy, |p| p.tilt(-5.0 * (1.0 - t), cx, cy, |p| search(p, k, x)));
    let t = p.yes("power", 0, power, if power { (230.0, 0.55) } else { (700.0, 1.0) });
    let x = p.place(Kind::Session, 476.0, 132.0, 18.0);
    let (cx, cy) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
    p.scene(t.clamp(0.0, 1.0), 1.0 + 0.20 * (1.0 - t), cx, cy, |p| p.tilt(4.0 * (1.0 - t), cx, cy, |p| verbs(p, k, x)));
    volume(p, k);
    letter(p, k);
}

/// The cards of the panel, each with the way it is stuck on.
fn cards(p: &mut P, k: &Book, on: bool) {
    let all = p.place(Kind::Dashboard, 1112.0, 560.0, 18.0);
    let (l, t) = (all.l, all.t);
    type Draw = fn(&mut P, &Book, Box2);
    let list: [(Box2, f32, Draw); 8] = [
        (b(l, t, 218.0, 212.0), -7.0, me),
        (b(l + 236.0, t, 346.0, 118.0), 5.0, time),
        (b(l + 236.0, t + 136.0, 346.0, 152.0), -5.0, sky),
        (b(l + 600.0, t, 190.0, 288.0), 7.0, levels),
        (b(l, t + 230.0, 218.0, 330.0), 6.0, switches),
        (b(l + 236.0, t + 306.0, 314.0, 254.0), 3.0, song),
        (b(l + 808.0, t, 304.0, 560.0), -4.0, side),
        (b(l + 568.0, t + 306.0, 222.0, 254.0), 5.0, month),
    ];
    for (i, (x, lean, draw)) in list.into_iter().enumerate() {
        let (mx, my) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
        // Later cards wait a little: the spring starts on its own beat.
        let go = p.held(["c0", "c1", "c2", "c3", "c4", "c5", "c6", "c7"][i], on, i as f64 * 38.0);
        let s = p.yes("card", i, go, if go { (250.0, 0.52) } else { (760.0, 1.0) });
        p.scene((s * 1.6).clamp(0.0, 1.0), 1.0 + 0.22 * (1.0 - s), mx, my, |p| {
            p.tilt(lean * (1.0 - s), mx, my, |p| {
                p.solid(x);
                draw(p, k, x);
            })
        });
    }
}

fn head(p: &P, k: &Book, x: Box2, s: &str) {
    p.text(s, b(x.l + 16.0, x.t + 12.0, x.w() - 30.0, 22.0), (F, 13.0, 700), Align::Start, k.dim, 1.0);
}

fn me(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.paper);
    let cx = (x.l + x.r) / 2.0;
    let q = b(cx - 43.0, x.t + 18.0, 86.0, 86.0);
    p.rr(b(q.l + 4.0, q.t + 4.0, 86.0, 86.0), 17.0, k.line, 1.0);
    p.rr(q.grow(2.0), 18.0, k.line, 1.0);
    p.avatar(q, 16.0);
    p.text(&sys_link::user_name(), b(x.l + 8.0, x.t + 113.0, x.w() - 16.0, 26.0), (F, 16.5, 800), Align::Center, k.ink, 1.0);
    p.text(&sys_link::uptime(), b(x.l + 8.0, x.t + 136.0, x.w() - 16.0, 20.0), (F, 12.0, 500), Align::Center, k.dim, 1.0);
    let page = if is_night() { "light_mode" } else { "dark_mode" };
    for (i, (g, h, rgb)) in [("power_settings_new", Hit::Power, k.r), ("grid_view", Hit::Panel(Ctl::Overview), k.b), ("settings", Hit::Panel(Ctl::Configurator), k.sheet), (page, Hit::Night, k.y)].into_iter().enumerate() {
        let at = button(p, k, 10 + i, b(cx - 82.0 + i as f32 * 43.0, x.b - 45.0, 34.0, 32.0), rgb, Some(h), false);
        p.ico(g, (at.l + at.r) / 2.0, (at.t + at.b) / 2.0, 18.0, if i == 2 { k.ink } else { k.on }, false);
    }
}

fn time(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.paper);
    let t = p.time();
    for (i, v) in [t.hour, t.minute].into_iter().enumerate() {
        let q = b(x.l + 16.0 + i as f32 * 104.0, x.t + 20.0, 84.0, 76.0);
        p.rr(b(q.l + 4.0, q.t + 4.0, 84.0, 76.0), 13.0, k.line, 1.0);
        p.rr(q, 13.0, k.line, 1.0);
        p.rr(q.grow(-2.0), 11.0, if i == 0 { k.a } else { k.sheet }, 1.0);
        p.text(&format!("{v:02}"), q, (F, 44.0, 800), Align::Center, if i == 0 { k.on } else { k.ink }, 1.0);
    }
    for y in [47.0, 69.0] {
        p.rr(b(x.l + 106.5, x.t + y - 3.5, 7.0, 7.0), 2.0, k.ink, 1.0);
    }
    p.text(DAYS[t.weekday as usize % 7], b(x.l + 222.0, x.t + 32.0, 118.0, 26.0), (F, 15.0, 800), Align::Start, k.ink, 1.0);
    p.text(&format!("{} {}", t.day, MONTHS[(t.month as usize + 11) % 12]), b(x.l + 222.0, x.t + 57.0, 118.0, 24.0), (F, 13.5, 500), Align::Start, k.dim, 1.0);
}

fn sky(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.b);
    let q = b(x.l + 18.0, x.t + 20.0, 74.0, 74.0);
    p.rr(b(q.l + 4.0, q.t + 4.0, 74.0, 74.0), 14.0, k.line, 1.0);
    p.rr(q, 14.0, k.line, 1.0);
    p.rr(q.grow(-2.0), 12.0, k.y, 1.0);
    let s = p.weather();
    p.ico(s.as_ref().map_or("cloud", |s| s.icon.as_str()), q.l + 37.0, q.t + 37.0, 40.0, k.on, true);
    let (big, small) = match &s {
        Some(s) => (format!("{:.0}°", s.temp), s.description.clone()),
        None => ("--".into(), "No weather yet".into()),
    };
    p.text(&big, b(q.r + 20.0, x.t + 18.0, 200.0, 48.0), (F, 40.0, 800), Align::Start, k.on, 1.0);
    p.text(&small, b(q.r + 20.0, x.t + 66.0, 220.0, 26.0), (F, 14.0, 600), Align::Start, k.on, 1.0);
    let net = p.d.network.clone().flatten().unwrap_or_else(|| "Wired".into());
    let rate = |v: Option<f64>| v.map_or("--".into(), |v| if v >= 1e6 { format!("{:.1} MB/s", v / 1e6) } else { format!("{:.0} KB/s", v / 1e3) });
    p.text(&net, b(x.l + 18.0, x.b - 42.0, 130.0, 24.0), (F, 12.5, 600), Align::Start, k.on, 1.0);
    p.text(&format!("{} in, {} out", rate(p.d.down), rate(p.d.up)), b(x.l + 130.0, x.b - 42.0, x.w() - 148.0, 24.0), (F, 12.0, 500), Align::End, k.on, 1.0);
}

fn levels(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.paper);
    let both = p.has_brightness();
    let w = if both { (x.w() - 46.0) / 2.0 } else { x.w() - 32.0 };
    for (i, (s, g, rgb)) in [(Slider::Volume, "volume_up", k.b), (Slider::Brightness, "light_mode", k.r)].into_iter().take(1 + both as usize).enumerate() {
        let q = b(x.l + 16.0 + i as f32 * (w + 14.0), x.t + 16.0, w, x.h() - 32.0);
        p.rr(q, 11.0, k.line, 1.0);
        let f = q.grow(-2.0);
        p.rr(f, 9.0, k.well, 1.0);
        let v = p.level(if i == 0 { Level::Volume } else { Level::Brightness });
        let t = p.frac("lev", i, v, BOUNCE).clamp(0.0, 1.0);
        let top = f.b - (f.h() * t).max(40.0);
        p.within(f, 9.0, || {
            p.rr(Box2::new(f.l, top - 2.0, f.r, f.b), 0.0, k.line, 1.0);
            p.rr(Box2::new(f.l, top, f.r, f.b), 0.0, rgb, 1.0);
        });
        p.text(&format!("{:.0}", v * 100.0), b(q.l, top + 6.0, w, 28.0), (F, 19.0, 800), Align::Center, k.on, 1.0);
        let low = top < q.t + 46.0;
        p.ico(g, q.l + w / 2.0, if low { q.b - 24.0 } else { q.t + 24.0 }, 21.0, if low { k.on } else { k.ink }, false);
        p.hit(q, Hit::Slider(s, p.px(&q)));
    }
}

fn switches(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.paper);
    head(p, k, x, "Switches");
    let rgb = [k.b, k.a, k.y, k.r, k.g, k.b];
    for (i, s) in p.switches().iter().take(6).enumerate() {
        let q = b(x.l + 15.0, x.t + 42.0 + i as f32 * 46.0, x.w() - 34.0, 37.0);
        let at = button(p, k, 20 + i, q, if s.on { rgb[i] } else { k.sheet }, Some(Hit::Panel(s.act)), s.on);
        let ink = if s.on { k.on } else { k.dim };
        p.ico(s.icon, at.l + 21.0, (at.t + at.b) / 2.0, 19.0, ink, s.on);
        p.text(if s.note.is_empty() { s.name } else { &s.note }, b(at.l + 42.0, at.t, at.w() - 50.0, 37.0), (F, 13.0, 700), Align::Start, ink, 1.0);
    }
}

fn song(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.paper);
    let q = b(x.l + 20.0, x.t + 20.0, 84.0, 84.0);
    p.rr(b(q.l + 4.0, q.t + 4.0, 86.0, 86.0), 14.0, k.line, 1.0);
    p.rr(q.grow(2.0), 14.0, k.line, 1.0);
    p.cover(q, 12.0);
    let (l, w) = (x.l + 20.0, x.w() - 40.0);
    let m = p.media();
    let (title, artist) = m.as_ref().map_or(("Nothing is playing".to_string(), "Start something".to_string()), |m| (m.title.clone(), m.artist.clone()));
    p.text(&title, Box2::new(q.r + 20.0, x.t + 30.0, x.r - 16.0, x.t + 58.0), (F, 16.0, 800), Align::Start, k.ink, 1.0);
    p.text(&artist, Box2::new(q.r + 20.0, x.t + 58.0, x.r - 16.0, x.t + 82.0), (F, 13.0, 500), Align::Start, k.dim, 1.0);
    // The track as beads: played, and to come; they stand as tall as the sound is.
    let n = (w / 11.0) as usize;
    let done = (n as f32 * p.played()) as usize;
    let s = p.sound(n);
    for (i, v) in s.into_iter().enumerate() {
        let h = 7.0 + 17.0 * v;
        p.rr(b(l + i as f32 * 11.0, x.t + 134.0 - h / 2.0, 7.0, h), 3.5, if i <= done { k.ink } else { k.well }, 1.0);
    }
    if let Some((a, z)) = m.as_ref().and_then(|m| Some((m.position?, m.length?))) {
        let f = crate::shell::frame::panels::mmss;
        p.text(&f(a), b(l, x.t + 148.0, 80.0, 20.0), (F, 12.5, 600), Align::Start, k.dim, 1.0);
        p.text(&f(z), b(l + w - 80.0, x.t + 148.0, 80.0, 20.0), (F, 12.5, 600), Align::End, k.dim, 1.0);
    }
    p.seeks(b(l, x.t + 120.0, w, 28.0));
    let playing = m.is_some_and(|m| m.playing);
    let cx = l + w / 2.0;
    let y = x.b - 64.0;
    for (i, (g, h, dx, bw, rgb)) in [("skip_previous", Ctl::Previous, -84.0, 42.0, k.sheet), (if playing { "pause" } else { "play_arrow" }, Ctl::PlayPause, -34.0, 68.0, k.a), ("skip_next", Ctl::Next, 42.0, 42.0, k.sheet)].into_iter().enumerate() {
        let at = button(p, k, 30 + i, b(cx + dx, y, bw, 44.0), rgb, Some(Hit::Panel(h)), false);
        p.ico(g, (at.l + at.r) / 2.0, (at.t + at.b) / 2.0, 24.0, if i == 1 { k.on } else { k.ink }, true);
    }
}

fn month(p: &mut P, k: &Book, x: Box2) {
    sticker(p, k, x, k.paper);
    let k = *k;
    p.calendar(Box2::new(x.l + 12.0, x.t + 12.0, x.r - 12.0, x.b - 10.0), (F, 12.5), (k.ink, k.dim, k.on), move |p, x, y| {
        p.rr(b(x - 13.0, y - 12.0, 26.0, 24.0), 7.0, k.line, 1.0);
        p.rr(b(x - 11.5, y - 10.5, 23.0, 21.0), 5.5, k.a, 1.0);
    });
}

/// The machine in blocks, and what has come in.
fn side(p: &mut P, k: &Book, x: Box2) {
    let top = b(x.l, x.t, x.w(), 228.0);
    sticker(p, k, top, k.paper);
    head(p, k, top, "This machine");
    let list = [("memory", p.d.cpu, k.b), ("developer_board", sys_link::gpu().0, k.a), ("memory_alt", p.d.ram, k.r), ("hard_drive", sys_link::storage().map(|(u, a)| (u / a.max(1.0) * 100.0) as f32), k.g)];
    for (i, (g, v, rgb)) in list.into_iter().enumerate() {
        let y = top.t + 44.0 + i as f32 * 44.0;
        let at = button(p, k, 40 + i, b(top.l + 15.0, y, 34.0, 32.0), rgb, None, false);
        p.ico(g, (at.l + at.r) / 2.0, (at.t + at.b) / 2.0, 19.0, k.on, false);
        let lit = p.gauge("load", i, v.unwrap_or(0.0) / 100.0, SOFT) * 11.0;
        for j in 0..11 {
            let q = b(top.l + 62.0 + j as f32 * 16.0, y + 6.0, 13.0, 20.0);
            p.rr(q, 3.5, k.line, 1.0);
            p.rr(q.grow(-1.5), 2.5, if (j as f32) < lit.max(0.02) && v.is_some() { rgb } else { k.well }, 1.0);
        }
        p.text(&v.map_or("--".into(), |v| format!("{v:.0}%")), b(top.r - 62.0, y, 48.0, 32.0), (F, 12.5, 700), Align::End, k.ink, 1.0);
    }
    let low = Box2::new(x.l, x.t + 246.0, x.r, x.b);
    sticker(p, k, low, k.paper);
    head(p, k, low, "Came in");
    let notes = p.notes();
    if notes.is_empty() {
        p.ico("inbox", (low.l + low.r) / 2.0, low.t + 142.0, 44.0, k.dim, false);
        p.text("Nothing new", b(low.l, low.t + 172.0, low.w(), 24.0), (F, 14.0, 600), Align::Center, k.dim, 1.0);
    }
    for (i, n) in notes.iter().take(4).enumerate() {
        let q = b(low.l + 15.0, low.t + 44.0 + i as f32 * 66.0, low.w() - 34.0, 56.0);
        let at = button(p, k, 50 + i, q, k.sheet, Some(Hit::Notif(n.id)), false);
        p.text(&n.summary, b(at.l + 14.0, at.t + 7.0, at.w() - 56.0, 22.0), (F, 13.5, 800), Align::Start, k.ink, 1.0);
        p.text(&n.body, b(at.l + 14.0, at.t + 28.0, at.w() - 56.0, 20.0), (F, 12.0, 500), Align::Start, k.dim, 1.0);
        let c = b(at.r - 40.0, at.t + 12.0, 32.0, 32.0);
        p.hit(c, Hit::NotifClose(n.id));
        p.ico("close", c.l + 16.0, c.t + 16.0, 17.0, k.dim, false);
    }
}

fn search(p: &mut P, k: &Book, x: Box2) {
    p.solid(x);
    sticker(p, k, x, k.paper);
    let f = b(x.l + 20.0, x.t + 20.0, x.w() - 40.0, 54.0);
    p.rr(f, 12.0, k.line, 1.0);
    p.rr(f.grow(-2.0), 10.0, k.sheet, 1.0);
    p.ico("search", f.l + 28.0, f.t + 27.0, 22.0, k.ink, false);
    p.field(b(f.l + 52.0, f.t, f.w() - 70.0, 54.0), (F, 17.0, 600), k.ink, k.dim);
    let rows = p.rows();
    let sel = p.st.launcher.selected.min(rows.len().saturating_sub(1));
    let (w, h) = ((x.w() - 40.0) / 4.0, 122.0);
    let rgb = [k.b, k.y, k.r, k.a, k.g, k.b, k.a, k.r, k.g, k.y, k.b, k.a];
    if !rows.is_empty() {
        // The mark is one sticker that travels.
        let (mx, my) = (p.to("sel.x", 0, (sel % 4) as f32 * w, BOUNCE), p.to("sel.y", 0, (sel / 4) as f32 * h, BOUNCE));
        let q = b(x.l + 20.0 + mx + 6.0, x.t + 88.0 + my + 4.0, w - 12.0, h - 10.0);
        p.tilt(-2.0, (q.l + q.r) / 2.0, (q.t + q.b) / 2.0, |p| {
            p.rr(b(q.l + 4.0, q.t + 4.0, q.w(), q.h()), 13.0, k.line, 1.0);
            p.rr(q, 13.0, k.line, 1.0);
            p.rr(q.grow(-2.0), 11.0, k.y, 1.0);
        });
    }
    for (i, r) in rows.iter().take(12).enumerate() {
        let q = b(x.l + 20.0 + (i % 4) as f32 * w, x.t + 88.0 + (i / 4) as f32 * h, w, h);
        p.hit(q, Hit::LauncherItem(i));
        let cx = q.l + w / 2.0;
        let at = button(p, k, 60 + i, b(cx - 27.0, q.t + 17.0, 54.0, 52.0), if i == sel { k.sheet } else { rgb[i] }, None, false);
        p.row_icon(r, b((at.l + at.r) / 2.0 - 16.0, (at.t + at.b) / 2.0 - 16.0, 32.0, 32.0), k.on);
        p.text(&r.name, b(q.l + 10.0, q.t + 80.0, w - 20.0, 24.0), (F, 12.5, 700), Align::Center, if i == sel { k.on } else { k.ink }, 1.0);
    }
    if rows.is_empty() {
        p.text("Nothing found", b(x.l, x.t + 200.0, x.w(), 40.0), (F, 16.0, 700), Align::Center, k.dim, 1.0);
    }
}

fn verbs(p: &mut P, k: &Book, x: Box2) {
    p.solid(x);
    sticker(p, k, x, k.paper);
    let sel = p.st.session_selected;
    let w = (x.w() - 32.0) / 4.0;
    for (i, (g, name)) in p.verbs().into_iter().enumerate() {
        let q = b(x.l + 16.0 + i as f32 * w + 7.0, x.t + 18.0, w - 14.0, 62.0);
        let at = button(p, k, 80 + i, q, [k.y, k.r, k.b, k.g][i], Some(Hit::SessionButton(i)), i == sel);
        p.ico(g, (at.l + at.r) / 2.0, (at.t + at.b) / 2.0, 28.0, k.on, false);
        p.text(name, b(q.l - 7.0, x.b - 42.0, w, 24.0), (F, 13.0, if i == sel { 800 } else { 600 }), Align::Center, k.ink, 1.0);
    }
}

fn volume(p: &mut P, k: &Book) {
    let on = p.open(Kind::Osd);
    let t = p.yes("osd", 0, on, if on { (240.0, 0.55) } else { (420.0, 1.0) });
    if t < 0.01 {
        return;
    }
    let o = p.osd();
    let x = p.place(Kind::Osd, 456.0, o.deep(46.0) + 12.0, 20.0);
    let x = p.back(Kind::Osd, x, if matches!(p.side(Kind::Osd), Side::Left | Side::Right) { 500.0 } else { x.h() + 90.0 } * (1.0 - t));
    let (cx, cy) = ((x.l + x.r) / 2.0, (x.t + x.b) / 2.0);
    p.tilt(4.0 * (1.0 - t), cx, cy, |p| {
        p.solid(x);
        sticker(p, k, x, k.paper);
        if let Some((g, line)) = &o.notice {
            p.ico(g, x.l + 32.0, x.t + 29.0, 23.0, k.ink, true);
            p.text(line, b(x.l + 60.0, x.t, x.w() - 76.0, 58.0), (F, 16.0, 700), Align::Start, k.ink, 1.0);
            return;
        }
        for (i, (s, l, g, v)) in o.levels.iter().enumerate() {
            let y = x.t + 6.0 + i as f32 * 46.0;
            p.ico(g, x.l + 32.0, y + 23.0, 23.0, k.ink, true);
            let rgb = |i| if *s == Slider::Brightness { k.y } else if i > 16 { k.r } else { k.b };
            for i in 0..20 {
                let q = b(x.l + 58.0 + i as f32 * 14.4, y + 12.0, 11.6, 22.0);
                p.rr(q, 3.5, k.line, 1.0);
                p.rr(q.grow(-1.5), 2.5, if (i as f32) < v * 20.0 - 0.01 { rgb(i) } else { k.well }, 1.0);
            }
            let rail = b(x.l + 58.0, y + 4.0, 288.0, 38.0);
            p.hit(rail, Hit::Level(*l, p.px(&rail)));
            p.text(&format!("{:.0}", v * 100.0), b(x.l + 350.0, y, 48.0, 46.0), (F, 20.0, 800), Align::Center, k.ink, 1.0);
            if *s == Slider::Brightness {
                let at = button(p, k, 95, b(x.r - 52.0, y + 7.0, 34.0, 32.0), if o.schedule { k.y } else { k.sheet }, Some(Hit::BrightnessSchedule), o.schedule);
                p.ico("schedule", (at.l + at.r) / 2.0, (at.t + at.b) / 2.0, 18.0, if o.schedule { k.on } else { k.ink }, false);
            }
        }
        if o.schedule {
            p.schedule(b(x.l + 12.0, x.t + 6.0 + o.levels.len() as f32 * 46.0, x.w() - 16.0, SCHEDULE.1));
        }
    });
    p.mark(x.grow(24.0));
}

fn letter(p: &mut P, k: &Book) {
    let feel = (210.0, 0.56);
    let notes = if p.open(Kind::Dashboard) { Vec::new() } else { p.letters(82.0, 16.0, feel) };
    if notes.is_empty() {
        return;
    }
    let all = p.place(Kind::Notifications, 380.0, column(&notes, 16.0), 18.0);
    let far = if matches!(p.side(Kind::Notifications), Side::Left | Side::Right) { 440.0 } else { 160.0 };
    for (i, l) in notes.iter().enumerate() {
        let (n, t) = (&l.n, l.come);
        let x = p.back(Kind::Notifications, l.at(all), far * (1.0 - t));
        // One leans one way, the next the other.
        let lean = if i % 2 == 0 { -1.6 } else { 1.2 };
        p.tilt(lerp(11.0, lean, t), (x.l + x.r) / 2.0, (x.t + x.b) / 2.0, |p| {
            p.solid(x);
            p.hit(x, Hit::Notif(n.id));
            sticker(p, k, x, k.paper);
            let at = button(p, k, 90, b(x.l + 15.0, x.t + 14.0, 52.0, 52.0), k.g, None, false);
            p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), at, (F, 24.0, 800), Align::Center, k.on, 1.0);
            p.text(&n.summary, b(x.l + 84.0, x.t + 14.0, 230.0, 26.0), (F, 15.5, 800), Align::Start, k.ink, 1.0);
            p.says(l, b(x.l + 84.0, x.t + 40.0, 240.0, 24.0), (F, 13.0, 500), k.dim, 1.0);
            let c = b(x.r - 44.0, x.t + 25.0, 32.0, 32.0);
            p.hit(c, Hit::NotifClose(n.id));
            p.ico("close", c.l + 16.0, c.t + 16.0, 17.0, k.dim, false);
        });
        p.mark(x.grow(24.0));
    }
}
