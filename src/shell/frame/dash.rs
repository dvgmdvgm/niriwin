//! **The dashboard** (caelestia's `modules/dashboard`, the video's top drawer): a tab row
//! - Dashboard, Media, Performance, Workspaces - with a sliding underline, and pages that
//! slide sideways under it. Sizes are the video's at 100 %.

use crate::model::frame::Box2;
use crate::shell::frame::gfx::{self, Align, Face};
use crate::shell::frame::paint::{card, Ctx, NO_DATA};
use crate::shell::frame::panels::{mmss, seek, Ctl, Level};
use crate::shell::frame::{sys_link, Hit, Mon, State};

pub const TABS: [(&str, &str); 4] =
    [("dashboard", "Dashboard"), ("queue_music", "Media"), ("speed", "Performance"), ("workspaces", "Workspaces")];

/// Each page's panel size, logical px (measured off the video).
const SIZES: [(f32, f32); 4] = [(870.0, 510.0), (940.0, 443.0), (866.0, 373.0), (870.0, 420.0)];

/// The tab row's height and the page's top.
const TABS_H: f32 = 73.0;
const PAGE_TOP: f32 = 88.0;
const PAD: f32 = 15.0;

/// Whether the dashboard has something moving of its own (the media page's visualiser).
pub fn live(m: &Mon) -> bool {
    // Paced by the sound itself, not the media session: a player without SMTC (or SMTC off)
    // would otherwise leave the ring repainting only on unrelated data changes.
    media_shown(m)
        && (sys_link::visualiser().iter().any(|b| *b > 0.0)
            || crate::shell::bar_data::current().media.flatten().is_some_and(|x| x.playing))
}

/// The media page is open, or opening.
pub fn media_shown(m: &Mon) -> bool {
    m.tab == 1 && m.drawers.dashboard.shown.target() > 0.0
}

/// The panel's size now: between two pages' while the tab slides.
pub fn size(m: &Mon, s: f32, now: f64) -> (f32, f32) {
    let t = m.tab_anim.at(now).clamp(0.0, 3.0) as f32;
    let a = t.floor() as usize;
    let b = (a + 1).min(3);
    let f = t - a as f32;
    let (w0, h0) = SIZES[a];
    let (w1, h1) = SIZES[b];
    ((w0 + (w1 - w0) * f) * s, (h0 + (h1 - h0) * f) * s)
}

pub fn paint(ctx: &mut Ctx, st: &mut State, idx: usize, r: Box2) {
    let c = ctx.c;
    let now = ctx.now;
    let tabf = st.mons[idx].tab_anim.at(now) as f32;
    let current = st.mons[idx].tab;
    // ---- the tab row
    let inner = Box2::new(r.l + ctx.px(PAD), r.t, r.r - ctx.px(PAD), r.t + ctx.px(TABS_H));
    let tw = inner.w() / TABS.len() as f32;
    ctx.hit(inner, Hit::Tabs);
    let label_font = ctx.font(Face::Sans, 12.0, 400);
    let mut widths = [0.0f32; 4];
    for (i, (icon, name)) in TABS.iter().enumerate() {
        let tb = Box2::new(inner.l + tw * i as f32, inner.t, inner.l + tw * (i as f32 + 1.0), inner.b);
        let on = i == current;
        let ink = if on { c.primary } else { c.on_surface_variant };
        ctx.state_layer(Box2::new(tb.l + ctx.px(4.0), tb.t + ctx.px(4.0), tb.r - ctx.px(4.0), tb.b - ctx.px(8.0)), ctx.px(12.0), &Hit::Tab(i));
        if on {
            ctx.icon_filled(icon, (tb.l + tb.r) / 2.0, tb.t + ctx.px(25.0), 13.5, ink);
        } else {
            ctx.icon(icon, (tb.l + tb.r) / 2.0, tb.t + ctx.px(25.0), 13.5, ink);
        }
        let lb = Box2::new(tb.l, tb.t + ctx.px(40.0), tb.r, tb.t + ctx.px(62.0));
        ctx.text(name, lb, label_font, Align::Center, ink);
        widths[i] = gfx::measure(ctx.kit, name, label_font).0;
        ctx.hit(tb, Hit::Tab(i));
    }
    // The underline: as wide as the label it is under (plus a little), sliding between.
    let a = tabf.floor().clamp(0.0, 3.0) as usize;
    let b = (a + 1).min(3);
    let f = (tabf - a as f32).clamp(-0.2, 1.2);
    let ucx = inner.l + tw * (tabf + 0.5);
    let uw = widths[a] + (widths[b] - widths[a]) * f + ctx.px(10.0);
    let uy = inner.t + ctx.px(TABS_H - 6.0);
    if crate::shell::skin::drawing().is_some() {
        // Nothing lies under it on a skin that could cover its lower half: a pill of its own.
        gfx::fill_rrect(ctx.kit, Box2::new(ucx - uw / 2.0, uy, ucx + uw / 2.0, uy + ctx.px(3.0)), ctx.px(1.5), c.primary, 1.0);
    } else {
        gfx::fill_rrect(ctx.kit, Box2::new(ucx - uw / 2.0, uy, ucx + uw / 2.0, uy + ctx.px(6.0)), ctx.px(3.0), c.primary, 1.0);
        gfx::fill_rrect(ctx.kit, Box2::new(ucx - uw / 2.0, uy + ctx.px(3.0), ucx + uw / 2.0, uy + ctx.px(6.0)), 0.0, c.surface, 1.0);
    }
    gfx::fill_rrect(ctx.kit, Box2::new(inner.l, inner.b, inner.r, inner.b + ctx.px(1.0)), 0.0, c.outline_variant, 1.0);

    // ---- the pages, side by side, sliding
    let view = Box2::new(r.l + ctx.px(PAD), r.t + ctx.px(PAGE_TOP), r.r - ctx.px(PAD), r.b - ctx.px(PAD));
    let kit = ctx.kit;
    gfx::clip(kit, view, || {
        for page in 0..TABS.len() {
            let d = page as f32 - tabf;
            if d.abs() >= 1.0 {
                continue;
            }
            let off = d * view.w();
            let pb = Box2::new(view.l + off, view.t, view.r + off, view.b);
            let live = ctx.live;
            ctx.live = live && d.abs() < 0.01;
            match page {
                0 => dashboard(ctx, st, idx, pb),
                1 => media(ctx, pb),
                2 => performance(ctx, pb),
                _ => workspaces(ctx, st, idx, pb),
            }
            ctx.live = live;
        }
    });
}

