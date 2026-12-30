//! **Shade**: no bar at all (ADR 0020). Words over the wallpaper and a black island; a shade of the desktop
//! itself, blurred, comes down with the switches, and a drawer of programs comes up from the foot.

use super::*;

const F: Face = Face::Sans;
/// The big figures: light over heavy.
const N: Face = Face::Sans;
const GLASS: u32 = 0x8C_C8_F0;

/// Words straight on the wallpaper, with enough of a shadow to be read on a light one.
fn say(p: &P, s: &str, x: Box2, f: (Face, f32, u16), al: Align, rgb: u32, a: f32) {
    let d = (f.1 * 0.05).clamp(1.0, 4.0);
    p.text(s, Box2::new(x.l, x.t + d, x.r, x.b + d), f, al, 0x05_1A_2A, 0.42 * a);
    p.text(s, x, f, al, rgb, a);
}

/// The empty desk's words and cards, under the windows; they make way for what is asked for.
pub fn stage(p: &mut P) {
    let over = p.open(Kind::Dashboard) || p.open(Kind::Launcher) || p.open(Kind::Session);
    let bare = p.empty_desk() && !over && !crate::shell::overview_ui::is_up(p.m.id);
    p.zoom(p.roomy(), |p| home(p, bare));
}

pub fn paint(p: &mut P) {
    let main = p.open(Kind::Dashboard);
    let find = p.open(Kind::Launcher);
    let power = p.open(Kind::Session);
    let over = main || find || power;
    let q = p.yes("q", 0, main, if main { (120.0, 0.74) } else { (190.0, 1.0) });
    let d = p.yes("d", 0, find, if find { (150.0, 0.76) } else { (220.0, 1.0) });
    let o = p.yes("o", 0, power, SOFT);
    let k = q.max(d * 0.72).max(o * 0.8).clamp(0.0, 1.0);

    let z = p.roomy();
    // The shade: the whole desktop, out of focus, as it was when it was asked for.
    let all = b(0.0, 0.0, p.w, p.h);
    let shot = p.behind(over, k < 0.01, all);
    if k > 0.004 {
        let mut whole = Outline::new();
        crate::model::frame::rounded(&mut whole, &all, 0.0);
        if let (Some(s), Some(g)) = (&shot, p.shape(&whole)) {
            p.glass(s, &g, (k * 1.5).min(1.0));
        }
        p.rr(all, 0.0, 0x06_1C_2E, 0.52 * k);
        p.mark(all);
    }
    if over {
        let x = p.px(&all);
        p.region.push(x);
        p.hits.push((x, Hit::Away));
    }
    top(p);
    p.zoom(z, |p| {
        if q > 0.01 {
            shade(p, q);
        }
        if o > 0.01 {
            let (cx, cy) = (p.w / 2.0, p.h / 2.0);
            p.scene(o, 0.9 + 0.1 * o, cx, cy, |p| verbs(p, cx, cy));
        }
        drawer(p, d);
        volume(p);
    });
    if p.home(Side::Bottom) {
        foot(p);
    }
}

