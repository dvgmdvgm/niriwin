//! **Drops**: tabs hang from the top edge, and what the island has to say comes away from it as a drop
//! (ADR 0020). The bodies are one liquid ([`gfx::drops`]); what is written lies over it.

use super::*;

const F: Face = Face::Segoe;

fn hang(l: f32, w: f32, h: f32) -> Box2 {
    Box2::new(l, -30.0, l + w, h)
}

pub fn paint(p: &mut P) {
    let c = p.c;
    let cx = p.w / 2.0;
    let desks = p.desks();
    let main = p.open(Kind::Dashboard);
    let find = p.open(Kind::Launcher);
    let power = p.open(Kind::Session);
    let osd = p.open(Kind::Osd);
    let note = p.note();
    // How far its tabs hang; put away, they are behind the edge until something is asked for.
    let home = p.home(Side::Top);
    let low = if home { 34.0 } else { -10.0 };

    // The left tab: the workspaces; the pointer resting on it lets it down into their list.
    let n = desks.len() as f32;
    let small = hang(8.0, n * 18.0 + 46.0, low);
    let long = hang(8.0, 296.0, 48.0 + n * 47.0);
    let was = p.look.tab == 1;
    let on = p.over(if was { long } else { small }) && !desks.is_empty() && home;
    let listed = p.held("list", on, if was { 0.0 } else { 220.0 });
    p.look.tab = listed as usize;
    let l = p.body("left", if listed { long } else { small }, if listed { BOUNCE } else { SOFT });
    // The window in front.
    let f = (F, 13.0, 500);
    let title = p.title().to_string();
    let tw = if title.is_empty() || !home || p.guest(Side::Top, Zone::Left) { 0.0 } else { p.wide(&title, f).min(300.0) + 32.0 };
    let t = p.body("title", if listed || tw == 0.0 { hang(60.0, 40.0, 10.0) } else { hang(small.r + 9.0, tw, low) }, SOFT);

    // The island.
    let song = p.media();
    let near = p.over(b(cx - 216.0, 0.0, 432.0, if p.look.moving { 108.0 } else { 34.0 })) || (p.over(b(cx - 216.0, 0.0, 432.0, 108.0)) && p.look.springs.get(&("in", 1)).is_some_and(|s| s.0.pos()[0] > 40.0));
    let player = p.held("player", near && song.is_some() && !main && home, 140.0);
    let which = if main { 2 } else if player { 1 } else { 0 };
    let (iw, ih) = [(212.0, low), (440.0, 110.0), (620.0, 318.0)][which];
    let i = p.body("island", hang(cx - iw / 2.0, iw, ih), if which == 0 { SOFT } else { BOUNCE });

    // The right tab: the tray and the state of things; asked for, it is the control panel.
    let st = p.status();
    let sw = st.iter().map(|s| 25.0 + s.1.as_ref().map_or(0.0, |t| p.wide(t, (F, 12.5, 650)) + 4.0)).sum::<f32>();
    let trays = p.tray_count() as f32 * 26.0;
    let rw = trays + sw + 26.0;
    let r = p.body("right", if main { hang(p.w - 8.0 - 316.0, 316.0, 470.0) } else { hang(p.w - 8.0 - rw, rw, low) }, if main { BOUNCE } else { SOFT });

    // The drop: inside the island until there is something to say.
    let rows = if find { p.rows() } else { Vec::new() };
    let say = if find { 1 } else if power { 2 } else if osd { 3 } else if note.is_some() && !main { 4 } else { 0 };
    let (dw, dh) = [(90.0, 30.0), (500.0, 78.0 + rows.len().max(1) as f32 * 48.0), (392.0, 100.0), (268.0, 46.0), (404.0, 78.0)][say];
    let dt = match say {
        0 => (ih - 46.0).max(-26.0),
        1 | 2 => (p.h * 0.21).max(ih + 40.0),
        _ => ih.max(0.0) + 14.0,
    };
    let d = p.body("drop", b(cx - dw / 2.0, dt, dw, dh), if say == 0 { SOFT } else { BOUNCE });

    if home {
        p.take(Side::Top, 0.0, if tw > 0.0 { small.r + 9.0 + tw } else { small.r });
        p.take(Side::Top, cx - 106.0, cx + 106.0);
        p.take(Side::Top, p.w - 8.0 - rw, p.w);
    }

    let round = |x: Box2, r: f32| {
        let mut o = Outline::new();
        crate::model::frame::rounded(&mut o, &x, r.min(x.h() / 2.0).min(x.w() / 2.0));
        o
    };
    let open = p.yes("open", 0, which > 0, SOFT);
    let bodies = [round(l, 15.0), round(t, 13.0), round(i, lerp(17.0, 32.0, open)), round(r, 24.0), round(d, 24.0)];
    // One picture for the three groups that can touch: the left tabs, the island with its drop, the right tab.
    let rim = gfx::mix(c.ground, c.ink, 0.26);
    let kit = p.kit;
    for (set, area) in [(0..2, Box2::new(0.0, 0.0, t.r.max(l.r), l.b.max(t.b))), (2..3, Box2::new(i.l.min(d.l), 0.0, i.r.max(d.r), i.b.max(d.b))), (3..4, Box2::new(r.l, 0.0, r.r, r.b))] {
        let area = Box2::new(area.l - 26.0, 0.0, area.r + 26.0, area.b + 34.0);
        let with: Vec<&Outline> = if set.start == 2 { vec![&bodies[2], &bodies[4]] } else { bodies[set].iter().collect() };
        let key = gfx::key_of(&with, &[p.s, area.l, area.r, area.b, f32::from_bits(c.ground), f32::from_bits(rim)]);
        gfx::drops(kit, key, || with.iter().filter_map(|o| p.shape(o)).collect(), p.px(&area), 7.0 * p.s, c.ground, rim, 0.42);
        p.mark(area);
    }
    for x in [l, t, i, r] {
        if x.b > 2.0 {
            p.solid(Box2::new(x.l, 0.0, x.r, x.b));
        }
    }
    if say > 0 {
        p.solid(d);
    }

    if home {
        left(p, l, &desks, listed, small);
    }
    if tw > 0.0 {
        let a = 1.0 - p.yes("title.in", 0, listed, QUICK);
        p.scene(a, 1.0, 0.0, 0.0, |p| p.text(&title, Box2::new(t.l + 15.0, 0.0, t.r - 12.0, 33.0), f, Align::Start, c.dim, 1.0));
    }
    let shown: [f32; 3] = std::array::from_fn(|k| p.yes("in", k, which == k, if which == k { (160.0, 1.0) } else { (900.0, 1.0) }));
    gfx::clip(kit, p.px(&Box2::new(i.l, 0.0, i.r, i.b)), || {
        if home {
            p.scene(shown[0].powi(2), 1.0, cx, 0.0, |p| island(p, cx));
        }
        p.scene(shown[1].powi(2), 0.94 + 0.06 * shown[1], cx, 0.0, |p| track(p, b(cx - 220.0, 0.0, 440.0, 110.0)));
        p.scene(shown[2].powi(2), 0.94 + 0.06 * shown[2], cx, 0.0, |p| month(p, b(cx - 310.0, 0.0, 620.0, 318.0)));
    });
    let k = p.yes("right.in", 0, main, if main { (160.0, 1.0) } else { (900.0, 1.0) });
    gfx::clip(kit, p.px(&Box2::new(r.l, 0.0, r.r, r.b)), || {
        p.scene(if home { (1.0 - k).powi(3) } else { 0.0 }, 1.0, 0.0, 0.0, |p| {
            p.hit(Box2::new(r.r - sw - 14.0, 0.0, r.r, 34.0), Hit::Clock);
            let mut x = r.r - 13.0 - sw;
            for (g, t) in &st {
                p.ico(g, x + 12.0, 16.5, 17.0, c.ink, false);
                x += 25.0;
                if let Some(t) = t {
                    let w = p.wide(t, (F, 12.5, 650));
                    p.text(t, b(x, 0.0, w + 3.0, 33.0), (F, 12.5, 650), Align::Start, c.ink, 1.0);
                    x += w + 4.0;
                }
            }
            p.tray(r.r - 13.0 - sw, 16.5, 16.0, 26.0);
        });
        p.scene(k * k, 0.95 + 0.05 * k, r.r, 0.0, |p| control(p, b(p.w - 324.0, 0.0, 316.0, 470.0)));
    });
    let told: [f32; 5] = std::array::from_fn(|k| p.yes("say", k, say == k, if say == k { (170.0, 1.0) } else { (1100.0, 1.0) }));
    gfx::clip(kit, p.px(&d), || {
        let mid = (d.t + d.b) / 2.0;
        p.scene(told[1].powi(2), 0.95 + 0.05 * told[1], cx, d.t, |p| search(p, Box2::new(cx - 250.0, d.t, cx + 250.0, d.b), &rows));
        p.scene(told[2].powi(2), 0.95 + 0.05 * told[2], cx, mid, |p| verbs(p, b(cx - 184.0, mid - 40.0, 368.0, 80.0)));
        p.scene(told[3].powi(2), 0.95 + 0.05 * told[3], cx, mid, |p| volume(p, b(cx - 134.0, mid - 23.0, 268.0, 46.0)));
        if let Some(n) = &note {
            p.scene(told[4].powi(2), 0.95 + 0.05 * told[4], cx, mid, |p| letter(p, n, b(cx - 202.0, mid - 39.0, 404.0, 78.0)));
        }
    });
}