// ------------------------------------------------------------------------------ Dashboard

fn dashboard(ctx: &mut Ctx, st: &mut State, idx: usize, p: Box2) {
    let c = ctx.c;
    let g = ctx.px(12.0);
    let x = |v: f32| p.l + ctx.px(v);
    let y = |v: f32| p.t + ctx.px(v);
    let r16 = ctx.px(16.0);
    // Row 0: weather, user.
    let weather = Box2::new(x(0.0), y(0.0), x(249.0), y(124.0));
    let user = Box2::new(weather.r + g, y(0.0), x(626.0), y(124.0));
    // Right: media, both rows.
    let media = Box2::new(user.r + g, y(0.0), p.r, p.b);
    // Row 1: date, calendar, resources.
    let row1 = y(137.0);
    let date = Box2::new(x(0.0), row1, x(109.0), p.b);
    let resources = Box2::new(user.r - ctx.px(113.0), row1, user.r, p.b);
    let cal = Box2::new(date.r + g, row1, resources.l - g, p.b);
    for b in [weather, user, media, date, cal, resources] {
        card(ctx, b, r16);
    }

    // Weather.
    let w = sys_link::weather();
    let (icon, temp, desc) = match &w {
        Some(w) => (w.icon.as_str(), format!("{:.0}°C", w.temp), w.description.clone()),
        None => ("cloud", NO_DATA.to_string(), "No weather".to_string()),
    };
    ctx.icon(icon, weather.l + ctx.px(72.0), (weather.t + weather.b) / 2.0, 36.0, c.secondary);
    let tx = Box2::new(weather.l + ctx.px(118.0), weather.t + ctx.px(22.0), weather.r - ctx.px(8.0), weather.t + ctx.px(74.0));
    ctx.text(&temp, tx, ctx.font(Face::Sans, 28.0, 400), Align::Center, c.primary);
    let dx = Box2::new(tx.l, tx.b - ctx.px(4.0), tx.r, tx.b + ctx.px(24.0));
    ctx.text(&desc, dx, ctx.font(Face::Sans, 12.0, 400), Align::Center, c.on_surface);

    // User: the picture, then the OS, the shell, the uptime.
    let d = ctx.px(95.0);
    let av = Box2::new(user.l + ctx.px(14.0), (user.t + user.b - d) / 2.0, user.l + ctx.px(14.0) + d, (user.t + user.b + d) / 2.0);
    match sys_link::avatar(&st.settings.avatar) {
        Some((w, h, px)) => gfx::image(ctx.kit, &format!("avatar@{}", px.as_ptr() as usize), w, h, &px, av, 1.0, Some(d / 2.0)),
        None => {
            gfx::fill_circle(ctx.kit, (av.l + av.r) / 2.0, (av.t + av.b) / 2.0, d / 2.0, c.primary_container, 1.0);
            ctx.icon("person", (av.l + av.r) / 2.0, (av.t + av.b) / 2.0, 30.0, c.on_primary_container);
        }
    }
    let lines = [("desktop_windows", sys_link::os_name()), ("view_carousel", "NiriWin".to_string()), ("schedule", sys_link::uptime())];
    let lx = av.r + ctx.px(24.0);
    let f = ctx.font(Face::Sans, 12.0, 400);
    for (i, (glyph, text)) in lines.iter().enumerate() {
        let cy = user.t + ctx.px(27.0 + 35.0 * i as f32);
        let ink = [c.primary, c.secondary, c.tertiary][i];
        ctx.icon(glyph, lx + ctx.px(8.0), cy, 10.5, ink);
        ctx.text(":", Box2::new(lx + ctx.px(18.0), cy - ctx.px(11.0), lx + ctx.px(30.0), cy + ctx.px(11.0)), f, Align::Center, c.on_surface);
        ctx.text(text, Box2::new(lx + ctx.px(34.0), cy - ctx.px(12.0), user.r - ctx.px(8.0), cy + ctx.px(12.0)), f, Align::Start, c.on_surface);
    }

    // Date and time: hours, three dots, minutes, the day.
    let t = crate::shell::frame::local_time();
    let big = ctx.font(Face::Rubik, 21.0, 600);
    let cxd = (date.l + date.r) / 2.0;
    let mid = (date.t + date.b) / 2.0;
    ctx.text(&format!("{:02}", t.hour), Box2::new(date.l, mid - ctx.px(68.0), date.r, mid - ctx.px(22.0)), big, Align::Center, c.on_surface_variant);
    for k in [-1.0f32, 0.0, 1.0] {
        gfx::fill_circle(ctx.kit, cxd + k * ctx.px(10.0), mid - ctx.px(1.0), ctx.px(3.2), c.primary, 1.0);
    }
    ctx.text(&format!("{:02}", t.minute), Box2::new(date.l, mid + ctx.px(18.0), date.r, mid + ctx.px(64.0)), big, Align::Center, c.on_surface_variant);
    let day = format!("{}, {}", WEEKDAYS_SHORT[t.weekday as usize], t.day);
    ctx.text(&day, Box2::new(date.l, mid + ctx.px(84.0), date.r, mid + ctx.px(110.0)), ctx.font(Face::Sans, 11.0, 400), Align::Center, c.outline);

    // Calendar.
    calendar(ctx, cal, st.mons[idx].month_offset);

    // Resources: three vertical bars, CPU, memory, storage.
    let data = crate::shell::bar_data::current();
    let storage = sys_link::storage().map(|(u, t)| (u / t.max(0.001)) as f32);
    let vals = [data.cpu.map(|v| v / 100.0), data.ram.map(|v| v / 100.0), storage];
    let inks = [c.primary, c.secondary, c.tertiary];
    let glyphs = ["memory", "memory_alt", "hard_disk"];
    let bw = ctx.px(8.0);
    let top = resources.t + ctx.px(16.0);
    let bot = resources.b - ctx.px(36.0);
    for i in 0..3 {
        let cxr = resources.l + resources.w() * (i as f32 + 1.0) / 4.0;
        gfx::fill_rrect(ctx.kit, Box2::new(cxr - bw / 2.0, top, cxr + bw / 2.0, bot), bw / 2.0, c.surface_container_highest, 1.0);
        if let Some(v) = vals[i] {
            let hgt = (bot - top) * v.clamp(0.02, 1.0);
            gfx::fill_rrect(ctx.kit, Box2::new(cxr - bw / 2.0, bot - hgt, cxr + bw / 2.0, bot), bw / 2.0, inks[i], 1.0);
        }
        ctx.icon(glyphs[i], cxr, resources.b - ctx.px(18.0), 10.0, inks[i]);
    }

    // Media (mini).
    media_card(ctx, media);
}

