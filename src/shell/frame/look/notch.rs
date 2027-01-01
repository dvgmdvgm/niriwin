//! **Notch**: the edge itself is cut, and the cut turns into whatever is asked for (ADR 0020), on whichever edge
//! the user stood it.

use super::*;

const F: Face = Face::Sans;

fn card(p: &P, x: Box2) {
    p.rr(x, 18.0, 0xFF_FF_FF, 0.07);
}

pub fn paint(p: &mut P) {
    // The panel's 748 by 414 and the widest message, with the air a form stands in.
    p.zoom(p.fit(780.0, 444.0).min(1.0), forms);
}

fn forms(p: &mut P) {
    let (main, find, power, osd) = (p.open(Kind::Dashboard), p.open(Kind::Launcher), p.open(Kind::Session), p.open(Kind::Osd));
    let (notes, osd_on) = (if main { Vec::new() } else { p.letters(76.0, 6.0, SOFT) }, p.osd());
    // The desktop as it was when the first of them opened, for all that is out.
    let any = main || find || power || osd || !notes.is_empty();
    let gone = p.look.springs.iter().filter(|(k, _)| k.0 == "cut").all(|(_, s)| s.0.pos()[0] < 2.0);
    let shot = p.behind(any, gone, b(0.0, 0.0, p.w, p.h));
    let wide = (p.free().w() - 80.0).min(748.0);
    grow(p, Kind::Dashboard, 0, (wide, 414.0), main, &shot, |p, x| panel(p, x.grow(-14.0)));
    grow(p, Kind::Launcher, 1, (320.0, 402.0), find, &shot, |p, x| programs(p, x.grow(-14.0)));
    grow(p, Kind::Session, 2, (388.0, 104.0), power, &shot, |p, x| verbs(p, x.grow(-12.0)));
    grow(p, Kind::Osd, 3, (356.0, osd_on.deep(44.0) + 8.0), osd, &shot, |p, x| volume(p, b(x.l + 15.0, x.t + 3.0, x.w() - 30.0, x.h() - 8.0), &osd_on));
    grow(p, Kind::Notifications, 4, (424.0, column(&notes, 6.0).max(76.0) + 16.0), !notes.is_empty(), &shot, |p, x| notes.iter().for_each(|n| letter(p, n, n.at(x.grow(-8.0)))));
}

/// **A cut that grows**: out of the edge under what stands in its zone, as deep as the band and then its own
/// depth, `w` by `h` of it free for `draw`.
#[allow(clippy::too_many_arguments)]
fn grow(p: &mut P, k: Kind, n: usize, (w, h): (f32, f32), on: bool, shot: &Option<Small>, draw: impl FnOnce(&mut P, Box2)) {
    let c = p.c;
    let rest = p.place(k, w, h, 0.0);
    let side = p.side(k);
    let flat = matches!(side, Side::Top | Side::Bottom);
    let free = p.free();
    let (edge, band, own) = match side {
        Side::Top => (0.0, free.t, h),
        Side::Bottom => (p.h, p.h - free.b, h),
        Side::Left => (0.0, free.l, w),
        Side::Right => (p.w, p.w - free.r, w),
    };
    let (ra, rz) = if flat { (rest.l, rest.r) } else { (rest.t, rest.b) };
    let mid = (ra + rz) / 2.0;
    let (fa, fz) = p.seat(k).map_or((mid - 40.0, mid + 40.0), |s| if flat { (s.l - 12.0, s.r + 12.0) } else { (s.t - 12.0, s.b + 12.0) });
    let feel = if on { BOUNCE } else { SOFT };
    let id = 3 * n;
    let a = p.to("cut.a", id, if on { ra } else { fa.max(ra) }, feel);
    let z = p.to("cut.a", id + 1, if on { rz } else { fz.min(rz) }, feel);
    let deep = p.to("cut", n, if on { own } else { 0.0 }, feel).max(0.0);
    if deep < 1.0 {
        return;
    }
    let big = (deep / 200.0).clamp(0.0, 1.0);
    let o = crate::shell::dress::cut(side, edge, a, z, band + deep, lerp(14.0, 24.0, big), lerp(18.0, 28.0, big));
    let body = if flat { Box2::new(a, edge.min(edge + (band + deep) * if side == Side::Top { 1.0 } else { -1.0 }), z, edge.max(edge + (band + deep) * if side == Side::Top { 1.0 } else { -1.0 })) } else { Box2::new(edge.min(edge + (band + deep) * if side == Side::Left { 1.0 } else { -1.0 }), a, edge.max(edge + (band + deep) * if side == Side::Left { 1.0 } else { -1.0 }), z) };
    if big > 0.2 {
        p.shade(body, 28.0, 16.0, 6.0, 0.45 * big);
    }
    if let Some(g) = p.shape(&o) {
        if let Some(s) = shot.clone().or_else(|| p.wall()) {
            p.glass(&s, &g, 1.0);
        }
        gfx::fill_geometry(p.kit, &g, c.ground, 0.82);
    }
    p.mark(body.grow(28.0));
    // What of it is off the band takes the mouse; the band's own widgets keep theirs.
    let open = body.intersect(&free);
    if on {
        p.solid(open);
    }
    let t = p.yes("in", n, on, if on { (150.0, 1.0) } else { (900.0, 1.0) });
    let (kit, clip) = (p.kit, p.px(&open));
    gfx::clip(kit, clip, || p.scene(t * t, 0.94 + 0.06 * t, (rest.l + rest.r) / 2.0, (rest.t + rest.b) / 2.0, |p| draw(p, rest)));
}

