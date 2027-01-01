//! **Drops**: tabs hang from the edges, and what is asked for comes away from the tab it stands under as a drop
//! (ADR 0020). The bodies are one liquid ([`gfx::drops`]); what is written lies over it.

use super::*;

const F: Face = Face::Segoe;

pub fn paint(p: &mut P) {
    // The panel's 952 by 470, with the air a form stands in.
    p.zoom(p.fit(980.0, 498.0).min(1.0), forms);
}

fn forms(p: &mut P) {
    let main = p.open(Kind::Dashboard);
    let find = p.open(Kind::Launcher);
    let rows = if find { p.rows() } else { Vec::new() };
    let (notes, levels) = (p.letters(78.0, 0.0, SOFT), p.osd());
    drop(p, Kind::Dashboard, 0, (952.0, 470.0), main, |p, x| {
        month(p, b(x.l, x.t, 620.0, 318.0));
        track(p, b(x.l + 16.0, x.t + 334.0, 604.0, 120.0));
        control(p, b(x.r - 326.0, x.t, 316.0, 470.0));
    });
    drop(p, Kind::Launcher, 1, (500.0, 78.0 + rows.len().max(1) as f32 * 48.0), find, |p, x| search(p, x, &rows));
    let power = p.open(Kind::Session);
    drop(p, Kind::Session, 2, (392.0, 100.0), power, |p, x| verbs(p, b(x.l + 12.0, x.t + 10.0, 368.0, 80.0)));
    let osd = p.open(Kind::Osd);
    drop(p, Kind::Osd, 3, (316.0, levels.deep(40.0) + 6.0), osd, |p, x| volume(p, b(x.l, x.t + 3.0, x.w(), x.h() - 6.0), &levels));
    drop(p, Kind::Notifications, 4, (404.0, column(&notes, 0.0).max(78.0)), !notes.is_empty(), |p, x| notes.iter().for_each(|n| letter(p, n, n.at(x))));
}

/// **What is asked for, as a drop**: out of the tab it stands under, or of the edge itself where there is none,
/// drawn together with it while it is near, and back into it.
fn drop(p: &mut P, k: Kind, n: usize, (w, h): (f32, f32), on: bool, draw: impl FnOnce(&mut P, Box2)) {
    let c = p.c;
    let rest = p.place(k, w, h, 14.0);
    let (seat, free) = (p.seat(k), p.free());
    let (cx, cy) = ((rest.l + rest.r) / 2.0, (rest.t + rest.b) / 2.0);
    let from = match seat {
        Some(s) => {
            let (mx, my) = (cx.clamp(s.l, s.r), cy.clamp(s.t, s.b));
            b(mx - 14.0, my - 8.0, 28.0, 16.0)
        }
        // Behind the edge.
        None => match p.side(k) {
            Side::Top => b(cx - 45.0, free.t - 44.0, 90.0, 30.0),
            Side::Bottom => b(cx - 45.0, free.b + 14.0, 90.0, 30.0),
            Side::Left => b(free.l - 44.0, cy - 45.0, 30.0, 90.0),
            Side::Right => b(free.r + 14.0, cy - 45.0, 30.0, 90.0),
        },
    };
    let x = p.body(["drop0", "drop1", "drop2", "drop3", "drop4"][n], if on { rest } else { from }, if on { BOUNCE } else { SOFT });
    let a = p.yes("say", n, on, if on { (170.0, 1.0) } else { (1100.0, 1.0) });
    if !on && a < 0.01 && (x.l - from.l).abs() + (x.t - from.t).abs() + (x.w() - from.w()).abs() < 1.0 {
        return;
    }
    let round = |x: Box2, r: f32| {
        let mut o = Outline::new();
        crate::model::frame::rounded(&mut o, &x, r.min(x.h() / 2.0).min(x.w() / 2.0));
        o
    };
    // The tab it comes away from is drawn over it again with what is written there.
    let mut bodies = vec![round(x, 26.0)];
    let mut area = x;
    if let Some(s) = seat {
        let tab = s.grow(2.0);
        bodies.push(round(tab, 15.0));
        area = Box2::new(area.l.min(tab.l), area.t.min(tab.t), area.r.max(tab.r), area.b.max(tab.b));
    }
    let area = Box2::new(area.l - 26.0, area.t - 26.0, area.r + 26.0, area.b + 34.0).intersect(&b(0.0, 0.0, p.w, p.h));
    let rim = gfx::mix(c.ground, c.ink, 0.26);
    let with: Vec<&Outline> = bodies.iter().collect();
    let key = gfx::key_of(&with, &[p.s, area.l, area.t, area.r, area.b, f32::from_bits(c.ground), f32::from_bits(rim)]);
    gfx::drops(p.kit, key, || with.iter().filter_map(|o| p.shape(o)).collect(), p.px(&area), 7.0 * p.s, c.ground, rim, 0.42);
    p.mark(area);
    if on {
        p.solid(x);
    }
    let (kit, clip) = (p.kit, p.px(&x));
    gfx::clip(kit, clip, || p.scene(a * a, 0.95 + 0.05 * a, cx, cy, |p| draw(p, rest)));
}