pub const WEEKDAYS_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEK_HEAD: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

fn calendar(ctx: &mut Ctx, b: Box2, offset: i32) {
    let c = ctx.c;
    ctx.hit(b, Hit::Calendar);
    let t = crate::shell::frame::local_time();
    // The month shown.
    let total = t.year as i32 * 12 + (t.month as i32 - 1) + offset;
    let (year, month) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let first = crate::shell::frame::weekday(year, month, 1); // 0 = Sunday
    let lead = (first + 6) % 7; // days of the previous month shown before the 1st
    let days = crate::shell::frame::days_in_month(year, month) as i32;
    let prev_days = crate::shell::frame::days_in_month(if month == 1 { year - 1 } else { year }, if month == 1 { 12 } else { month - 1 }) as i32;
    let cols = 7.0;
    let pad = ctx.px(12.0);
    let cw = (b.w() - 2.0 * pad) / cols;
    let head = ctx.font(Face::Sans, 12.0, 500);
    let body = ctx.font(Face::Sans, 12.0, 400);
    let row_h = ctx.px(34.0);
    let top = b.t + ctx.px(14.0);
    for (i, name) in WEEK_HEAD.iter().enumerate() {
        let x0 = b.l + pad + cw * i as f32;
        ctx.text(name, Box2::new(x0, top, x0 + cw, top + ctx.px(24.0)), head, Align::Center, c.on_surface);
    }
    for cell in 0..42 {
        let row = cell / 7;
        let col = cell % 7;
        let n = cell as i32 - lead as i32 + 1;
        let (label, this_month) = if n < 1 {
            (prev_days + n, false)
        } else if n > days {
            (n - days, false)
        } else {
            (n, true)
        };
        let x0 = b.l + pad + cw * col as f32;
        let y0 = top + ctx.px(32.0) + row_h * row as f32;
        if y0 + row_h > b.b + ctx.px(4.0) {
            break;
        }
        let cell_box = Box2::new(x0, y0, x0 + cw, y0 + row_h);
        let today = this_month && offset == 0 && label == t.day as i32;
        let mut ink = if this_month { c.on_surface } else { c.outline };
        if today {
            gfx::fill_circle(ctx.kit, (cell_box.l + cell_box.r) / 2.0, (cell_box.t + cell_box.b) / 2.0, ctx.px(16.0), c.primary, 1.0);
            ink = c.on_primary;
        }
        ctx.text(&label.to_string(), cell_box, body, Align::Center, ink);
    }
    let _ = (year, month);
}