/// The empty desk: the time as large as it is, and a few facts, straight on the wallpaper.
fn home(p: &mut P, on: bool) {
    let a = p.yes("home", 0, on, if on { (130.0, 0.86) } else { (320.0, 1.0) }).clamp(0.0, 1.0);
    if a < 0.01 {
        return;
    }
    let c = p.c;
    let x = 64.0 - 70.0 * (1.0 - a);
    let t = p.time();
    p.scene(a, 1.0, 0.0, 0.0, |p| {
        let big = (p.h * 0.205).min(196.0);
        say(p, &format!("{:02}", t.hour), b(x, 84.0, big * 2.0, big), (N, big, 200), Align::Start, c.ink, 1.0);
        say(p, &format!("{:02}", t.minute), b(x, 84.0 + big * 0.86, big * 2.0, big), (N, big, 750), Align::Start, c.second, 1.0);
        let day = DAYS[t.weekday as usize % 7];
        let y = 84.0 + big * 1.86 + 18.0;
        let w = p.wide(day, (F, 24.0, 650));
        say(p, day, b(x + 8.0, y, w + 10.0, 34.0), (F, 24.0, 650), Align::Start, c.ink, 1.0);
        say(p, &format!("{} {}", t.day, MONTHS[(t.month as usize + 11) % 12]), b(x + 18.0 + w, y, 260.0, 34.0), (F, 24.0, 350), Align::Start, c.ink, 1.0);
        p.mark(b(x - 10.0, 70.0, big * 2.4 + 80.0, big * 2.0 + 90.0));
    });
    let (w, l) = (372.0, p.w - 372.0 - 56.0 + 70.0 * (1.0 - a));
    p.mark(b(l - 6.0, 84.0, w + 12.0, 470.0));
    p.scene(a, 1.0, 0.0, 0.0, |p| {
        let r = b(l, 92.0, w, 146.0);
        p.rr(r, 34.0, c.second, 1.0);
        p.within(r, 34.0, || {
            p.rr(b(r.r - 140.0, r.t + 20.0, 180.0, 58.0), 29.0, 0xFF_FF_FF, 0.5);
            p.rr(b(r.r - 196.0, r.t + 54.0, 116.0, 42.0), 21.0, 0xFF_FF_FF, 0.5);
        });
        let dark = 0x4A_2C_08;
        match p.weather() {
            Some(s) => {
                p.text(&format!("{:.0}°", s.temp), b(r.l + 22.0, r.t + 12.0, 160.0, 78.0), (N, 68.0, 300), Align::Start, dark, 1.0);
                p.text(&s.description, b(r.l + 24.0, r.b - 48.0, w - 48.0, 28.0), (F, 16.5, 550), Align::Start, dark, 1.0);
            }
            None => p.text("No weather yet", b(r.l + 24.0, r.t, w - 48.0, r.h()), (F, 18.0, 550), Align::Start, dark, 1.0),
        }
        let load = [("Processor", p.d.cpu, c.accent), ("Memory", p.d.ram, c.second)];
        for (i, (name, v, rgb)) in load.into_iter().enumerate() {
            let g = (w - 14.0) / 2.0;
            let r = b(l + i as f32 * (g + 14.0), 252.0, g, 172.0);
            p.rr(r, 34.0, c.ground, 0.72);
            let (cx, cy) = (r.l + g / 2.0, r.t + 72.0);
            // Simply there, as on Glass's desk.
            let k = v.unwrap_or(0.0) / 100.0;
            p.ring(cx, cy, 46.0, 1.0, 11.0, c.ink, 0.14);
            p.ring(cx, cy, 46.0, k.max(0.01), 11.0, rgb, 1.0);
            p.text(&v.map_or("--".into(), |v| format!("{v:.0}")), b(cx - 40.0, cy - 22.0, 80.0, 44.0), (N, 27.0, 650), Align::Center, c.ink, 1.0);
            p.text(name, b(r.l, r.b - 42.0, g, 26.0), (F, 14.5, 550), Align::Center, c.ink, 1.0);
        }
        if let Some(m) = p.media() {
            let r = b(l, 438.0, w, 96.0);
            p.rr(r, 48.0, c.ground, 0.72);
            p.cover(b(r.l + 15.0, r.t + 15.0, 66.0, 66.0), 33.0);
            p.text(&m.title, b(r.l + 97.0, r.t + 23.0, w - 180.0, 26.0), (F, 16.5, 650), Align::Start, c.ink, 1.0);
            p.text(&m.artist, b(r.l + 97.0, r.t + 48.0, w - 180.0, 24.0), (F, 14.0, 400), Align::Start, c.dim, 1.0);
            let q = b(r.r - 70.0, r.t + 23.0, 50.0, 50.0);
            p.solid(q);
            p.hit(q, Hit::Panel(Ctl::PlayPause));
            let k = p.yes("hp", 0, m.playing, BOUNCE);
            p.rr(q, lerp(25.0, 17.0, k), c.accent, 1.0);
            p.ico(if m.playing { "pause" } else { "play_arrow" }, q.l + 25.0, q.t + 25.0, 25.0, c.on, true);
        }
    });
}

/// The top: the time, the island, the state of things.
fn top(p: &mut P) {
    let cy = 23.0;
    let home = p.home(Side::Top);
    let guests = [Zone::Left, Zone::Center, Zone::Right].map(|z| p.guest(Side::Top, z));
    let desks = p.desks();
    let island = desks.len() as f32 * 13.0 + 24.0 + 28.0;
    if home {
        words(p, cy, guests, island);
    }
    message(p, cy, home, &desks, island);
}