fn volume(p: &mut P, x: Box2, o: &Osd) {
    let c = p.c;
    if let Some((glyph, line)) = &o.notice {
        p.ico(glyph, x.l + 14.0, x.t + 22.0, 20.0, c.ink, false);
        p.text(line, b(x.l + 36.0, x.t, x.w() - 40.0, 44.0), (F, 15.0, 600), Align::Start, c.ink, 1.0);
        return;
    }
    for (i, (s, l, glyph, v)) in o.levels.iter().enumerate() {
        let y = x.t + i as f32 * 44.0;
        p.ico(glyph, x.l + 14.0, y + 22.0, 20.0, c.ink, false);
        let rail = b(x.l + 36.0, y + 18.0, x.w() - 122.0, 8.0);
        p.rr(rail, 4.0, c.ink, 0.18);
        let k = p.frac("vol", *s as usize, *v, BOUNCE).clamp(0.0, 1.0);
        p.rr(b(rail.l, rail.t, (rail.w() * k).max(8.0), 8.0), 4.0, c.accent, 1.0);
        p.hit(rail.grow(10.0), Hit::Level(*l, p.px(&rail)));
        p.text(&format!("{:.0}", v * 100.0), b(rail.r + 4.0, y, 44.0, 44.0), (F, 19.0, 700), Align::End, c.ink, 1.0);
        if *s == Slider::Brightness {
            p.timer(x.r - 15.0, y + 22.0, if o.schedule { (c.accent, 1.0) } else { (c.ink, 0.12) }, if o.schedule { c.on } else { c.ink });
        }
    }
    if o.schedule {
        p.schedule(b(x.l, x.t + o.levels.len() as f32 * 44.0, x.w() + 8.0, SCHEDULE.1));
    }
}

fn letter(p: &mut P, l: &Letter, x: Box2) {
    let (c, n) = (p.c, &l.n);
    p.hit(x, Hit::Notif(n.id));
    let a = b(x.l + 6.0, x.t + 14.0, 48.0, 48.0);
    p.rr(a, 16.0, c.accent, 1.0);
    p.text(&n.app.chars().next().unwrap_or('•').to_uppercase().to_string(), a, (F, 22.0, 700), Align::Center, c.on, 1.0);
    p.text(&n.summary, b(a.r + 14.0, x.t + 15.0, x.w() - 110.0, 24.0), (F, 16.0, 700), Align::Start, c.ink, 1.0);
    p.says(l, b(a.r + 14.0, x.t + 38.0, x.w() - 110.0, 22.0), (F, 14.0, 450), c.dim, 1.0);
    let k = b(x.r - 38.0, x.t + 22.0, 32.0, 32.0);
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
    let tab = p.m.tab.min(TABS - 1);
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
    slider(p, b(x.r - 44.0, x.t, 44.0, x.h()), Slider::Volume, "volume_up");
    if both {
        slider(p, b(x.r - 100.0, x.t, 44.0, x.h()), Slider::Brightness, "light_mode");
    }
    let q = Box2::new(x.l + 60.0, x.t, x.r - lw - 12.0, x.b);
    match tab {
        0 => home(p, q),
        1 => machine(p, q),
        _ => verbs(p, b(q.l + (q.w() - 460.0) / 2.0, q.t + 140.0, 460.0, 96.0)),
    }
}