/// The mini media card: cover, title, album, artist, transport.
fn media_card(ctx: &mut Ctx, b: Box2) {
    let c = ctx.c;
    let media = crate::shell::bar_data::current().media.flatten();
    let cx = (b.l + b.r) / 2.0;
    let d = ctx.px(140.0);
    let cover_c = b.t + ctx.px(99.0);
    let cover = Box2::new(cx - d / 2.0, cover_c - d / 2.0, cx + d / 2.0, cover_c + d / 2.0);
    match sys_link::cover() {
        Some((w, h, px)) => gfx::image(ctx.kit, &format!("cover@{}", px.as_ptr() as usize), w, h, &px, cover, 1.0, Some(d / 2.0)),
        None => {
            gfx::fill_circle(ctx.kit, cx, cover_c, d / 2.0, c.surface_container_highest, 1.0);
            ctx.icon("music_note", cx, cover_c, 36.0, c.on_surface_variant);
        }
    }
    // Progress as a short pill on the cover's left (the video's mark).
    if let Some(m) = &media {
        if let (Some(pos), Some(len)) = (m.position, m.length) {
            let frac = (pos / len.max(1.0)).clamp(0.0, 1.0) as f32;
            gfx::arc(ctx.kit, cx, cover_c, d / 2.0 + ctx.px(8.0), 180.0, 180.0 * frac, ctx.px(4.0), c.primary, 1.0);
        }
    }
    let f = ctx.font(Face::Sans, 12.0, 400);
    let small = ctx.font(Face::Sans, 10.5, 400);
    let (title, album, artist) = match &media {
        Some(m) => (m.title.clone(), m.album.to_uppercase(), m.artist.clone()),
        None => ("Nothing playing".to_string(), String::new(), String::new()),
    };
    let lx = Box2::new(b.l + ctx.px(10.0), b.t + ctx.px(180.0), b.r - ctx.px(10.0), b.t + ctx.px(204.0));
    ctx.text(&title, lx, f, Align::Center, c.on_surface);
    ctx.text(&album, Box2::new(lx.l, lx.b + ctx.px(4.0), lx.r, lx.b + ctx.px(26.0)), small, Align::Center, c.outline);
    ctx.text(&artist, Box2::new(lx.l, lx.b + ctx.px(30.0), lx.r, lx.b + ctx.px(54.0)), f, Align::Center, c.secondary);
    let ty = lx.b + ctx.px(80.0);
    let playing = media.as_ref().is_some_and(|m| m.playing);
    for (i, (glyph, hit)) in [("skip_previous", Hit::MediaPrevious), (if playing { "pause" } else { "play_arrow" }, Hit::MediaPlayPause), ("skip_next", Hit::MediaNext)]
        .into_iter()
        .enumerate()
    {
        let x0 = cx + (i as f32 - 1.0) * ctx.px(42.0);
        let hb = Box2::new(x0 - ctx.px(16.0), ty - ctx.px(16.0), x0 + ctx.px(16.0), ty + ctx.px(16.0));
        ctx.state_layer(hb, ctx.px(16.0), &hit);
        ctx.icon_filled(glyph, x0, ty, 13.5, c.on_surface);
        ctx.hit(hb, hit);
    }
    bongo(ctx, cx, b.b - ctx.px(52.0), 1.6, playing);
}