/// What is said at the two ends of the top.
fn words(p: &mut P, cy: f32, guests: [bool; 3], island: f32) {
    let c = p.c;
    let clock = p.clock();
    let f = (F, 15.5, 650);
    let w = p.wide(&clock, f);
    say(p, &clock, b(24.0, 0.0, w + 8.0, 46.0), f, Align::Start, c.ink, 1.0);
    let title = if guests[0] { String::new() } else { p.title().to_string() };
    let left = 24.0 + w + if title.is_empty() { 0.0 } else { 18.0 + p.wide(&title, (F, 14.0, 400)) };
    say(p, &title, b(24.0 + w + 18.0, 0.0, (p.w / 2.0 - 160.0 - w - 42.0).max(0.0), 46.0), (F, 14.0, 400), Align::Start, c.ink, 0.92);
    let mut x = p.w - 22.0;
    for (g, t) in p.status().iter().rev() {
        if let Some(t) = t {
            let w = p.wide(t, (F, 14.0, 600));
            say(p, t, b(x - w - 2.0, 0.0, w + 4.0, 46.0), (F, 14.0, 600), Align::Start, c.ink, 1.0);
            x -= w + 6.0;
        }
        p.ico(g, x - 10.0, cy + 1.2, 20.0, 0x05_1A_2A, true);
        p.ico(g, x - 10.0, cy, 20.0, c.ink, true);
        x -= 28.0;
    }
    let right = p.tray(x - 6.0, cy, 17.0, 28.0);
    let left = left.min(p.w / 2.0 - island / 2.0 - 8.0);
    p.take(Side::Top, 0.0, left);
    p.take(Side::Top, p.w / 2.0 - island / 2.0, p.w / 2.0 + island / 2.0);
    p.take(Side::Top, right, p.w);
    // The whole band asks for the shade; with the user's own things on it, its two ends do.
    let ends = if guests.contains(&true) { vec![b(0.0, 0.0, left, 44.0), b(right, 0.0, p.w - right, 44.0)] } else { vec![b(0.0, 0.0, p.w, 44.0)] };
    let from = p.hits.len() - p.tray_count();
    let icons = p.hits.split_off(from);
    for x in ends {
        p.solid(x);
        p.hit(x, Hit::Clock);
    }
    p.hits.extend(icons);
}