fn track(p: &mut P, x: Box2) {
    let c = p.c;
    p.rr(x, 24.0, c.ink, 0.07);
    let Some(m) = p.media() else {
        p.text("Nothing is playing", x, (F, 14.5, 550), Align::Center, c.dim, 1.0);
        return;
    };
    p.cover(b(x.l + 18.0, x.t + 22.0, 76.0, 76.0), 18.0);
    p.text(&m.title, b(x.l + 110.0, x.t + 20.0, 340.0, 25.0), (F, 16.5, 700), Align::Start, c.ink, 1.0);
    p.text(&m.artist, b(x.l + 110.0, x.t + 43.0, 340.0, 21.0), (F, 13.5, 450), Align::Start, c.dim, 1.0);
    p.wave(x.l + 112.0, x.r - 172.0, x.t + 83.0, 4.5, c.accent, gfx::mix(c.ground, c.ink, 0.26), true);
    for (dx, g, h) in [(146.0, "skip_previous", Ctl::Previous), (42.0, "skip_next", Ctl::Next)] {
        p.hit(b(x.r - dx - 18.0, x.t + 64.0, 36.0, 36.0), Hit::Panel(h));
        p.ico(g, x.r - dx, x.t + 82.0, 21.0, c.ink, true);
    }
    let k = b(x.r - 115.0, x.t + 61.0, 42.0, 42.0);
    p.rr(k, 21.0, c.accent, 1.0);
    p.ico(if m.playing { "pause" } else { "play_arrow" }, k.l + 21.0, k.t + 21.0, 22.0, c.on, true);
    p.hit(k, Hit::Panel(Ctl::PlayPause));
    for (i, v) in p.sound(9).into_iter().enumerate() {
        let h = 3.0 + 20.0 * v;
        p.rr(b(x.r - 78.0 + i as f32 * 6.4, x.t + 45.0 - h, 3.4, h), 2.0, c.second, 0.9);
    }
}

fn month(p: &mut P, x: Box2) {
    let c = p.c;
    let head = format!("{}  ·  {}", p.clock(), p.date());
    p.text(&head, b(x.l, x.t + 12.0, x.w(), 28.0), (F, 15.0, 650), Align::Center, c.ink, 1.0);
    let g = b(x.l + 18.0, x.t + 48.0, 338.0, 254.0);
    p.calendar(g, (F, 14.0), (c.ink, c.dim, c.on), |p, x, y| p.rr(b(x - 21.0, y - 15.0, 42.0, 30.0), 11.0, c.accent, 1.0));
    let w = Box2::new(g.r + 14.0, x.t + 48.0, x.r - 16.0, x.t + 302.0);
    p.rr(w, 22.0, c.ink, 0.07);
    match p.weather() {
        Some(s) => {
            p.text(&format!("{:.0}°", s.temp), b(w.l + 18.0, w.t + 12.0, 130.0, 56.0), (F, 44.0, 650), Align::Start, c.ink, 1.0);
            p.ico(&s.icon, w.r - 44.0, w.t + 42.0, 44.0, c.accent, true);
            p.text(&s.description, b(w.l + 18.0, w.t + 70.0, w.w() - 30.0, 24.0), (F, 14.5, 550), Align::Start, c.ink, 1.0);
        }
        None => p.text("No weather yet", b(w.l + 18.0, w.t + 12.0, w.w() - 30.0, 40.0), (F, 14.5, 550), Align::Start, c.dim, 1.0),
    }
    let d = p.d.clone();
    let lines = [
        ("memory", "Processor", d.cpu.map(|v| v / 100.0)),
        ("memory_alt", "Memory", d.ram.map(|v| v / 100.0)),
        ("developer_board", "Graphics", sys_link::gpu().0.map(|v| v / 100.0)),
    ];
    for (i, (g, name, v)) in lines.into_iter().enumerate() {
        let y = w.t + 116.0 + i as f32 * 45.0;
        p.ico(g, w.l + 27.0, y + 14.0, 18.0, c.dim, false);
        p.text(name, b(w.l + 46.0, y, 110.0, 22.0), (F, 13.0, 500), Align::Start, c.ink, 1.0);
        p.text(&v.map_or("--".into(), |v| format!("{:.0}%", v * 100.0)), b(w.r - 66.0, y, 50.0, 22.0), (F, 13.0, 650), Align::End, c.ink, 1.0);
        let rail = b(w.l + 46.0, y + 24.0, w.w() - 62.0, 6.0);
        p.rr(rail, 3.0, c.ink, 0.13);
        let k = p.gauge("load", i, v.unwrap_or(0.0).clamp(0.0, 1.0), SOFT);
        p.rr(b(rail.l, rail.t, (rail.w() * k).max(6.0), 6.0), 3.0, if i == 2 { c.second } else { c.accent }, 1.0);
    }
}

