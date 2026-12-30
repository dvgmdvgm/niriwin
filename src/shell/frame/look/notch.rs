//! **Notch**: one cut in the top edge that turns into whatever is asked for (ADR 0020).

use super::*;

const F: Face = Face::Sans;

/// The cut: `w` by `h` under the edge round `cx`, its shoulders of radius `e` running into the edge.
fn cut(cx: f32, w: f32, h: f32, e: f32, r: f32) -> Outline {
    let (l, k) = (cx - w / 2.0, cx + w / 2.0);
    let r = r.min(h / 2.0);
    let e = e.min(h - r).max(0.0);
    vec![
        Cmd::Move(l - e, 0.0),
        Cmd::Arc { x: l, y: e, r: e, cw: true },
        Cmd::Line(l, h - r),
        Cmd::Arc { x: l + r, y: h, r, cw: false },
        Cmd::Line(k - r, h),
        Cmd::Arc { x: k, y: h - r, r, cw: false },
        Cmd::Line(k, e),
        Cmd::Arc { x: k + e, y: 0.0, r: e, cw: true },
        Cmd::Close,
    ]
}

/// A capsule of glass over the wallpaper.
fn capsule(p: &mut P, x: Box2) {
    let mut o = Outline::new();
    crate::model::frame::rounded(&mut o, &x, x.h() / 2.0);
    if let (Some(w), Some(g)) = (p.wall(), p.shape(&o)) {
        p.glass(&w, &g, 1.0);
        gfx::fill_geometry(p.kit, &g, p.c.ground, 0.62);
    }
    p.stroke(x, 99.0, 1.0, 0xFF_FF_FF, 0.10);
    p.solid(x);
}

fn card(p: &P, x: Box2) {
    p.rr(x, 18.0, 0xFF_FF_FF, 0.07);
}

pub fn paint(p: &mut P) {
    let c = p.c;
    let home = p.home(Side::Top);
    if home {
        let l = left(p);
        let r = right(p);
        p.take(Side::Top, 0.0, l);
        p.take(Side::Top, r, p.w);
    }
    if p.home(Side::Bottom) {
        dock(p);
    }

    let main = p.open(Kind::Dashboard) || p.open(Kind::Launcher);
    let power = p.open(Kind::Session);
    let note = p.note();
    let osd = p.open(Kind::Osd);
    // One thing at a time, the most asked for first.
    let which = if main { 0 } else if power { 1 } else if osd { 2 } else if note.is_some() { 3 } else { 4 };
    let wide = (p.w - 80.0).min(1000.0);
    let idle = if p.media().is_some() { 316.0 } else { 236.0 };
    let (tw, th) = [(wide, 414.0), (388.0, 104.0), (330.0, 52.0), (424.0, 92.0), (idle, if home { 44.0 } else { -4.0 })][which];
    let feel = if which == 4 { SOFT } else { BOUNCE };
    let w = p.to("w", 0, tw, feel);
    let h = p.to("h", 0, th, feel).max(if home { 30.0 } else { 0.0 });
    let big = p.yes("big", 0, main, SOFT);
    let cx = p.w / 2.0;
    if home {
        p.take(Side::Top, cx - idle / 2.0 - 16.0, cx + idle / 2.0 + 16.0);
    } else if h < 2.0 {
        // Put away, it comes out of the edge when it is asked for.
        p.behind(false, true, Box2::default());
        return;
    }
    let r = lerp(20.0, 30.0, big);
    let e = lerp(16.0, 26.0, big);
    let body = b(cx - w / 2.0 - e, 0.0, w + 2.0 * e, h);

    // What is behind it: the desktop as it was when it opened, else the wallpaper.
    let area = b(cx - wide / 2.0 - 40.0, 0.0, wide + 80.0, 460.0);
    let shot = p.behind(which != 4, h < 46.0, area);
    if big > 0.01 {
        p.shade(b(cx - w / 2.0, -20.0, w, h + 20.0), r, 16.0, 6.0, 0.45 * big);
    }
    if let Some(g) = p.shape(&cut(cx, w, h, e, r)) {
        if let Some(s) = shot.or_else(|| p.wall()) {
            p.glass(&s, &g, 1.0);
        }
        gfx::fill_geometry(p.kit, &g, c.ground, 0.80);
    }
    p.solid(b(cx - w / 2.0, 0.0, w, h));
    p.mark(body.grow(3.0));

    // Each content comes up as the body reaches it, and is gone before the next one shows.
    let kit = p.kit;
    let clip = p.px(&b(cx - w / 2.0, 0.0, w, h));
    let shown: [f32; 5] = std::array::from_fn(|i| p.yes("in", i, which == i, if which == i { (150.0, 1.0) } else { (900.0, 1.0) }));
    gfx::clip(kit, clip, || {
        for (i, a) in shown.into_iter().enumerate() {
            p.scene(a * a, 0.94 + 0.06 * a, cx, 0.0, |p| match i {
                0 => panel(p, b(cx - wide / 2.0 + 14.0, 14.0, wide - 28.0, 386.0)),
                1 => verbs(p, b(cx - 180.0, 12.0, 360.0, 80.0)),
                2 => volume(p, b(cx - 150.0, 0.0, 300.0, 50.0)),
                3 => {
                    if let Some(n) = &note {
                        letter(p, n, b(cx - 196.0, 8.0, 392.0, 76.0));
                    }
                }
                _ => rest(p, b(cx - idle / 2.0 + 8.0, 0.0, idle - 16.0, 44.0)),
            });
        }
    });
}