/// The island: the desks, or the message that came.
fn message(p: &mut P, cy: f32, home: bool, desks: &[Desk], island: f32) {
    let c = p.c;
    let note = if p.open(Kind::Dashboard) { None } else { p.note() };
    let n = desks.len() as f32;
    let (tw, th) = if note.is_some() { (444.0, 88.0) } else { (island, 30.0) };
    let feel = if note.is_some() { BOUNCE } else { SOFT };
    let (w, h) = (p.to("is.w", 0, tw, feel), p.to("is.h", 0, th, feel));
    if !home && note.is_none() && h < 31.0 {
        return;
    }
    let x = b(p.w / 2.0 - w / 2.0, 8.0, w, h);
    p.solid(x);
    p.rr(x, (h / 2.0).min(42.0), 0, 1.0);
    let a = p.yes("is.n", 0, note.is_some(), if note.is_some() { (160.0, 1.0) } else { (800.0, 1.0) });
    let (kit, clip, cx) = (p.kit, p.px(&x), p.w / 2.0);
    gfx::clip(kit, clip, || {
        p.scene((1.0 - a).powi(3), 1.0, 0.0, 0.0, |p| {
            p.hit(x, Hit::Pill);
            let mut l = cx - (n * 13.0 + 24.0) / 2.0;
            for (i, d) in desks.iter().enumerate() {
                let w = p.to("ws", i, if d.active { 37.0 } else { 13.0 }, BOUNCE);
                let t = p.yes("ws.on", i, d.active, SOFT).clamp(0.0, 1.0);
                let over = p.hit(b(l, 8.0, w, 30.0), Hit::Workspace(i));
                let s = if d.apps.is_empty() { 4.0 } else { 5.5 } + if over { 2.0 } else { 0.0 };
                let (bw, bh) = (lerp(s, w - 8.0, t), lerp(s, 15.0, t));
                p.rr(b(l + (w - bw) / 2.0, cy - bh / 2.0, bw, bh), 8.0, gfx::mix(if d.apps.is_empty() { 0x6A_70_76 } else { 0xFF_FF_FF }, c.accent, t), 1.0);
                if d.active {
                    p.text(d.number(), b(l, 8.0, w, 29.0), (F, 11.5, 750), Align::Center, c.on, t);
                }
                l += w;
            }
        });
        if let Some(n) = &note {
            p.scene(a * a, 0.94 + 0.06 * a, cx, 52.0, |p| {
                let x = b(cx - 222.0, 8.0, 444.0, 88.0);
                p.hit(x, Hit::Notif(n.id));
                let q = b(x.l + 18.0, x.t + 18.0, 52.0, 52.0);
                p.rr(q, 26.0, c.second, 1.0);
                p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), q, (F, 23.0, 650), Align::Center, 0x4A_2C_08, 1.0);
                p.text(&n.summary, b(q.r + 15.0, x.t + 19.0, 280.0, 26.0), (F, 16.5, 650), Align::Start, 0xFF_FF_FF, 1.0);
                p.text(&n.body, b(q.r + 15.0, x.t + 44.0, 280.0, 24.0), (F, 14.0, 400), Align::Start, 0xB9_C6_D0, 1.0);
                let k = b(x.r - 58.0, x.t + 27.0, 34.0, 34.0);
                p.hit(k, Hit::NotifClose(n.id));
                p.ico("close", k.l + 17.0, k.t + 17.0, 18.0, 0xB9_C6_D0, false);
            });
        }
    });
}