fn control(p: &mut P, x: Box2) {
    let c = p.c;
    p.avatar(b(x.l + 16.0, x.t + 18.0, 42.0, 42.0), 21.0);
    p.text(&sys_link::user_name(), b(x.l + 70.0, x.t + 17.0, 150.0, 24.0), (F, 15.5, 700), Align::Start, c.ink, 1.0);
    p.text(&sys_link::uptime(), b(x.l + 70.0, x.t + 38.0, 170.0, 20.0), (F, 12.5, 450), Align::Start, c.dim, 1.0);
    let off = b(x.r - 58.0, x.t + 18.0, 42.0, 42.0);
    let over = p.hit(off, Hit::Power);
    p.rr(off, 21.0, c.second, if over { 0.34 } else { 0.20 });
    p.ico("power_settings_new", off.l + 21.0, off.t + 21.0, 20.0, c.second, false);
    let w = (x.w() - 42.0) / 2.0;
    for (i, s) in p.switches().iter().take(6).enumerate() {
        let q = b(x.l + 16.0 + (i % 2) as f32 * (w + 10.0), x.t + 74.0 + (i / 2) as f32 * 74.0, w, 64.0);
        let over = p.hit(q, Hit::Panel(s.act));
        let on = p.yes("sw", i, s.on, BOUNCE).clamp(0.0, 1.1);
        let rgb = gfx::mix(gfx::mix(c.ground, c.ink, if over { 0.15 } else { 0.09 }), c.accent, on.min(1.0));
        p.rr(q, lerp(20.0, 32.0, on), rgb, 1.0);
        let ink = if s.on { c.on } else { c.ink };
        p.ico(s.icon, q.l + 25.0, q.t + 32.0, 21.0, ink, s.on);
        let two = !s.note.is_empty();
        p.text(s.name, b(q.l + 46.0, q.t + if two { 12.0 } else { 20.0 }, w - 54.0, 22.0), (F, 13.5, 650), Align::Start, ink, 1.0);
        if two {
            p.text(&s.note, b(q.l + 46.0, q.t + 32.0, w - 54.0, 20.0), (F, 12.0, 450), Align::Start, ink, 0.75);
        }
    }
    let mut y = x.t + 304.0;
    for (i, (l, g)) in [(Level::Volume, "volume_up"), (Level::Brightness, "light_mode")].into_iter().enumerate() {
        if l == Level::Brightness && !p.has_brightness() {
            continue;
        }
        let r = b(x.l + 16.0, y, x.w() - 32.0, 44.0);
        p.rr(r, 22.0, c.ink, 0.09);
        let v = p.level(l);
        let k = p.frac("lev", i, v, BOUNCE).clamp(0.0, 1.0);
        let e = (r.w() * k).max(44.0);
        p.rr(b(r.l, r.t, e, 44.0), 22.0, c.accent, 1.0);
        p.ico(g, r.l + e - 22.0, r.t + 22.0, 20.0, c.on, true);
        p.hit(r, Hit::Level(l, p.px(&r)));
        y += 54.0;
    }
    let s = b(x.l + 16.0, y + 2.0, x.w() - 32.0, 40.0);
    if p.hit(s, Hit::Panel(Ctl::Configurator)) {
        p.rr(s, 20.0, c.ink, 0.09);
    }
    p.ico("settings", s.l + 26.0, s.t + 20.0, 18.0, c.dim, false);
    p.text("All settings", b(s.l + 46.0, s.t, 200.0, 40.0), (F, 13.5, 550), Align::Start, c.dim, 1.0);
}