/// The left end; where it ends.
fn left(p: &mut P) -> f32 {
    let c = p.c;
    let x = b(8.0, 8.0, 32.0, 32.0);
    capsule(p, x);
    let over = p.hit(x, Hit::Logo);
    let k = p.yes("logo", 0, over, QUICK);
    p.ico("apps", 24.0, 24.0, 17.0 + 2.0 * k, c.ink, false);
    let desks = p.desks();
    let mut at = 48.0 + 4.0;
    let ws: Vec<f32> = desks.iter().enumerate().map(|(i, d)| p.to("ws", i, if d.active { 56.0 } else { 24.0 }, BOUNCE)).collect();
    let all: f32 = ws.iter().sum::<f32>() + 8.0;
    let row = b(48.0, 8.0, all, 32.0);
    capsule(p, row);
    p.hit(row, Hit::Pill);
    for (i, d) in desks.iter().enumerate() {
        let cell = b(at, 8.0, ws[i], 32.0);
        let over = p.hit(cell, Hit::Workspace(i));
        let t = p.yes("ws.on", i, d.active, SOFT);
        let small = if d.apps.is_empty() { 2.6 } else { 4.2 } + if over { 1.2 } else { 0.0 };
        let (cw, ch) = (lerp(small * 2.0, ws[i] - 8.0, t), lerp(small * 2.0, 18.0, t));
        let rgb = gfx::mix(if d.apps.is_empty() { c.dim } else { c.ink }, c.accent, t);
        p.rr(b(cell.l + (ws[i] - cw) / 2.0, 24.0 - ch / 2.0, cw, ch), 99.0, rgb, 1.0);
        if d.active {
            p.text(d.number(), cell, (F, 12.0, 700), Align::Center, c.on, t);
        }
        at += ws[i];
    }
    row.r
}