fn shade(p: &mut P, q: f32) {
    let c = p.c;
    let w = ((p.w - 120.0) / 2.0).min(530.0);
    let gap = 34.0;
    let l = p.w / 2.0 - w - gap / 2.0;
    let t = 76.0;
    let a = (q * 1.6 - 0.45).clamp(0.0, 1.0);
    // Each column hangs on its own thread: the right one falls further.
    let (y0, y1) = (t - 150.0 * (1.0 - q), t - 260.0 * (1.0 - q));
    p.scene(a, 1.0, 0.0, 0.0, |p| {
        // Music.
        let m = b(l, y0, w, 156.0);
        p.hits.push((p.px(&m), Hit::Inert));
        match p.media() {
            Some(s) => {
                p.cover(m, 34.0);
                p.rr(m, 34.0, 0x05_14_20, 0.56);
                p.text(&s.title, b(m.l + 24.0, m.t + 18.0, w - 130.0, 32.0), (F, 22.0, 650), Align::Start, c.ink, 1.0);
                p.text(&s.artist, b(m.l + 24.0, m.t + 50.0, w - 130.0, 26.0), (F, 16.0, 400), Align::Start, c.ink, 0.85);
                let k = b(m.r - 88.0, m.t + 20.0, 66.0, 66.0);
                let on = p.yes("pp", 0, s.playing, BOUNCE);
                p.rr(k, lerp(33.0, 22.0, on), c.second, 1.0);
                p.ico(if s.playing { "pause" } else { "play_arrow" }, k.l + 33.0, k.t + 33.0, 33.0, 0x4A_2C_08, true);
                p.hit(k, Hit::Panel(Ctl::PlayPause));
                let y = m.b - 32.0;
                for (dx, g, h) in [(36.0, "skip_previous", Ctl::Previous), (w - 36.0, "skip_next", Ctl::Next)] {
                    p.hit(b(m.l + dx - 20.0, y - 20.0, 40.0, 40.0), Hit::Panel(h));
                    p.ico(g, m.l + dx, y, 24.0, c.ink, true);
                }
                p.wave(m.l + 68.0, m.r - 68.0, y, 5.0, c.second, gfx::mix(0x20_30_3C, c.ink, 0.45), true);
            }
            None => {
                p.rr(m, 34.0, GLASS, 0.15);
                p.ico("music_note", m.l + w / 2.0, m.t + 62.0, 34.0, c.dim, false);
                p.text("Nothing is playing", b(m.l, m.t + 86.0, w, 28.0), (F, 16.0, 450), Align::Center, c.dim, 1.0);
            }
        }
        // What came in.
        let notes = p.notes();
        let top = m.b + 16.0;
        if notes.is_empty() {
            let r = b(l, top, w, 84.0);
            p.rr(r, 32.0, GLASS, 0.15);
            p.text("No notifications", r, (F, 16.0, 450), Align::Center, c.dim, 1.0);
        }
        let n = notes.len().min(5);
        for (i, v) in notes.iter().take(5).enumerate() {
            let r = b(l, top + i as f32 * 88.0, w, 84.0);
            p.rr(r, if n == 1 { 32.0 } else { 22.0 }, GLASS, 0.17);
            p.hit(r, Hit::Notif(v.id));
            let k = b(r.l + 18.0, r.t + 17.0, 50.0, 50.0);
            p.rr(k, 25.0, [c.second, c.accent, 0xBF_E3_C8][i % 3], 1.0);
            p.text(&v.app.chars().next().unwrap_or('•').to_uppercase().to_string(), k, (F, 22.0, 650), Align::Center, c.on, 1.0);
            p.text(&v.summary, b(k.r + 16.0, r.t + 17.0, w - 160.0, 26.0), (F, 16.5, 650), Align::Start, c.ink, 1.0);
            p.text(&v.body, b(k.r + 16.0, r.t + 42.0, w - 160.0, 24.0), (F, 14.5, 400), Align::Start, c.dim, 1.0);
            let z = b(r.r - 54.0, r.t + 24.0, 36.0, 36.0);
            p.hit(z, Hit::NotifClose(v.id));
            p.ico("close", z.l + 18.0, z.t + 18.0, 18.0, c.dim, false);
        }
        // The switches.
        let x = l + w + gap;
        let mut y = y1;
        if p.has_brightness() {
            fat(p, 0, b(x, y, w, 66.0), Level::Brightness, "light_mode");
            y += 84.0;
        }
        let sw = p.switches();
        let (wide, small) = sw.split_at(sw.len().min(2));
        y = row(p, 0, wide, b(x, y, w, 86.0), true);
        y = row(p, 2, small, b(x, y, w, 86.0), false);
        fat(p, 1, b(x, y + 8.0, w, 66.0), Level::Volume, "volume_up");
        y += 92.0;
        for (i, (g, s, h)) in [("power_settings_new", "Power", Hit::Power), ("settings", "Settings", Hit::Panel(Ctl::Configurator)), ("grid_view", "Overview", Hit::Panel(Ctl::Overview))].into_iter().enumerate() {
            let g3 = (w - 24.0) / 3.0;
            let r = b(x + i as f32 * (g3 + 12.0), y, g3, 50.0);
            let over = p.hit(r, h);
            p.rr(r, 25.0, GLASS, if over { 0.30 } else { 0.17 });
            p.ico(g, r.l + g3 / 2.0 - 40.0, y + 25.0, 20.0, c.ink, false);
            p.text(s, b(r.l + g3 / 2.0 - 24.0, y, g3 / 2.0 + 20.0, 50.0), (F, 14.5, 550), Align::Start, c.ink, 1.0);
        }
    });
}