fn search(p: &mut P, x: Box2, rows: &[Row]) {
    let c = p.c;
    p.ico("search", x.l + 34.0, x.t + 36.0, 22.0, c.accent, false);
    p.field(b(x.l + 60.0, x.t + 14.0, x.w() - 90.0, 44.0), (F, 18.0, 500), c.ink, c.dim);
    if rows.is_empty() {
        p.text("Nothing found", b(x.l, x.t + 64.0, x.w(), 48.0), (F, 14.5, 500), Align::Center, c.dim, 1.0);
        return;
    }
    let sel = p.st.launcher.selected.min(rows.len() - 1);
    let y = p.to("row", 0, sel as f32 * 48.0, BOUNCE);
    p.rr(b(x.l + 14.0, x.t + 66.0 + y, x.w() - 28.0, 48.0), 16.0, c.ink, 0.13);
    for (i, r) in rows.iter().enumerate() {
        let q = b(x.l + 14.0, x.t + 66.0 + i as f32 * 48.0, x.w() - 28.0, 48.0);
        if p.hit(q, Hit::LauncherItem(i)) && i != sel {
            p.rr(q, 16.0, c.ink, 0.06);
        }
        p.row_icon(r, b(q.l + 12.0, q.t + 8.0, 32.0, 32.0), c.ink);
        p.text(&r.name, b(q.l + 58.0, q.t, q.w() - 130.0, 48.0), (F, 15.0, 550), Align::Start, c.ink, 1.0);
        if i == sel {
            p.text("Enter", b(q.r - 70.0, q.t, 56.0, 48.0), (F, 12.5, 500), Align::End, c.dim, 1.0);
        }
    }
}

fn verbs(p: &mut P, x: Box2) {
    let c = p.c;
    let sel = p.st.session_selected;
    let w = x.w() / 4.0;
    let at = p.to("verb", 0, sel as f32 * w, BOUNCE);
    p.rr(b(x.l + at + 4.0, x.t, w - 8.0, x.h()), 24.0, c.accent, 1.0);
    for (i, (g, name)) in p.verbs().into_iter().enumerate() {
        let q = b(x.l + i as f32 * w + 4.0, x.t, w - 8.0, x.h());
        if p.hit(q, Hit::SessionButton(i)) && i != sel {
            p.rr(q, 24.0, c.ink, 0.10);
        }
        let ink = if i == sel { c.on } else { c.ink };
        p.ico(g, q.l + q.w() / 2.0, q.t + 29.0, 25.0, ink, false);
        p.text(name, b(q.l, q.t + 47.0, q.w(), 22.0), (F, 12.5, 600), Align::Center, ink, 1.0);
    }
}

fn volume(p: &mut P, x: Box2, o: &Osd) {
    let c = p.c;
    if let Some((g, line)) = &o.notice {
        p.ico(g, x.l + 26.0, x.t + 20.0, 20.0, c.accent, false);
        p.text(line, b(x.l + 46.0, x.t, x.w() - 60.0, 40.0), (F, 14.5, 600), Align::Start, c.ink, 1.0);
        return;
    }
    for (i, (s, l, g, v)) in o.levels.iter().enumerate() {
        let y = x.t + i as f32 * 40.0;
        p.ico(g, x.l + 26.0, y + 20.0, 20.0, c.accent, false);
        let r = b(x.l + 46.0, y + 16.0, x.w() - 142.0, 8.0);
        p.rr(r, 4.0, c.ink, 0.16);
        let k = p.frac("vol", *s as usize, *v, BOUNCE).clamp(0.0, 1.0);
        p.rr(b(r.l, r.t, (r.w() * k).max(8.0), 8.0), 4.0, c.accent, 1.0);
        p.hit(r.grow(10.0), Hit::Level(*l, p.px(&r)));
        p.text(&format!("{:.0}", v * 100.0), b(r.r + 4.0, y, 36.0, 40.0), (F, 16.0, 700), Align::End, c.ink, 1.0);
        if *s == Slider::Brightness {
            p.timer(x.r - 29.0, y + 20.0, if o.schedule { (c.accent, 1.0) } else { (c.ink, 0.12) }, if o.schedule { c.on } else { c.ink });
        }
    }
    if o.schedule {
        p.schedule(b(x.l + 10.0, x.t + o.levels.len() as f32 * 40.0, x.w() - 14.0, SCHEDULE.1));
    }
}

fn letter(p: &mut P, l: &Letter, x: Box2) {
    let (c, n) = (p.c, &l.n);
    p.hit(x, Hit::Notif(n.id));
    let a = b(x.l + 16.0, x.t + 16.0, 46.0, 46.0);
    p.rr(a, 15.0, c.second, 1.0);
    p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), a, (F, 21.0, 700), Align::Center, c.on, 1.0);
    p.text(&n.summary, b(a.r + 14.0, x.t + 15.0, x.w() - 130.0, 24.0), (F, 15.0, 700), Align::Start, c.ink, 1.0);
    p.says(l, b(a.r + 14.0, x.t + 38.0, x.w() - 130.0, 22.0), (F, 13.5, 450), c.dim, 1.0);
    let k = b(x.r - 46.0, x.t + 23.0, 32.0, 32.0);
    if p.hit(k, Hit::NotifClose(n.id)) {
        p.rr(k, 16.0, c.ink, 0.12);
    }
    p.ico("close", k.l + 16.0, k.t + 16.0, 16.0, c.dim, false);
}