/// The right end; where it begins.
fn right(p: &mut P) -> f32 {
    let c = p.c;
    let mut x = p.w - 8.0;
    // The time and the sky.
    let clock = p.clock();
    let sky = p.weather();
    let f = (F, 14.5, 650);
    let cw = p.wide(&clock, f) + 22.0;
    let ww = sky.as_ref().map_or(0.0, |s| p.wide(&format!("{:.0}°", s.temp), (F, 13.5, 500)) + 26.0);
    let a = b(x - cw - ww, 8.0, cw + ww, 32.0);
    capsule(p, a);
    p.hit(a, Hit::Clock);
    if let Some(s) = &sky {
        p.ico(&s.icon, a.l + 18.0, 24.0, 17.0, c.second, true);
        p.text(&format!("{:.0}°", s.temp), b(a.l + 30.0, 8.0, ww, 32.0), (F, 13.5, 500), Align::Start, c.dim, 1.0);
    }
    p.text(&clock, b(a.r - cw, 8.0, cw, 32.0), f, Align::Center, c.ink, 1.0);
    x = a.l - 8.0;
    let st = p.status();
    let sw = st.iter().map(|s| 24.0 + s.1.as_ref().map_or(0.0, |t| p.wide(t, (F, 12.5, 600)) + 4.0)).sum::<f32>() + 10.0;
    let a = b(x - sw, 8.0, sw, 32.0);
    capsule(p, a);
    p.hit(a, Hit::Clock);
    let mut at = a.l + 5.0;
    for (g, t) in &st {
        p.ico(g, at + 12.0, 24.0, 16.5, c.ink, false);
        at += 24.0;
        if let Some(t) = t {
            let w = p.wide(t, (F, 12.5, 600));
            p.text(t, b(at - 1.0, 8.0, w + 2.0, 32.0), (F, 12.5, 600), Align::Start, c.ink, 1.0);
            at += w + 4.0;
        }
    }
    x = a.l - 8.0;
    let n = p.tray_count();
    if n > 0 {
        let a = b(x - n as f32 * 26.0 - 10.0, 8.0, n as f32 * 26.0 + 10.0, 32.0);
        capsule(p, a);
        p.tray(x - 5.0, 24.0, 16.0, 26.0);
        x = a.l - 8.0;
    }
    x + 8.0
}

/// The programs used most, as the launcher ranks them with nothing typed.
fn dock(p: &mut P) {
    let c = p.c;
    if !p.st.launcher.query.is_empty() {
        return;
    }
    let rows = p.rows();
    let n = rows.len().min(7) as f32;
    if n < 1.0 {
        return;
    }
    let y = p.h - 55.0;
    let body = b(p.w / 2.0 - (n * 46.0 + 10.0) / 2.0, y, n * 46.0 + 10.0, 48.0);
    capsule(p, body);
    p.take(Side::Bottom, body.l, body.r);
    // An icon under the pointer stands up out of the dock.
    p.mark(b(body.l - 6.0, y - 18.0, body.w() + 12.0, 70.0));
    for (i, r) in rows.iter().take(7).enumerate() {
        let cell = b(body.l + 5.0 + i as f32 * 46.0, y, 46.0, 48.0);
        let over = p.hit(cell, Hit::LauncherItem(i)) && !p.open(Kind::Launcher);
        let k = p.yes("dock", i, over, BOUNCE);
        let s = 32.0 + 5.0 * k;
        p.row_icon(r, b(cell.l + 23.0 - s / 2.0, y + 24.0 - s / 2.0 - 7.0 * k, s, s), c.ink);
    }
}

fn rest(p: &mut P, x: Box2) {
    let c = p.c;
    p.hit(x, Hit::Clock);
    let y = x.t + 22.0;
    let Some(m) = p.media() else {
        let d = p.date();
        p.text(&d, x, (F, 14.0, 600), Align::Center, c.ink, 1.0);
        return;
    };
    p.cover(b(x.l, 8.0, 28.0, 28.0), 9.0);
    let r = b(x.l + 38.0, 8.0, x.w() - 74.0, 28.0);
    p.wave(r.l, r.r, y, 4.0, c.accent, gfx::mix(c.ground, c.ink, 0.30), false);
    p.ico(if m.playing { "pause" } else { "play_arrow" }, x.r - 14.0, y, 19.0, c.ink, true);
    p.hit(b(x.r - 30.0, 6.0, 32.0, 32.0), Hit::Panel(Ctl::PlayPause));
}