/// A row of tiles: the one under the pointer takes room from its neighbours; what is on is squarer.
fn row(p: &mut P, from: usize, list: &[Switch], x: Box2, names: bool) -> f32 {
    let c = p.c;
    if list.is_empty() {
        return x.t;
    }
    let share: Vec<f32> = list
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let over = p.m.hover.as_ref() == Some(&Hit::Panel(s.act));
            1.0 + 0.26 * p.yes("tile.w", from + i, over, BOUNCE)
        })
        .collect();
    let all: f32 = share.iter().sum();
    let room = x.w() - 12.0 * (list.len() - 1) as f32;
    let mut l = x.l;
    for (i, s) in list.iter().enumerate() {
        let w = room * share[i] / all;
        let q = b(l, x.t, w, x.h());
        p.hit(q, Hit::Panel(s.act));
        let on = p.yes("tile", from + i, s.on, BOUNCE).clamp(0.0, 1.15);
        p.rr(q, lerp(43.0, 26.0, on), GLASS, 0.17 * (1.0 - on.min(1.0)));
        p.rr(q, lerp(43.0, 26.0, on), c.accent, on.min(1.0));
        let ink = if s.on { c.on } else { c.ink };
        if names {
            p.ico(s.icon, q.l + 38.0, q.t + 43.0, 27.0, ink, s.on);
            let two = !s.note.is_empty();
            p.text(s.name, b(q.l + 70.0, q.t + if two { 20.0 } else { 30.0 }, w - 80.0, 26.0), (F, 16.5, 650), Align::Start, ink, 1.0);
            if two {
                p.text(&s.note, b(q.l + 70.0, q.t + 44.0, w - 80.0, 23.0), (F, 14.0, 400), Align::Start, ink, 0.78);
            }
        } else {
            p.ico(s.icon, q.l + w / 2.0, q.t + 43.0, 28.0, ink, s.on);
        }
        l += w + 12.0;
    }
    x.b + 12.0
}

fn fat(p: &mut P, id: usize, x: Box2, l: Level, icon: &str) {
    let c = p.c;
    let v = p.level(l);
    let k = p.frac("lev", id, v, BOUNCE).clamp(0.0, 1.0);
    let at = x.l + 62.0 + (x.w() - 78.0) * k;
    p.rr(Box2::new(x.l, x.t, at, x.b), 25.0, c.accent, 1.0);
    p.rr(Box2::new((at - 28.0).max(x.l + 28.0), x.t, at, x.b), 8.0, c.accent, 1.0);
    p.rr(b(at + 6.0, x.t - 8.0, 5.0, x.h() + 16.0), 2.5, c.ink, 1.0);
    if at + 17.0 < x.r {
        p.rr(Box2::new(at + 17.0, x.t, x.r, x.b), 18.0, GLASS, 0.17);
    }
    p.ico(icon, x.l + 32.0, x.t + x.h() / 2.0, 27.0, c.on, true);
    p.hit(x, Hit::Level(l, p.px(&x)));
}

/// The programs, up from the foot.
fn drawer(p: &mut P, d: f32) {
    if d < 0.004 {
        return;
    }
    let c = p.c;
    let (w, h) = ((p.w - 160.0).min(960.0), 430.0);
    let x = b(p.w / 2.0 - w / 2.0, p.h - (h + 34.0) * d, w, h + 90.0);
    p.shade(x, 46.0, 18.0, 0.0, 0.35 * d.min(1.0));
    p.solid(x);
    p.rr(x, 46.0, c.ground, 0.93);
    let f = b(x.l + 42.0, x.t + 30.0, w - 84.0, 64.0);
    p.rr(f, 32.0, GLASS, 0.17);
    p.ico("search", f.l + 34.0, f.t + 32.0, 25.0, c.ink, false);
    p.field(b(f.l + 64.0, f.t, f.w() - 90.0, 64.0), (F, 18.5, 450), c.ink, c.dim);
    let rows = p.rows();
    let sel = p.st.launcher.selected.min(rows.len().saturating_sub(1));
    let g = (w - 84.0) / 6.0;
    for (i, r) in rows.iter().take(12).enumerate() {
        let q = b(x.l + 42.0 + (i % 6) as f32 * g, x.t + 120.0 + (i / 6) as f32 * 142.0, g, 134.0);
        let over = p.hit(q, Hit::LauncherItem(i));
        let k = p.yes("app", i, i == sel || over, BOUNCE);
        let s = 82.0 + 8.0 * k;
        let (cx, cy) = (q.l + g / 2.0, q.t + 48.0);
        p.rr(b(cx - s / 2.0, cy - s / 2.0, s, s), lerp(29.0, s / 2.0, k.clamp(0.0, 1.0)), gfx::mix(gfx::mix(c.ground, GLASS, 0.24), c.accent, if i == sel { k.clamp(0.0, 1.0) } else { 0.25 * k.clamp(0.0, 1.0) }), 1.0);
        p.row_icon(r, b(cx - 22.0, cy - 22.0, 44.0, 44.0), if i == sel { c.on } else { c.ink });
        p.text(&r.name, b(q.l + 6.0, q.t + 98.0, g - 12.0, 26.0), (F, 14.5, if i == sel { 650 } else { 450 }), Align::Center, c.ink, 1.0);
    }
    if rows.is_empty() {
        p.text("Nothing found", b(x.l, x.t + 180.0, w, 40.0), (F, 18.0, 450), Align::Center, c.dim, 1.0);
    }
}