/// The little cat that taps along while something plays (caelestia's bongocat), drawn.
fn bongo(ctx: &Ctx, cx: f32, cy: f32, size: f32, playing: bool) {
    let c = ctx.c;
    let k = ctx.kit;
    let s = ctx.s * size;
    let ink = c.on_surface;
    let w = 64.0 * s;
    let h = 34.0 * s;
    // Body: a soft loaf.
    let body = Box2::new(cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0);
    gfx::fill_rrect(k, body, h / 2.0, 0xFFFFFF, 1.0);
    gfx::stroke_rrect(k, body, h / 2.0, 1.6 * s, ink, 1.0);
    // Ears.
    for ex in [-0.18f32, 0.28] {
        let x0 = cx + ex * w;
        gfx::line(k, x0 - 7.0 * s, cy - h / 2.0 + 2.0 * s, x0, cy - h / 2.0 - 9.0 * s, 1.6 * s, ink, 1.0, true);
        gfx::line(k, x0, cy - h / 2.0 - 9.0 * s, x0 + 7.0 * s, cy - h / 2.0 + 1.0 * s, 1.6 * s, ink, 1.0, true);
    }
    // Face.
    gfx::fill_circle(k, cx - 4.0 * s, cy - 2.0 * s, 1.8 * s, ink, 1.0);
    gfx::fill_circle(k, cx + 12.0 * s, cy - 2.0 * s, 1.8 * s, ink, 1.0);
    gfx::line(k, cx + 2.0 * s, cy + 3.0 * s, cx + 4.0 * s, cy + 5.0 * s, 1.2 * s, ink, 1.0, true);
    gfx::line(k, cx + 4.0 * s, cy + 5.0 * s, cx + 6.0 * s, cy + 3.0 * s, 1.2 * s, ink, 1.0, true);
    gfx::fill_circle(k, cx + 16.0 * s, cy + 6.0 * s, 3.0 * s, 0xF4A0B0, 0.8);
    // Paws: tapping in turn while playing.
    let beat = if playing { ((ctx.now / 180.0) as i64 % 2) as f32 } else { 0.5 };
    for (i, px) in [-w * 0.42, w * 0.38].into_iter().enumerate() {
        let up = if i as f32 == beat { -6.0 * s } else { 0.0 };
        gfx::fill_circle(k, cx + px, cy + h / 2.0 - 3.0 * s + up, 4.5 * s, 0xFFFFFF, 1.0);
        gfx::arc(k, cx + px, cy + h / 2.0 - 3.0 * s + up, 4.5 * s, 0.0, 359.0, 1.4 * s, ink, 1.0);
    }
    if playing {
        for (j, dx0) in [-w * 0.62, -w * 0.56].into_iter().enumerate() {
            gfx::line(k, cx + dx0, cy + 8.0 * s + j as f32 * 5.0 * s, cx + dx0 - 4.0 * s, cy + 10.0 * s + j as f32 * 6.0 * s, 1.6 * s, c.error, 0.9, true);
        }
    }
}

// ------------------------------------------------------------------------------ Media