fn volume(p: &mut P, x: Box2) {
    let c = p.c;
    let (glyph, v, line, l) = p.osd();
    p.ico(glyph, x.l + 14.0, x.t + 25.0, 20.0, c.ink, false);
    if let Some(t) = line {
        p.text(&t, b(x.l + 36.0, x.t, x.w() - 40.0, 50.0), (F, 15.0, 600), Align::Start, c.ink, 1.0);
        return;
    }
    let rail = b(x.l + 36.0, x.t + 21.0, x.w() - 84.0, 8.0);
    p.rr(rail, 4.0, c.ink, 0.18);
    let k = p.frac("vol", 0, v, BOUNCE).clamp(0.0, 1.0);
    p.rr(b(rail.l, rail.t, (rail.w() * k).max(8.0), 8.0), 4.0, c.accent, 1.0);
    p.hit(rail.grow(10.0), Hit::Level(l, p.px(&rail)));
    p.text(&format!("{:.0}", v * 100.0), b(x.r - 44.0, x.t, 44.0, 50.0), (F, 19.0, 700), Align::End, c.ink, 1.0);
}

fn letter(p: &mut P, n: &crate::shell::frame::notifs::Notif, x: Box2) {
    let c = p.c;
    p.hit(x, Hit::Notif(n.id));
    let a = b(x.l + 6.0, x.t + 12.0, 48.0, 48.0);
    p.rr(a, 16.0, c.accent, 1.0);
    p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), a, (F, 22.0, 700), Align::Center, c.on, 1.0);
    p.text(&n.summary, b(a.r + 14.0, x.t + 13.0, x.w() - 110.0, 24.0), (F, 16.0, 700), Align::Start, c.ink, 1.0);
    p.text(&n.body, b(a.r + 14.0, x.t + 36.0, x.w() - 110.0, 22.0), (F, 14.0, 450), Align::Start, c.dim, 1.0);
    let k = b(x.r - 38.0, x.t + 20.0, 32.0, 32.0);
    if p.hit(k, Hit::NotifClose(n.id)) {
        p.rr(k, 16.0, c.ink, 0.12);
    }
    p.ico("close", k.l + 16.0, k.t + 16.0, 16.0, c.dim, false);
}

fn verbs(p: &mut P, x: Box2) {
    let c = p.c;
    let sel = p.st.session_selected;
    let w = x.w() / 4.0;
    let at = p.to("verb", 0, sel as f32 * w, BOUNCE);
    p.rr(b(x.l + at + 4.0, x.t, w - 8.0, x.h()), 24.0, c.accent, 1.0);
    for (i, (g, name)) in p.verbs().into_iter().enumerate() {
        let cell = b(x.l + i as f32 * w + 4.0, x.t, w - 8.0, x.h());
        let over = p.hit(cell, Hit::SessionButton(i));
        let ink = if i == sel { c.on } else { c.ink };
        if over && i != sel {
            p.rr(cell, 24.0, c.ink, 0.10);
        }
        p.ico(g, cell.l + cell.w() / 2.0, x.t + 30.0, 25.0, ink, false);
        p.text(name, b(cell.l, x.t + 48.0, cell.w(), 22.0), (F, 13.0, 600), Align::Center, ink, 1.0);
    }
}