fn slider(p: &mut P, x: Box2, s: Slider, glyph: &str) {
    let c = p.c;
    p.rr(x, 22.0, 0xFF_FF_FF, 0.08);
    let v = p.level(if s == Slider::Volume { Level::Volume } else { Level::Brightness });
    let k = p.frac("lev", s as usize, v, BOUNCE).clamp(0.0, 1.0);
    p.rr(Box2::new(x.l, x.b - (x.h() * k).max(44.0), x.r, x.b), 20.0, c.accent, 1.0);
    p.ico(glyph, x.l + 22.0, x.b - 22.0, 20.0, c.on, true);
    p.hit(x, Hit::Slider(s, p.px(&x)));
}

/// Search, and the programs.
fn programs(p: &mut P, x: Box2) {
    let c = p.c;
    let a = x.w();
    let f = b(x.l, x.t, a, 44.0);
    p.rr(f, 15.0, 0xFF_FF_FF, 0.08);
    p.ico("search", f.l + 22.0, f.t + 22.0, 19.0, c.dim, false);
    p.field(b(f.l + 42.0, f.t, a - 54.0, 44.0), (F, 15.0, 500), c.ink, c.dim);
    let rows = p.rows();
    let sel = p.st.launcher.selected.min(rows.len().saturating_sub(1));
    if !rows.is_empty() {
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
}

fn home(p: &mut P, x: Box2) {
    let c = p.c;
    let m = 252.0;
    // Switches, music, the month.
    let l = x.l;
    let sw = p.switches();
    let n = sw.len().max(1) as f32;
    let cw = (m - (n - 1.0) * 7.0) / n;
    for (i, s) in sw.iter().enumerate() {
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
    p.calendar(Box2::new(cb.l + 10.0, cb.t + 8.0, cb.r - 10.0, cb.b - 8.0), (F, 13.0), (c.ink, c.dim, c.on), |p, x, y| p.rr(b(x - 15.0, y - 12.0, 30.0, 24.0), 12.0, c.accent, 1.0));
    // The sky, over the notifications.
    let wb = b(cb.r + 12.0, x.t, x.r - cb.r - 12.0, 70.0);
    card(p, wb);
    let (icon, warm, words) = match p.weather() {
        Some(s) => (s.icon, format!("{:.0}°", s.temp), s.description),
        None => ("cloud".into(), "--".into(), "No weather yet".into()),
    };
    p.ico(&icon, wb.l + 36.0, wb.t + 35.0, 32.0, c.second, true);
    p.text(&warm, b(wb.l + 66.0, wb.t, 76.0, 70.0), (F, 30.0, 700), Align::Start, c.ink, 1.0);
    p.text(&words, Box2::new(wb.l + 142.0, wb.t, wb.r - 12.0, wb.b), (F, 14.0, 500), Align::Start, c.dim, 1.0);
    // The notifications.
    let nb = Box2::new(wb.l, wb.b + 11.0, x.r, x.b);
    card(p, nb);
    p.text("Notifications", b(nb.l + 16.0, nb.t + 10.0, 160.0, 26.0), (F, 16.0, 700), Align::Start, c.ink, 1.0);
    let notes = p.notes();
    if notes.is_empty() {
        p.ico("notifications_off", (nb.l + nb.r) / 2.0, nb.t + nb.h() / 2.0 - 8.0, 32.0, c.dim, false);
        p.text("All quiet", b(nb.l, nb.t + nb.h() / 2.0 + 14.0, nb.w(), 24.0), (F, 14.0, 500), Align::Center, c.dim, 1.0);
    }
    for (i, n) in notes.iter().take(4).enumerate() {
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