fn media(ctx: &mut Ctx, p: Box2) {
    let c = ctx.c;
    let media = crate::shell::bar_data::current().media.flatten();
    // Left: the cover in a ring of bars.
    let ccx = p.l + ctx.px(178.0);
    let ccy = p.t + ctx.px(170.0);
    let d = ctx.px(150.0);
    let bars = sys_link::visualiser();
    let n = 60usize;
    for i in 0..n {
        let a = -90.0 + 360.0 * i as f32 / n as f32;
        let v = bars.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let r0 = d / 2.0 + ctx.px(12.0);
        let len = ctx.px(3.0) + v * ctx.px(48.0);
        let (sa, ca) = a.to_radians().sin_cos();
        gfx::line(ctx.kit, ccx + ca * r0, ccy + sa * r0, ccx + ca * (r0 + len), ccy + sa * (r0 + len), ctx.px(4.0), c.primary, 1.0, true);
    }
    let cover = Box2::new(ccx - d / 2.0, ccy - d / 2.0, ccx + d / 2.0, ccy + d / 2.0);
    match sys_link::cover() {
        Some((w, h, px)) => gfx::image(ctx.kit, &format!("cover@{}", px.as_ptr() as usize), w, h, &px, cover, 1.0, Some(d / 2.0)),
        None => {
            gfx::fill_circle(ctx.kit, ccx, ccy, d / 2.0, c.surface_container_highest, 1.0);
            ctx.icon("music_note", ccx, ccy, 40.0, c.on_surface_variant);
        }
    }
    // Middle: what plays, the transport, the seek bar, the player.
    let mid = Box2::new(p.l + ctx.px(340.0), p.t, p.l + ctx.px(590.0), p.b);
    let f = ctx.font(Face::Sans, 12.0, 400);
    let small = ctx.font(Face::Sans, 10.5, 400);
    let (title, album, artist) = match &media {
        Some(m) => (m.title.clone(), m.album.to_uppercase(), m.artist.clone()),
        None => ("Nothing playing".to_string(), String::new(), String::new()),
    };
    let cx = (mid.l + mid.r) / 2.0;
    ctx.text(&title, Box2::new(mid.l, p.t + ctx.px(48.0), mid.r, p.t + ctx.px(72.0)), f, Align::Center, c.on_surface);
    ctx.text(&album, Box2::new(mid.l, p.t + ctx.px(78.0), mid.r, p.t + ctx.px(100.0)), small, Align::Center, c.outline);
    ctx.text(&artist, Box2::new(mid.l, p.t + ctx.px(104.0), mid.r, p.t + ctx.px(128.0)), f, Align::Center, c.secondary);
    let ty = p.t + ctx.px(145.0);
    let playing = media.as_ref().is_some_and(|m| m.playing);
    for (i, (glyph, hit)) in [("skip_previous", Hit::MediaPrevious), (if playing { "pause" } else { "play_arrow" }, Hit::MediaPlayPause), ("skip_next", Hit::MediaNext)]
        .into_iter()
        .enumerate()
    {
        let x0 = cx + (i as f32 - 1.0) * ctx.px(52.0);
        let r = if i == 1 { ctx.px(22.0) } else { ctx.px(16.0) };
        let hb = Box2::new(x0 - r, ty - r, x0 + r, ty + r);
        if i == 1 {
            gfx::fill_circle(ctx.kit, x0, ty, r, c.primary, 1.0);
            ctx.icon_filled(glyph, x0, ty, 21.0, c.on_primary);
        } else {
            ctx.state_layer(hb, r, &hit);
            ctx.icon_filled(glyph, x0, ty, 21.0, c.on_surface);
        }
        ctx.hit(hb, hit);
    }
    // Seek bar.
    let (pos, len) = media.as_ref().map(|m| (m.position.unwrap_or(0.0), m.length.unwrap_or(0.0))).unwrap_or((0.0, 0.0));
    let frac = if len > 0.0 { (pos / len).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let sy = p.t + ctx.px(188.0);
    let sl = mid.l + ctx.px(4.0);
    let sr = mid.r - ctx.px(4.0);
    let sx = sl + (sr - sl) * frac;
    gfx::fill_rrect(ctx.kit, Box2::new(sl, sy - ctx.px(3.0), sx, sy + ctx.px(3.0)), ctx.px(3.0), c.primary, 1.0);
    gfx::fill_rrect(ctx.kit, Box2::new(sx + ctx.px(6.0), sy - ctx.px(3.0), sr, sy + ctx.px(3.0)), ctx.px(3.0), c.secondary_container, 1.0);
    gfx::fill_rrect(ctx.kit, Box2::new(sx - ctx.px(2.0), sy - ctx.px(10.0), sx + ctx.px(2.0), sy + ctx.px(10.0)), ctx.px(2.0), c.primary, 1.0);
    let level = |ctx: &mut Ctx, b: Box2, l: Level| {
        let at = Box2::new(b.l + ctx.dx, b.t + ctx.dy, b.r + ctx.dx, b.b + ctx.dy);
        ctx.hit(b, Hit::Level(l, at));
    };
    if media.as_ref().is_some_and(|m| seek(m).is_some()) {
        level(ctx, Box2::new(sl, sy - ctx.px(12.0), sr, sy + ctx.px(12.0)), Level::Track);
    }
    ctx.text(&mmss(pos), Box2::new(sl, sy + ctx.px(14.0), sl + ctx.px(80.0), sy + ctx.px(36.0)), small, Align::Start, c.on_surface);
    ctx.text(&mmss(len), Box2::new(sr - ctx.px(80.0), sy + ctx.px(14.0), sr, sy + ctx.px(36.0)), small, Align::End, c.on_surface);
    // The player chip.
    let player = sys_link::player().unwrap_or_else(|| "No player".to_string());
    let cw = gfx::measure(ctx.kit, &player, small).0 + ctx.px(46.0);
    let cy0 = p.t + ctx.px(254.0);
    let chip = Box2::new(cx - cw / 2.0, cy0 - ctx.px(15.0), cx + cw / 2.0, cy0 + ctx.px(15.0));
    gfx::fill_rrect(ctx.kit, chip, chip.h() / 2.0, c.secondary_container, 1.0);
    gfx::fill_circle(ctx.kit, chip.l + ctx.px(17.0), cy0, ctx.px(7.0), 0x1ED760, 1.0);
    ctx.text(&player, Box2::new(chip.l + ctx.px(30.0), chip.t, chip.r - ctx.px(10.0), chip.b), small, Align::Start, c.on_secondary_container);
    // Right: the cat.
    bongo(ctx, p.l + ctx.px(745.0), p.t + ctx.px(160.0), 3.0, playing);
    // Under it, how loud it all is.
    if let Some((v, muted)) = crate::shell::bar_data::current().volume {
        let b = Box2::new(p.l + ctx.px(650.0), cy0 - ctx.px(15.0), p.l + ctx.px(680.0), cy0 + ctx.px(15.0));
        let hit = Hit::Panel(Ctl::Mute);
        ctx.state_layer(b, ctx.px(15.0), &hit);
        ctx.icon(if muted { "volume_off" } else { "volume_up" }, (b.l + b.r) / 2.0, cy0, 13.0, c.on_surface);
        ctx.hit(b, hit);
        let track = Box2::new(b.r + ctx.px(8.0), b.t, p.l + ctx.px(840.0), b.b);
        crate::shell::dress::slider(ctx.kit, &crate::shell::dress::now(), track, v as f32 / 100.0, !muted, ctx.s);
        level(ctx, track, Level::Volume);
    }
}

// ------------------------------------------------------------------------------ Performance

fn performance(ctx: &mut Ctx, p: Box2) {
    let c = ctx.c;
    let data = crate::shell::bar_data::current();
    let gpu = sys_link::gpu();
    let cpu_t = sys_link::cpu_temp();
    let mem = sys_link::memory_gib();
    let storage = sys_link::storage();
    let gauges: [(f32, f32, String, &str, Option<f32>, String, String); 3] = [
        (
            175.0,
            95.0,
            gpu.0.map(|t| format!("{t:.0}°C")).unwrap_or(NO_DATA.to_string()),
            "GPU temp",
            gpu.0.map(|t| t / 100.0),
            gpu.1.map(|u| format!("{u:.0}%")).unwrap_or(NO_DATA.to_string()),
            "Usage".to_string(),
        ),
        (
            440.0,
            118.0,
            cpu_t.map(|t| format!("{t:.0}°C")).unwrap_or(NO_DATA.to_string()),
            "CPU temp",
            cpu_t.map(|t| t / 100.0),
            data.cpu.map(|u| format!("{u:.0}%")).unwrap_or(NO_DATA.to_string()),
            "Usage".to_string(),
        ),
        (
            705.0,
            95.0,
            mem.map(|(u, _)| format!("{u:.1}GiB")).unwrap_or(NO_DATA.to_string()),
            "Memory",
            mem.map(|(u, t)| u / t.max(0.001)),
            storage.map(|(_, t)| format!("{t:.0}GiB")).unwrap_or(NO_DATA.to_string()),
            "Storage".to_string(),
        ),
    ];
    let usage = [gpu.1.map(|u| u / 100.0), data.cpu.map(|u| u / 100.0), storage.map(|(u, t)| (u / t.max(0.001)) as f32)];
    for (i, (x, r, big, label, value, side, side_label)) in gauges.iter().enumerate() {
        let cx = p.l + ctx.px(*x - 42.0);
        let cy = p.t + ctx.px(134.0);
        let r = ctx.px(*r);
        let stroke = ctx.px(if i == 1 { 11.0 } else { 9.0 });
        // The ring: open at the right, where the second reading is written.
        gfx::arc(ctx.kit, cx, cy, r, 30.0, 320.0, stroke, c.primary_container, 1.0);
        // The first reading (usage; memory on the third) from the upper left, clockwise.
        let first = if i == 2 { *value } else { usage[i] };
        if let Some(u) = first {
            gfx::arc(ctx.kit, cx, cy, r, 210.0, (140.0 * u.clamp(0.0, 1.0)).max(0.5), stroke, c.primary, 0.75);
        }
        // The second (temperature; storage on the third) along the bottom, counter-clockwise.
        let second = if i == 2 { usage[2] } else { *value };
        if let Some(v) = second {
            gfx::arc(ctx.kit, cx, cy, r, 150.0, -(200.0 * v.clamp(0.0, 1.0)).max(0.5), stroke, c.primary, 1.0);
        }
        let bf = ctx.font(Face::Sans, if i == 1 { 30.0 } else { 25.0 }, 400);
        ctx.text(big, Box2::new(cx - r, cy - ctx.px(42.0), cx + r, cy + ctx.px(8.0)), bf, Align::Center, c.on_surface);
        ctx.text(label, Box2::new(cx - r, cy + ctx.px(8.0), cx + r, cy + ctx.px(36.0)), ctx.font(Face::Sans, if i == 1 { 13.0 } else { 12.0 }, 400), Align::Center, c.on_surface_variant);
        let sx = cx + r * 0.98;
        ctx.text(side, Box2::new(sx - ctx.px(40.0), cy + ctx.px(10.0), sx + ctx.px(40.0), cy + ctx.px(32.0)), ctx.font(Face::Sans, 12.0, 400), Align::Center, c.on_surface);
        ctx.text(side_label, Box2::new(sx - ctx.px(40.0), cy + ctx.px(30.0), sx + ctx.px(40.0), cy + ctx.px(52.0)), ctx.font(Face::Sans, 10.5, 400), Align::Center, c.on_surface_variant);
    }
}

// ------------------------------------------------------------------------------ Workspaces

fn workspaces(ctx: &mut Ctx, st: &mut State, idx: usize, p: Box2) {
    let c = ctx.c;
    let monitor = st.mons[idx].id;
    let pills = st.snaps.iter().find(|s| s.monitor == monitor).map(|s| s.pills.clone()).unwrap_or_default();
    let n = st.settings.workspaces.clamp(1, 10);
    let active = pills.iter().position(|x| x.active).unwrap_or(0);
    let first = (active / n) * n;
    let g = ctx.px(12.0);
    let tw = (p.w() - g * (n as f32 - 1.0)) / n as f32;
    let th = tw * 9.0 / 16.0;
    let top = p.t + (p.h() - th - ctx.px(40.0)) / 2.0;
    for k in 0..n {
        let i = first + k;
        let b = Box2::new(p.l + (tw + g) * k as f32, top, p.l + (tw + g) * k as f32 + tw, top + th);
        let on = i == active;
        gfx::fill_rrect(ctx.kit, b, ctx.px(12.0), if on { c.primary_container } else { c.surface_container }, 1.0);
        if on {
            gfx::stroke_rrect(ctx.kit, b, ctx.px(12.0), ctx.px(2.0), c.primary, 1.0);
        }
        ctx.state_layer(b, ctx.px(12.0), &Hit::WorkspaceTile(i));
        // Its columns side by side across the tile, in order: a miniature of the strip.
        if let Some(pill) = pills.get(i) {
            let cols = pill.columns.len().max(1) as f32;
            let cw = (b.w() - ctx.px(16.0)) / cols;
            for (j, pip) in pill.columns.iter().enumerate() {
                let x0 = b.l + ctx.px(8.0) + cw * j as f32;
                let cb = Box2::new(x0 + ctx.px(2.0), b.t + ctx.px(10.0), x0 + cw - ctx.px(2.0), b.b - ctx.px(10.0));
                gfx::fill_rrect(ctx.kit, cb, ctx.px(8.0), if on { c.surface } else { c.surface_container_high }, 1.0);
                let (exe, window) = match pip {
                    crate::model::bar::Pip::Same { exe, window, .. } => (exe.clone(), *window),
                    crate::model::bar::Pip::Mixed { exes, window, .. } => (exes.first().cloned().flatten(), *window),
                };
                // The window itself, live, once the page stands still (a DWM thumbnail is
                // composed above the frame and cannot slide or fade with it); its program's
                // icon until then.
                if ctx.live {
                    let into = Box2::new(cb.l + ctx.dx, cb.t + ctx.dy, cb.r + ctx.dx, cb.b + ctx.dy);
                    crate::shell::frame::thumb::want(monitor, st.mons[idx].picture_hwnd(), window.0 as isize, into);
                } else {
                    crate::shell::widgets::program_icon(ctx.kit, ctx.s, exe.as_deref(), cb, c.on_surface);
                }
            }
        }
        let label = pills.get(i).map(|x| x.label.clone()).unwrap_or_else(|| (i + 1).to_string());
        ctx.text(&label, Box2::new(b.l, b.b + ctx.px(8.0), b.r, b.b + ctx.px(32.0)), ctx.font(Face::Rubik, 12.0, 500), Align::Center, if on { c.primary } else { c.on_surface_variant });
        ctx.hit(b, Hit::WorkspaceTile(i));
    }
}