fn panel(p: &mut P, x: Box2) {
    let c = p.c;
    let tab = p.m.tab.min(2);
    // The rail: the mark's two edges arrive one after the other.
    let (lead, trail) = (p.to("tab.a", 0, tab as f32 * 56.0, (420.0, 0.9)), p.to("tab.b", 0, tab as f32 * 56.0, (150.0, 0.9)));
    p.hit(b(x.l, x.t, 48.0, 170.0), Hit::Tabs);
    p.rr(Box2::new(x.l, x.t + lead.min(trail), x.l + 48.0, x.t + lead.max(trail) + 48.0), 16.0, c.accent, 1.0);
    for (i, g) in ["apps", "monitoring", "power_settings_new"].into_iter().enumerate() {
        let cell = b(x.l, x.t + i as f32 * 56.0, 48.0, 48.0);
        if p.hit(cell, Hit::Tab(i)) && i != tab {
            p.rr(cell, 16.0, c.ink, 0.10);
        }
        p.ico(g, cell.l + 24.0, cell.t + 24.0, 21.0, if i == tab { c.on } else { c.ink }, i == tab);
    }
    let shelf = b(x.l, x.b - 48.0, 48.0, 48.0);
    if p.hit(shelf, Hit::Panel(Ctl::Configurator)) {
        p.rr(shelf, 16.0, c.ink, 0.10);
    }
    p.ico("settings", shelf.l + 24.0, shelf.t + 24.0, 21.0, c.dim, false);

    // The levels stand at the right end whatever the tab.
    let both = p.has_brightness();
    let lw = if both { 100.0 } else { 44.0 };
    slider(p, b(x.r - 44.0, x.t, 44.0, x.h()), super::super::Slider::Volume, "volume_up");
    if both {
        slider(p, b(x.r - 100.0, x.t, 44.0, x.h()), super::super::Slider::Brightness, "light_mode");
    }
    let q = Box2::new(x.l + 60.0, x.t, x.r - lw - 12.0, x.b);
    match tab {
        0 => home(p, q),
        1 => machine(p, q),
        _ => verbs(p, b(q.l + (q.w() - 460.0) / 2.0, q.t + 140.0, 460.0, 96.0)),
    }
}

fn slider(p: &mut P, x: Box2, s: super::super::Slider, glyph: &str) {
    let c = p.c;
    p.rr(x, 22.0, 0xFF_FF_FF, 0.08);
    let v = p.level(if s == super::super::Slider::Volume { Level::Volume } else { Level::Brightness });
    let k = p.frac("lev", s as usize, v, BOUNCE).clamp(0.0, 1.0);
    p.rr(Box2::new(x.l, x.b - (x.h() * k).max(44.0), x.r, x.b), 20.0, c.accent, 1.0);
    p.ico(glyph, x.l + 22.0, x.b - 22.0, 20.0, c.on, true);
    p.hit(x, Hit::Slider(s, p.px(&x)));
}