fn left(p: &mut P, l: Box2, desks: &[Desk], listed: bool, small: Box2) {
    let c = p.c;
    let kit = p.kit;
    let k = p.yes("list.in", 0, listed, if listed { (170.0, 1.0) } else { (900.0, 1.0) });
    gfx::clip(kit, p.px(&Box2::new(l.l, 0.0, l.r, l.b)), || {
        p.scene(1.0 - k * k, 1.0, 0.0, 0.0, |p| {
            p.hit(Box2::new(small.l, 0.0, small.r, 34.0), Hit::Pill);
            let mut x = small.l + 14.0;
            for (i, d) in desks.iter().enumerate() {
                let w = p.to("ws", i, if d.active { 36.0 } else { 18.0 }, BOUNCE);
                let t = p.yes("ws.on", i, d.active, SOFT);
                p.hit(b(x, 0.0, w, 34.0), Hit::Workspace(i));
                if t < 0.99 {
                    p.stroke(b(x + w / 2.0 - 4.5, 12.0, 9.0, 9.0), 4.5, 1.5, c.dim, 1.0 - t);
                    if !d.apps.is_empty() {
                        p.dot(x + w / 2.0, 16.5, 2.3, c.ink, 1.0 - t);
                    }
                }
                let on = lerp(9.0, w - 6.0, t);
                p.rr(b(x + (w - on) / 2.0, 16.5 - 6.0 * t, on, 12.0 * t), 6.0, c.accent, t.min(1.0));
                x += w;
            }
        });
        p.scene(k * k, 0.96 + 0.04 * k, l.l, 0.0, |p| {
            for (i, d) in desks.iter().enumerate() {
                let r = b(20.0, 38.0 + i as f32 * 47.0, 272.0, 43.0);
                let over = p.hit(r, Hit::Workspace(i));
                if d.active || over {
                    p.rr(r, 14.0, c.ink, if d.active { 0.11 } else { 0.06 });
                }
                p.text(d.number(), b(r.l, r.t, 38.0, 43.0), (F, 14.0, 700), Align::Center, if d.active { c.accent } else { c.dim }, 1.0);
                if d.apps.is_empty() {
                    let name = d.label.split(" · ").nth(1).unwrap_or("Empty");
                    p.text(name, b(r.l + 42.0, r.t, 200.0, 43.0), (F, 13.0, 450), Align::Start, c.dim, 1.0);
                }
                let w = (222.0 / d.apps.len().max(1) as f32).min(74.0);
                for (j, (exe, win)) in d.apps.iter().take(6).enumerate() {
                    let q = b(r.l + 42.0 + j as f32 * w, r.t + 5.0, w - 5.0, 33.0);
                    p.rr(q, 9.0, if d.active { c.accent } else { c.ink }, if d.active { 0.24 } else { 0.10 });
                    p.exe(exe, b(q.l + q.w() / 2.0 - 10.0, q.t + 6.5, 20.0, 20.0));
                    p.hit(q, Hit::Window { workspace: i, window: *win });
                }
            }
        });
    });
}