/// The line at the foot: a click brings the drawer up.
fn foot(p: &mut P) {
    let c = p.c;
    let x = b(p.w / 2.0 - 160.0, p.h - 24.0, 320.0, 24.0);
    p.solid(x);
    p.take(Side::Bottom, x.l, x.r);
    let over = p.hit(x, Hit::Logo);
    let w = p.to("foot", 0, if over { 236.0 } else { 190.0 }, BOUNCE);
    p.rr(b(p.w / 2.0 - w / 2.0, p.h - 12.5, w, 5.0), 2.5, 0x05_1A_2A, 0.35);
    p.rr(b(p.w / 2.0 - w / 2.0, p.h - 14.0, w, 5.0), 2.5, c.ink, 0.95);
}

/// The volume at the right edge, as on a phone.
fn volume(p: &mut P) {
    let c = p.c;
    let on = p.open(Kind::Osd) && !p.open(Kind::Dashboard);
    let t = p.yes("osd", 0, on, if on { BOUNCE } else { SOFT });
    if t < 0.01 {
        return;
    }
    let (g, v, line, _) = p.osd();
    if let Some(s) = line {
        let w = p.wide(&s, (F, 15.5, 600)) + 84.0;
        let x = b(p.w - 24.0 - w + (w + 40.0) * (1.0 - t), p.h / 2.0 - 32.0, w, 64.0);
        p.solid(x);
        p.rr(x, 32.0, c.ground, 0.94);
        p.ico(g, x.l + 34.0, x.t + 32.0, 25.0, c.accent, true);
        p.text(&s, b(x.l + 60.0, x.t, w - 70.0, 64.0), (F, 15.5, 600), Align::Start, c.ink, 1.0);
        return;
    }
    let x = b(p.w - 90.0 + 130.0 * (1.0 - t), p.h / 2.0 - 155.0, 66.0, 310.0);
    p.shade(x, 33.0, 12.0, 5.0, 0.35);
    p.solid(x);
    p.rr(x, 33.0, c.ground, 0.94);
    let k = p.frac("vol", 0, v, BOUNCE).clamp(0.0, 1.0);
    let h = (310.0 * k).max(66.0);
    p.within(x, 33.0, || p.rr(Box2::new(x.l, x.b - h, x.r, x.b), 24.0, c.accent, 1.0));
    p.ico(g, x.l + 33.0, x.b - 33.0, 27.0, c.on, true);
    p.text(&format!("{:.0}", v * 100.0), b(x.l, x.t + 14.0, 66.0, 30.0), (F, 17.0, 650), Align::Center, if k > 0.92 { c.on } else { c.ink }, 1.0);
    p.hit(x, Hit::Slider(super::super::Slider::Volume, p.px(&x)));
}

fn verbs(p: &mut P, cx: f32, cy: f32) {
    let c = p.c;
    let sel = p.st.session_selected;
    for (i, (g, name)) in p.verbs().into_iter().enumerate() {
        let x = cx + (i as f32 - 1.5) * 152.0;
        let q = b(x - 60.0, cy - 80.0, 120.0, 150.0);
        let over = p.hit(q, Hit::SessionButton(i));
        let k = p.yes("verb", i, i == sel || over, BOUNCE);
        let s = 98.0 + 8.0 * k;
        let r = b(x - s / 2.0, cy - 22.0 - s / 2.0, s, s);
        let on = if i == sel { k.clamp(0.0, 1.0) } else { 0.0 };
        p.rr(r, lerp(s / 2.0, 32.0, on), GLASS, 0.24 * (1.0 - on));
        p.rr(r, lerp(s / 2.0, 32.0, on), c.accent, on);
        p.ico(g, x, cy - 22.0, 38.0, if i == sel { c.on } else { c.ink }, false);
        p.text(name, b(q.l, cy + 44.0, 120.0, 28.0), (F, 16.0, 550), Align::Center, c.ink, 1.0);
    }
}