fn home(p: &mut P, x: Box2) {
    let c = p.c;
    let (a, m) = (268.0, 252.0);
    // Search and the programs.
    let f = b(x.l, x.t, a, 44.0);
    p.rr(f, 15.0, 0xFF_FF_FF, 0.08);
    p.ico("search", f.l + 22.0, f.t + 22.0, 19.0, c.dim, false);
    let t = b(f.l + 42.0, f.t, a - 54.0, 44.0);
    if p.open(Kind::Launcher) {
        p.field(t, (F, 15.0, 500), c.ink, c.dim);
    } else {
        p.text("Search programs", t, (F, 15.0, 500), Align::Start, c.dim, 1.0);
        p.hit(f, Hit::Logo);
    }
    let rows = p.rows();
    let sel = p.st.launcher.selected.min(rows.len().saturating_sub(1));
    if p.open(Kind::Launcher) && !rows.is_empty() {
        let y = p.to("row", 0, sel as f32 * 47.0, BOUNCE);
        p.rr(b(x.l, x.t + 54.0 + y, a, 46.0), 15.0, 0xFF_FF_FF, 0.12);
    }
    for (i, r) in rows.iter().enumerate() {
        let y = x.t + 54.0 + i as f32 * 47.0;
        let cell = b(x.l, y, a, 46.0);
        if p.hit(cell, Hit::LauncherItem(i)) {
            p.rr(cell, 15.0, 0xFF_FF_FF, 0.07);
        }
        p.row_icon(r, b(x.l + 9.0, y + 8.0, 30.0, 30.0), c.ink);
        p.text(&r.name, b(x.l + 50.0, y, a - 60.0, 46.0), (F, 15.0, 550), Align::Start, c.ink, 1.0);
    }
    if rows.is_empty() {
        p.text("Nothing found", b(x.l, x.t + 54.0, a, 46.0), (F, 15.0, 500), Align::Center, c.dim, 1.0);
    }
    // Switches, music, the month.
    let l = x.l + a + 12.0;
    let sw = p.switches();
    let n = sw.len().clamp(1, 5) as f32;
    let cw = (m - (n - 1.0) * 7.0) / n;
    for (i, s) in sw.iter().take(5).enumerate() {
        let cell = b(l + i as f32 * (cw + 7.0), x.t, cw, 44.0);
        let over = p.hit(cell, Hit::Panel(s.act));
        let on = p.yes("sw", i, s.on, BOUNCE).clamp(0.0, 1.2);
        p.rr(cell, 0.0 + lerp(14.0, 22.0, on), gfx::mix(gfx::mix(c.ground, c.ink, if over { 0.20 } else { 0.12 }), c.accent, on.min(1.0)), 1.0);
        p.ico(s.icon, cell.l + cw / 2.0, cell.t + 22.0, 19.0, if s.on { c.on } else { c.ink }, false);
    }
    let mb = b(l, x.t + 55.0, m, 96.0);
    if let Some(t) = p.media() {
        p.cover(mb, 18.0);
        p.rr(mb, 18.0, 0x0C_08_04, 0.58);
        p.text(&t.title, b(mb.l + 13.0, mb.t + 10.0, m - 74.0, 22.0), (F, 15.0, 700), Align::Start, c.ink, 1.0);
        p.text(&t.artist, b(mb.l + 13.0, mb.t + 31.0, m - 74.0, 20.0), (F, 13.0, 450), Align::Start, c.ink, 0.8);
        let by = mb.b - 22.0;
        for (dx, g, h) in [(18.0, "skip_previous", Ctl::Previous), (m - 18.0, "skip_next", Ctl::Next)] {
            p.hit(b(mb.l + dx - 16.0, by - 16.0, 32.0, 32.0), Hit::Panel(h));
            p.ico(g, mb.l + dx, by, 19.0, c.ink, true);
        }
        p.wave(mb.l + 40.0, mb.r - 40.0, by, 4.0, c.accent, gfx::mix(c.ground, c.ink, 0.45), true);
        let pp = b(mb.r - 52.0, mb.t + 11.0, 40.0, 40.0);
        let k = p.yes("pp", 0, t.playing, BOUNCE);
        p.rr(pp, lerp(20.0, 13.0, k), c.accent, 1.0);
        p.ico(if t.playing { "pause" } else { "play_arrow" }, pp.l + 20.0, pp.t + 20.0, 21.0, c.on, true);
        p.hit(pp, Hit::Panel(Ctl::PlayPause));
    } else {
        card(p, mb);
        p.ico("music_note", mb.l + m / 2.0, mb.t + 38.0, 24.0, c.dim, false);
        p.text("Nothing is playing", b(mb.l, mb.t + 54.0, m, 24.0), (F, 13.5, 500), Align::Center, c.dim, 1.0);
    }
    let cb = Box2::new(l, mb.b + 11.0, l + m, x.b);
    card(p, cb);
    let t = p.time();
    p.text(MONTHS[(t.month as usize + 11) % 12], b(cb.l + 14.0, cb.t + 8.0, 150.0, 24.0), (F, 14.0, 650), Align::Start, c.ink, 1.0);
    let (days, today) = p.month();
    let (gw, gh) = ((m - 20.0) / 7.0, (cb.h() - 62.0) / (days.len() / 7) as f32);
    for (i, d) in WEEK.iter().enumerate() {
        p.text(d, b(cb.l + 10.0 + i as f32 * gw, cb.t + 32.0, gw, 20.0), (F, 12.0, 500), Align::Center, c.dim, 1.0);
    }
    for (i, d) in days.iter().enumerate().filter(|x| *x.1 > 0) {
        let cell = b(cb.l + 10.0 + (i % 7) as f32 * gw, cb.t + 53.0 + (i / 7) as f32 * gh, gw, gh);
        if *d == today {
            p.rr(b(cell.l + 1.0, cell.t + gh / 2.0 - 12.0, gw - 2.0, 24.0), 12.0, c.accent, 1.0);
        }
        p.text(&d.to_string(), cell, (F, 13.0, if *d == today { 750 } else { 450 }), Align::Center, if *d == today { c.on } else { c.ink }, 1.0);
    }
    // The notifications.
    let nb = Box2::new(cb.r + 12.0, x.t, x.r, x.b);
    card(p, nb);
    p.text("Notifications", b(nb.l + 16.0, nb.t + 10.0, 160.0, 26.0), (F, 16.0, 700), Align::Start, c.ink, 1.0);
    let notes = p.notes();
    if notes.is_empty() {
        p.ico("notifications_off", (nb.l + nb.r) / 2.0, nb.t + nb.h() / 2.0 - 8.0, 32.0, c.dim, false);
        p.text("All quiet", b(nb.l, nb.t + nb.h() / 2.0 + 14.0, nb.w(), 24.0), (F, 14.0, 500), Align::Center, c.dim, 1.0);
    }
    for (i, n) in notes.iter().take(5).enumerate() {
        let r = b(nb.l + 10.0, nb.t + 44.0 + i as f32 * 66.0, nb.w() - 20.0, 60.0);
        p.rr(r, 15.0, 0xFF_FF_FF, 0.07);
        p.hit(r, Hit::Notif(n.id));
        p.text(&n.summary, b(r.l + 13.0, r.t + 8.0, r.w() - 50.0, 22.0), (F, 14.5, 650), Align::Start, c.ink, 1.0);
        p.text(&n.body, b(r.l + 13.0, r.t + 30.0, r.w() - 50.0, 20.0), (F, 13.0, 450), Align::Start, c.dim, 1.0);
        let k = b(r.r - 34.0, r.t + 15.0, 30.0, 30.0);
        p.hit(k, Hit::NotifClose(n.id));
        p.ico("close", k.l + 15.0, k.t + 15.0, 15.0, c.dim, false);
    }
}