fn island(p: &mut P, cx: f32) {
    let c = p.c;
    p.hit(b(cx - 106.0, 0.0, 212.0, 34.0), Hit::Clock);
    let t = p.clock();
    p.text(&t, b(cx - 98.0, 0.0, 60.0, 33.0), (F, 15.0, 700), Align::Center, c.ink, 1.0);
    let v = p.time();
    let day = format!("{} {}", v.day, &MONTHS[(v.month as usize + 11) % 12][..3]);
    p.text(&day, b(cx + 34.0, 0.0, 66.0, 33.0), (F, 14.0, 550), Align::Center, c.ink, 1.0);
    // The sound, if there is any; a row of dots if there is none.
    let playing = p.media().is_some_and(|m| m.playing);
    for (i, v) in (if playing { p.sound(7) } else { vec![0.0; 7] }).into_iter().enumerate() {
        let h = 3.0 + 13.0 * v;
        p.rr(b(cx - 25.0 + i as f32 * 7.6, 16.5 - h / 2.0, 3.6, h), 2.0, c.accent, if playing { 1.0 } else { 0.4 });
    }
}

fn track(p: &mut P, x: Box2) {
    let c = p.c;
    p.hit(x, Hit::Clock);
    let Some(m) = p.media() else { return };
    p.cover(b(x.l + 18.0, 17.0, 76.0, 76.0), 18.0);
    p.text(&m.title, b(x.l + 110.0, 15.0, 260.0, 25.0), (F, 16.5, 700), Align::Start, c.ink, 1.0);
    p.text(&m.artist, b(x.l + 110.0, 38.0, 260.0, 21.0), (F, 13.5, 450), Align::Start, c.dim, 1.0);
    p.wave(x.l + 112.0, x.r - 74.0, 78.0, 4.5, c.accent, gfx::mix(c.ground, c.ink, 0.26), true);
    let k = b(x.r - 62.0, 56.0, 42.0, 42.0);
    p.rr(k, 21.0, c.accent, 1.0);
    p.ico(if m.playing { "pause" } else { "play_arrow" }, k.l + 21.0, k.t + 21.0, 22.0, c.on, true);
    p.hit(k, Hit::Panel(Ctl::PlayPause));
    for (i, v) in p.sound(9).into_iter().enumerate() {
        let h = 3.0 + 20.0 * v;
        p.rr(b(x.r - 78.0 + i as f32 * 6.4, 40.0 - h, 3.4, h), 2.0, c.second, 0.9);
    }
}

fn month(p: &mut P, x: Box2) {
    let c = p.c;
    let head = format!("{}  ·  {}", p.clock(), p.date());
    p.text(&head, b(x.l, 9.0, x.w(), 28.0), (F, 15.0, 650), Align::Center, c.ink, 1.0);
    let g = b(x.l + 18.0, 48.0, 338.0, 254.0);
    let (days, today) = p.month();
    let gw = g.w() / 7.0;
    let gh = (g.h() - 26.0) / (days.len() / 7) as f32;
    for (i, d) in WEEK.iter().enumerate() {
        p.text(d, b(g.l + i as f32 * gw, g.t, gw, 24.0), (F, 12.5, 500), Align::Center, c.dim, 1.0);
    }
    for (i, d) in days.iter().enumerate().filter(|v| *v.1 > 0) {
        let q = b(g.l + (i % 7) as f32 * gw, g.t + 26.0 + (i / 7) as f32 * gh, gw, gh);
        if *d == today {
            p.rr(b(q.l + 3.0, q.t + gh / 2.0 - 16.0, gw - 6.0, 32.0), 11.0, c.accent, 1.0);
        }
        p.text(&d.to_string(), q, (F, 14.0, if *d == today { 750 } else { 480 }), Align::Center, if *d == today { c.on } else { c.ink }, 1.0);
    }
    let w = Box2::new(g.r + 14.0, 48.0, x.r - 16.0, 302.0);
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
    p.avatar(b(x.l + 16.0, 14.0, 42.0, 42.0), 21.0);
    p.text(&sys_link::user_name(), b(x.l + 70.0, 13.0, 150.0, 24.0), (F, 15.5, 700), Align::Start, c.ink, 1.0);
    p.text(&sys_link::uptime(), b(x.l + 70.0, 34.0, 170.0, 20.0), (F, 12.5, 450), Align::Start, c.dim, 1.0);
    let off = b(x.r - 58.0, 14.0, 42.0, 42.0);
    let over = p.hit(off, Hit::Power);
    p.rr(off, 21.0, c.second, if over { 0.34 } else { 0.20 });
    p.ico("power_settings_new", off.l + 21.0, off.t + 21.0, 20.0, c.second, false);
    let w = (x.w() - 42.0) / 2.0;
    for (i, s) in p.switches().iter().take(6).enumerate() {
        let q = b(x.l + 16.0 + (i % 2) as f32 * (w + 10.0), 72.0 + (i / 2) as f32 * 74.0, w, 64.0);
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
    let mut y = 304.0;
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

fn volume(p: &mut P, x: Box2) {
    let c = p.c;
    let (g, v, line, l) = p.osd();
    p.ico(g, x.l + 26.0, x.t + 23.0, 20.0, c.accent, false);
    if let Some(t) = line {
        p.text(&t, b(x.l + 46.0, x.t, x.w() - 60.0, 46.0), (F, 14.5, 600), Align::Start, c.ink, 1.0);
        return;
    }
    let r = b(x.l + 46.0, x.t + 19.0, x.w() - 108.0, 8.0);
    p.rr(r, 4.0, c.ink, 0.16);
    let k = p.frac("vol", 0, v, BOUNCE).clamp(0.0, 1.0);
    p.rr(b(r.l, r.t, (r.w() * k).max(8.0), 8.0), 4.0, c.accent, 1.0);
    p.hit(r.grow(10.0), Hit::Level(l, p.px(&r)));
    p.text(&format!("{:.0}", v * 100.0), b(x.r - 58.0, x.t, 40.0, 46.0), (F, 16.0, 700), Align::End, c.ink, 1.0);
}

fn letter(p: &mut P, n: &crate::shell::frame::notifs::Notif, x: Box2) {
    let c = p.c;
    p.hit(x, Hit::Notif(n.id));
    let a = b(x.l + 16.0, x.t + 16.0, 46.0, 46.0);
    p.rr(a, 15.0, c.second, 1.0);
    p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), a, (F, 21.0, 700), Align::Center, c.on, 1.0);
    p.text(&n.summary, b(a.r + 14.0, x.t + 15.0, x.w() - 130.0, 24.0), (F, 15.0, 700), Align::Start, c.ink, 1.0);
    p.text(&n.body, b(a.r + 14.0, x.t + 38.0, x.w() - 130.0, 22.0), (F, 13.5, 450), Align::Start, c.dim, 1.0);
    let k = b(x.r - 46.0, x.t + 23.0, 32.0, 32.0);
    if p.hit(k, Hit::NotifClose(n.id)) {
        p.rr(k, 16.0, c.ink, 0.12);
    }
    p.ico("close", k.l + 16.0, k.t + 16.0, 16.0, c.dim, false);
}