fn machine(p: &mut P, x: Box2) {
    let c = p.c;
    let (gpu, heat) = sys_link::gpu();
    let mem = sys_link::memory_gib();
    let disk = sys_link::storage();
    let cards = [
        ("Processor", p.d.cpu.map(|v| v / 100.0), sys_link::cpu_temp().map(|t| format!("{t:.0}°")).unwrap_or_default(), c.accent),
        ("Graphics", gpu.map(|v| v / 100.0), heat.map(|t| format!("{t:.0}°")).unwrap_or_default(), c.second),
        ("Memory", p.d.ram.map(|v| v / 100.0), mem.map(|(u, a)| format!("{u:.1} of {a:.0} GB")).unwrap_or_default(), 0x8F_D0_C0),
        ("Storage", disk.map(|(u, a)| (u / a.max(1.0)) as f32), String::new(), 0xD8_B4_E8),
    ];
    let w = (x.w() - 36.0) / 4.0;
    for (i, (name, v, note, rgb)) in cards.into_iter().enumerate() {
        let r = b(x.l + i as f32 * (w + 12.0), x.t, w, x.h());
        card(p, r);
        p.text(name, b(r.l, r.t + 20.0, w, 24.0), (F, 16.0, 600), Align::Center, c.dim, 1.0);
        let (cx, cy) = (r.l + w / 2.0, r.t + 176.0);
        let k = p.gauge("load", i, v.unwrap_or(0.0).clamp(0.0, 1.0), SOFT).clamp(0.0, 1.0);
        let rad = (w * 0.34).min(74.0);
        p.ring(cx, cy, rad, 1.0, 12.0, c.ink, 0.12);
        p.ring(cx, cy, rad, k.max(0.01), 12.0, rgb, 1.0);
        let t = v.map_or("--".into(), |v| format!("{:.0}", v * 100.0));
        p.text(&t, b(cx - 60.0, cy - 26.0, 120.0, 52.0), (F, 38.0, 700), Align::Center, c.ink, 1.0);
        p.text(&note, b(r.l, r.t + 290.0, w, 24.0), (F, 14.0, 500), Align::Center, c.dim, 1.0);
    }
}
