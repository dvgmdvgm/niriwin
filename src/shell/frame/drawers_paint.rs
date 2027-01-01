//! **The drawers' content** - sizes, painting and what their controls do - for all but the
//! dashboard ([`super::dash`]) and the launcher ([`super::launcher_ui`]): the session menu,
//! the OSD's sliders, the utilities, the bar's popouts and the notifications.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use crate::model::drawers::Kind;
use crate::model::frame::Box2;
use crate::model::shell_config::Side;
use crate::shell::frame::gfx::{self, Align, Face};
use crate::shell::frame::paint::{card, Ctx, Placed};
use crate::shell::frame::{dash, launcher_ui, notifs, sys_link, Button, Hit, Slider, State};

/// Every drawer's size now, in device pixels.
pub struct Sizes {
    pub dashboard: (f32, f32),
    pub launcher: (f32, f32),
    pub session: (f32, f32),
    pub osd: (f32, f32),
    pub utilities: (f32, f32),
    pub notifications: (f32, f32),
}

pub fn sizes(st: &mut State, idx: usize, s: f32, now: f64) -> Sizes {
    let dashboard = dash::size(&st.mons[idx], s, now);
    // Closed, it lists nothing: every program of the machine was ranked for each frame of the bands.
    let shown = &st.mons[idx].drawers.launcher.shown;
    let launcher = if shown.target() > 0.0 || shown.at(now) != 0.0 { launcher_ui::size(st, s) } else { launcher_ui::closed_size(s) };
    let m = &mut st.mons[idx];
    // The schedule panel goes with the OSD: hidden, it is closed for next time.
    if m.drawers.osd.shown.target() <= 0.0 {
        m.schedule_open = false;
    }
    let (schedule_open, noticed) = (m.schedule_open, crate::shell::frame::notice(m).is_some());
    let n = notifs::list();
    let nh = if n.is_empty() || !st.settings.notifications {
        0.0
    } else {
        let cards: f32 = n.iter().map(|x| if x.expanded { 108.0 } else { 54.0 }).sum::<f32>() + 6.0 * (n.len() as f32 - 1.0);
        (cards + 16.0) * s
    };
    Sizes {
        dashboard,
        launcher,
        session: (112.0 * s, 510.0 * s),
        // (A notice is a line: the sliders' column is too narrow for any.)
        osd: if noticed { (300.0 * s, 56.0 * s) } else { ((62.0 + if schedule_open { SCHEDULE_W } else { 0.0 }) * s, 386.0 * s) },
        utilities: (430.0 * s, 262.0 * s),
        notifications: (430.0 * s, nh),
    }
}

/// A tray menu's rows in the popout: an entry's height, a separator's, and how many fit.
const MENU_ROW: f32 = 30.0;
const MENU_SEP: f32 = 9.0;
// shortcut: the first 24 entries; a scrolling list when a program's menu is longer.
const MENU_ROWS: usize = 24;

/// How many thumbnails a group's panel shows.
// shortcut: the 6 most recent windows; a scrolling panel when a program has more.
const THUMBS: usize = 6;

/// A popout's size (logical px) for the item it shows.
pub fn popout_size(item: Option<u64>, side: Side) -> (f32, f32) {
    match item {
        Some(k) if k & crate::model::bar_widgets::GROUP_ITEM != 0 => {
            let key = k ^ crate::model::bar_widgets::GROUP_ITEM;
            let shown = crate::shell::task_windows::shown(key);
            let n = crate::shell::task_windows::group(key).1.len().min(THUMBS) as f32;
            let foot = FOOT + if shown.habits.is_empty() { 0.0 } else { HABITS };
            if !shown.pictures {
                (TOOLS_WIDE, 32.0 + NAMED - 6.0 + foot)
            } else if matches!(side, Side::Left | Side::Right) {
                (216.0, 16.0 + 158.0 * n + foot)
            } else {
                (16.0 + 240.0 * n, 200.0 + foot)
            }
        }
        Some(1) => (400.0, 320.0),
        Some(2) => (320.0, 108.0 + 34.0 * sys_link::networks().len().min(6) as f32),
        Some(3) => (300.0, 120.0 + 34.0 * sys_link::bt_devices().len().min(6) as f32),
        Some(4) => (250.0, 145.0),
        Some(6) => (320.0, 92.0 + 34.0 * curtain_items().len() as f32),
        Some(k) if k & 0x1000_0000 != 0 => {
            let menu = crate::shell::tray_menu::items(k ^ 0x1000_0000);
            let rows: f32 = menu.iter().take(MENU_ROWS).map(|i| if i.separator { MENU_SEP } else { MENU_ROW }).sum();
            (300.0, 70.0 + if rows > 0.0 { rows + 8.0 } else { 0.0 })
        }
        _ => (0.0, 0.0),
    }
}

pub fn paint(ctx: &mut Ctx, st: &mut State, idx: usize, p: &Placed) {
    match (p.kind, p.edge) {
        (Kind::Dashboard, _) => dash::paint(ctx, st, idx, p.rest),
        (Kind::Launcher, _) => launcher_ui::paint(ctx, st, p.rest),
        (Kind::Session, _) => session(ctx, st, p.rest),
        (Kind::Osd, _) => osd(ctx, p.rest, &st.mons[idx]),
        (Kind::Utilities, _) => utilities(ctx, p.rest),
        (Kind::Notifications, _) => notifications(ctx, p.rest),
        (Kind::Popout, _) => {
            if let Some(w) = st.mons[idx].widget.as_mut() {
                w.at = p.now;
            }
            popout(ctx, st, idx, p.rest)
        }
        _ => {}
    }
}

// ------------------------------------------------------------------------------ session

pub const SESSION: [(&str, &str); 4] = [("logout", "Sign out"), ("power_settings_new", "Shut down"), ("downloading", "Hibernate"), ("cached", "Restart")];

fn session(ctx: &mut Ctx, st: &State, r: Box2) {
    let c = ctx.c;
    let size = ctx.px(80.0);
    let gap = ctx.px(20.0);
    let x0 = r.l + (r.w() - size) / 2.0 - ctx.px(3.0);
    let mut y = r.t + ctx.px(15.0);
    let mut k = 0usize;
    for slot in 0..5 {
        let b = Box2::new(x0, y, x0 + size, y + size);
        if slot == 2 {
            // The picture between the buttons (caelestia's gif).
            match sys_link::avatar(&st.settings.avatar) {
                Some((w, h, px)) => gfx::image(ctx.kit, &format!("avatar@{}", px.as_ptr() as usize), w, h, &px, b, 1.0, Some(ctx.px(20.0))),
                None => ctx.icon("person", (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 34.0, c.on_surface_variant),
            }
        } else {
            let (glyph, _) = SESSION[k];
            let focused = st.session_selected == k;
            let hit = Hit::SessionButton(k);
            let hovered = ctx.hovered(&hit);
            let radius = ctx.px(if focused || hovered { 28.0 } else { 20.0 });
            let (fill, ink) = if focused { (c.secondary_container, c.on_secondary_container) } else { (c.surface_container, c.on_surface) };
            gfx::fill_rrect(ctx.kit, b, radius, fill, 1.0);
            ctx.state_layer(b, radius, &hit);
            ctx.icon(glyph, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 23.0, ink);
            ctx.hit(b, hit);
            k += 1;
        }
        y += size + gap;
    }
}

/// Do the session verb `k` (0 sign out, 1 shut down, 2 hibernate, 3 restart).
pub fn session_do(k: usize) {
    use crate::shell::sources::{power, PowerVerb};
    let verb = match k {
        0 => PowerVerb::SignOut,
        1 => PowerVerb::ShutDown,
        2 => PowerVerb::Hibernate,
        _ => PowerVerb::Restart,
    };
    crate::shell::frame::close_all();
    std::thread::spawn(move || {
        power(verb);
    });
}

// ------------------------------------------------------------------------------ OSD

/// A slider's value set by the hand, held until the system reports it back.
static HELD: Mutex<[Option<(f32, f64)>; 2]> = Mutex::new([None, None]);
/// The slider the hand is on (`usize::MAX`: none): it shows the hand's value however long
/// the hand rests.
static HAND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(usize::MAX);

pub fn hand_on(s: Option<Slider>) {
    HAND.store(s.map_or(usize::MAX, |s| s as usize), std::sync::atomic::Ordering::Relaxed);
}

/// The mute we just made, and when: the OSD's volume glyph shows it at once, before the
/// system reports it back.
static MUTE: Mutex<Option<(bool, f64)>> = Mutex::new(None);

/// The OSD's own mute event: `muted` is the new state.
pub fn mute_glyph(muted: bool) {
    *MUTE.lock().unwrap_or_else(|e| e.into_inner()) = Some((muted, crate::shell::frame::now_ms()));
}

pub fn slider_value(s: Slider) -> f32 {
    let i = s as usize;
    if let Some((v, at)) = HELD.lock().unwrap_or_else(|e| e.into_inner())[i] {
        if HAND.load(std::sync::atomic::Ordering::Relaxed) == i || crate::shell::frame::now_ms() - at < 1500.0 {
            return v;
        }
    }
    let d = crate::shell::bar_data::current();
    match s {
        Slider::Volume => d.volume.map(|(v, _)| v as f32 / 100.0).unwrap_or(0.0),
        Slider::Brightness => d.brightness.flatten().map(|v| v as f32 / 100.0).unwrap_or(0.0),
    }
}

/// What stands on a slider: the sun, or the speaker as loud as it is.
pub fn slider_glyph(s: Slider) -> &'static str {
    if s == Slider::Brightness {
        return "brightness_6";
    }
    let fresh = MUTE.lock().unwrap_or_else(|e| e.into_inner()).filter(|(_, at)| crate::shell::frame::now_ms() - at < 1500.0);
    let muted = fresh.map_or_else(|| crate::shell::bar_data::current().volume.is_some_and(|(_, m)| m), |(m, _)| m);
    match slider_value(s) {
        v if muted || v <= 0.0 => "volume_off",
        v if v < 0.5 => "volume_down",
        _ => "volume_up",
    }
}

pub fn set_slider(s: Slider, v: f32) {
    let v = v.clamp(0.0, 1.0);
    HELD.lock().unwrap_or_else(|e| e.into_inner())[s as usize] = Some((v, crate::shell::frame::now_ms()));
    match s {
        Slider::Volume => crate::shell::osd_hook::set_volume(v),
        Slider::Brightness => crate::shell::bar_data::command(crate::shell::bar_data::Command::Brightness((v * 100.0).round() as u32)),
    }
    crate::shell::frame::repaint_all();
}

fn osd(ctx: &mut Ctx, r: Box2, m: &crate::shell::frame::Mon) {
    let (c, open) = (ctx.c, m.schedule_open);
    if let Some((glyph, line)) = crate::shell::frame::notice(m) {
        ctx.icon(glyph, r.l + ctx.px(28.0), (r.t + r.b) / 2.0, 14.0, c.on_surface);
        ctx.text(&line, Box2::new(r.l + ctx.px(52.0), r.t, r.r - ctx.px(14.0), r.b), ctx.font(Face::Sans, 11.5, 400), Align::Start, c.on_surface);
        return;
    }
    let w = ctx.px(30.0);
    let h = ctx.px(150.0);
    let x0 = r.l + ctx.px(16.0) - ctx.px(1.0);
    for (i, s) in [Slider::Volume, Slider::Brightness].iter().enumerate() {
        let t = r.t + ctx.px(15.0) + i as f32 * (h + ctx.px(12.0));
        let b = Box2::new(x0, t, x0 + w, t + h);
        let v = slider_value(*s);
        // Track, then the fill rising from the bottom, then the handle with its glyph.
        gfx::fill_rrect(ctx.kit, b, w / 2.0, c.surface_container_highest, 1.0);
        let fill_top = b.b - (b.h() - w) * v - w;
        gfx::fill_rrect(ctx.kit, Box2::new(b.l, fill_top, b.r, b.b), w / 2.0, c.secondary, 1.0);
        let hc = fill_top + w / 2.0;
        gfx::fill_circle(ctx.kit, (b.l + b.r) / 2.0, hc, w / 2.0, c.inverse_surface, 1.0);
        ctx.icon(slider_glyph(*s), (b.l + b.r) / 2.0, hc, 10.0, c.inverse_on_surface);
        ctx.hit(b, Hit::Slider(*s, Box2::new(b.l + ctx.dx, b.t + ctx.dy, b.r + ctx.dx, b.b + ctx.dy)));
    }
    // Under the brightness slider: the schedule, opened beside the sliders.
    let t = r.t + ctx.px(15.0) + 2.0 * (h + ctx.px(12.0));
    let b = Box2::new(x0, t, x0 + w, t + w);
    let hit = Hit::BrightnessSchedule;
    gfx::fill_circle(ctx.kit, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, w / 2.0, if open { c.secondary } else { c.surface_container_highest }, 1.0);
    ctx.state_layer(b, w / 2.0, &hit);
    ctx.icon("schedule", (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 11.0, if open { c.on_secondary } else { c.on_surface_variant });
    ctx.hit(b, hit);
    if open {
        schedule(ctx, Box2::new(r.l + ctx.px(62.0), r.t, r.r, r.b));
    }
}

/// How wide the brightness schedule beside the OSD's sliders is.
const SCHEDULE_W: f32 = 290.0;

/// The brightness schedule: the "Automatic" switch, then a slider per period of the day.
pub fn schedule(ctx: &mut Ctx, r: Box2) {
    use crate::model::brightness as b;
    use crate::shell::frame::panels::Level;
    let c = ctx.c;
    let (percents, auto) = crate::shell::brightness::schedule();
    let inner = Box2::new(r.l + ctx.px(8.0), r.t + ctx.px(15.0), r.r - ctx.px(16.0), r.b - ctx.px(15.0));
    let f = ctx.font(Face::Sans, 11.5, 400);
    let head = Box2::new(inner.l, inner.t, inner.r, inner.t + ctx.px(32.0));
    ctx.text("Auto brightness", Box2::new(head.l, head.t, head.r - ctx.px(60.0), head.b), ctx.font(Face::Sans, 12.0, 500), Align::Start, c.on_surface);
    let sw = Box2::new(head.r - ctx.px(52.0), head.t + ctx.px(2.0), head.r, head.b - ctx.px(2.0));
    switch(ctx, sw, auto);
    ctx.state_layer(sw, sw.h() / 2.0, &Hit::BrightnessAuto);
    ctx.hit(sw, Hit::BrightnessAuto);
    let row_h = ctx.px(50.0);
    for (i, p) in percents.iter().enumerate() {
        let top = head.b + ctx.px(8.0) + row_h * i as f32;
        let words = Box2::new(inner.l, top, inner.r, top + ctx.px(20.0));
        ctx.text(&b::label(i), Box2::new(words.l, words.t, words.r - ctx.px(44.0), words.b), f, Align::Start, if auto { c.on_surface } else { c.on_surface_variant });
        ctx.text(&format!("{p}%"), Box2::new(words.r - ctx.px(44.0), words.t, words.r, words.b), f, Align::End, c.on_surface_variant);
        // The track, its fill, and the handle at the percent.
        let track = Box2::new(inner.l, top + ctx.px(24.0), inner.r, top + ctx.px(36.0));
        let v = *p as f32 / 100.0;
        gfx::fill_rrect(ctx.kit, track, track.h() / 2.0, c.surface_container_highest, 1.0);
        let x = track.l + (track.w() - track.h()) * v + track.h() / 2.0;
        gfx::fill_rrect(ctx.kit, Box2::new(track.l, track.t, x + track.h() / 2.0, track.b), track.h() / 2.0, if auto { c.secondary } else { c.outline }, 1.0);
        gfx::fill_circle(ctx.kit, x, (track.t + track.b) / 2.0, ctx.px(8.0), c.inverse_surface, 1.0);
        let grab = Box2::new(track.l, track.t - ctx.px(6.0), track.r, track.b + ctx.px(6.0));
        ctx.hit(grab, Hit::Level(Level::Period(i as u8), Box2::new(track.l + ctx.dx, track.t + ctx.dy, track.r + ctx.dx, track.b + ctx.dy)));
    }
}

// ------------------------------------------------------------------------------ utilities

const TOGGLES: [(&str, &str); 6] =
    [("wifi", "Wi-Fi"), ("bluetooth", "Bluetooth"), ("mic", "Microphone"), ("settings", "Settings"), ("gamepad", "Game mode"), ("notifications_off", "Do not disturb")];

fn utilities(ctx: &mut Ctx, r: Box2) {
    let c = ctx.c;
    let pad = ctx.px(16.0);
    let inner = Box2::new(r.l + pad, r.t + pad, r.r - ctx.px(6.0), r.b - ctx.px(6.0));
    // Keep awake.
    let ka = Box2::new(inner.l, inner.t, inner.r, inner.t + ctx.px(88.0));
    card(ctx, ka, ctx.px(16.0));
    let since = sys_link::keep_awake_since();
    let on = since.is_some();
    let icx = ka.l + ctx.px(40.0);
    let icy = (ka.t + ka.b) / 2.0;
    gfx::fill_circle(ctx.kit, icx, icy, ctx.px(22.0), if on { c.secondary } else { c.surface_container_highest }, 1.0);
    ctx.icon("coffee", icx, icy, 16.0, if on { c.on_secondary } else { c.on_surface_variant });
    ctx.text("Keep awake", Box2::new(ka.l + ctx.px(76.0), ka.t + ctx.px(18.0), ka.r - ctx.px(80.0), ka.t + ctx.px(44.0)), ctx.font(Face::Sans, 12.0, 500), Align::Start, c.on_surface);
    let sub = if on { "Preventing sleep mode" } else { "Normal power management" };
    ctx.text(sub, Box2::new(ka.l + ctx.px(76.0), ka.t + ctx.px(44.0), ka.r - ctx.px(80.0), ka.t + ctx.px(68.0)), ctx.font(Face::Sans, 10.5, 400), Align::Start, c.on_surface_variant);
    let sw = Box2::new(ka.r - ctx.px(70.0), icy - ctx.px(16.0), ka.r - ctx.px(18.0), icy + ctx.px(16.0));
    switch(ctx, sw, on);
    ctx.hit(ka, Hit::KeepAwake);
    // Quick toggles.
    let qt = Box2::new(inner.l, ka.b + ctx.px(12.0), inner.r, inner.b);
    card(ctx, qt, ctx.px(16.0));
    ctx.text("Quick toggles", Box2::new(qt.l + pad, qt.t + ctx.px(12.0), qt.r, qt.t + ctx.px(38.0)), ctx.font(Face::Sans, 12.0, 500), Align::Start, c.on_surface);
    let d = crate::shell::bar_data::current();
    let states = [d.wifi.flatten().unwrap_or(false), d.bluetooth.flatten().unwrap_or(false), d.mic.is_some_and(|(_, m)| !m), false, d.game_mode.unwrap_or(false), d.dnd.unwrap_or(false)];
    let n = TOGGLES.len() as f32;
    let bw = (qt.w() - 2.0 * pad - ctx.px(8.0) * (n - 1.0)) / n;
    let bh = ctx.px(52.0);
    for (i, (glyph, _)) in TOGGLES.iter().enumerate() {
        let x0 = qt.l + pad + (bw + ctx.px(8.0)) * i as f32;
        let b = Box2::new(x0, qt.b - pad - bh, x0 + bw, qt.b - pad);
        let on = states[i];
        let hit = Hit::Toggle(i);
        let radius = if on { ctx.px(16.0) } else { bh / 2.0 };
        gfx::fill_rrect(ctx.kit, b, radius, if on { c.primary } else { c.surface_container_highest }, 1.0);
        ctx.state_layer(b, radius, &hit);
        ctx.icon(glyph, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 15.0, if on { c.on_primary } else { c.on_surface_variant });
        ctx.hit(b, hit);
    }
}

/// An M3 switch: track and thumb.
fn switch(ctx: &Ctx, b: Box2, on: bool) {
    let c = ctx.c;
    if on {
        gfx::fill_rrect(ctx.kit, b, b.h() / 2.0, c.primary, 1.0);
        gfx::fill_circle(ctx.kit, b.r - b.h() / 2.0, (b.t + b.b) / 2.0, b.h() / 2.0 - ctx.px(4.0), c.on_primary, 1.0);
    } else {
        gfx::fill_rrect(ctx.kit, b, b.h() / 2.0, c.surface_container_highest, 1.0);
        gfx::stroke_rrect(ctx.kit, b, b.h() / 2.0, ctx.px(2.0), c.outline, 1.0);
        gfx::fill_circle(ctx.kit, b.l + b.h() / 2.0, (b.t + b.b) / 2.0, b.h() / 2.0 - ctx.px(8.0), c.outline, 1.0);
    }
}

// ------------------------------------------------------------------------------ popouts

/// The power mode's glyph, for the status pill on a machine without a battery.
pub fn power_mode_icon() -> &'static str {
    match sys_link::power_mode() {
        Some(0) => "energy_savings_leaf",
        Some(2) => "rocket_launch",
        _ => "balance",
    }
}

fn popout(ctx: &mut Ctx, st: &State, idx: usize, r: Box2) {
    let c = ctx.c;
    let pad = ctx.px(16.0);
    let inner = Box2::new(r.l + pad, r.t + pad, r.r - pad, r.b - pad);
    let f = ctx.font(Face::Sans, 12.0, 400);
    let small = ctx.font(Face::Sans, 10.5, 400);
    let k26 = ctx.px(26.0);
    let line = |i: f32| Box2::new(inner.l, inner.t + k26 * i, inner.r, inner.t + k26 * (i + 1.0));
    match st.mons[idx].drawers.popout_item {
        Some(1) => {
            // The focused window: its title, its program, a live picture of it.
            let title = if st.focus_title.is_empty() { "Desktop".to_string() } else { st.focus_title.clone() };
            ctx.text(&title, line(0.0), f, Align::Start, c.on_surface);
            ctx.text(&crate::shell::frame::focus_program(st.focus_hwnd), line(0.9), small, Align::Start, c.outline);
            let pv = Box2::new(inner.l, inner.t + ctx.px(56.0), inner.r, inner.b);
            gfx::fill_rrect(ctx.kit, pv, ctx.px(12.0), c.surface_container, 1.0);
            crate::shell::frame::thumb::want(st.mons[idx].id, st.mons[idx].picture_hwnd(), st.focus_hwnd, Box2::new(pv.l + ctx.dx, pv.t + ctx.dy, pv.r + ctx.dx, pv.b + ctx.dy));
        }
        Some(2) => {
            let d = crate::shell::bar_data::current();
            let on = d.wifi.flatten().unwrap_or(false);
            ctx.text("Wireless", line(0.0), ctx.font(Face::Sans, 12.0, 500), Align::Start, c.on_surface);
            let sw = Box2::new(inner.r - ctx.px(52.0), inner.t, inner.r, inner.t + ctx.px(28.0));
            switch(ctx, sw, on);
            ctx.hit(sw, Hit::WifiToggle);
            let nets = sys_link::networks();
            let name = d.network.flatten();
            let head = match (&name, nets.len()) {
                (Some(n), _) => format!("Connected to {n}"),
                (None, k) if k > 0 && crate::shell::sysinfo::current().wifi_hidden => format!("{k} networks saved"),
                (None, 0) => "No networks available".to_string(),
                (None, k) => format!("{k} networks available"),
            };
            ctx.text(&head, line(1.3), small, Align::Start, c.on_surface_variant);
            for (i, n) in nets.iter().take(6).enumerate() {
                let b = Box2::new(inner.l, inner.t + ctx.px(68.0 + 34.0 * i as f32), inner.r, inner.t + ctx.px(98.0 + 34.0 * i as f32));
                ctx.icon(sys_link::wifi_glyph(n), b.l + ctx.px(10.0), (b.t + b.b) / 2.0, 12.0, if n.connected { ctx.accent_ink() } else { c.on_surface });
                ctx.text(&n.ssid, Box2::new(b.l + ctx.px(28.0), b.t, b.r - ctx.px(40.0), b.b), f, Align::Start, if n.connected { ctx.accent_ink() } else { c.on_surface });
                ctx.state_layer(b, ctx.px(15.0), &Hit::WifiNetwork(i));
                ctx.hit(b, Hit::WifiNetwork(i));
                if n.secured {
                    ctx.icon("lock", b.r - ctx.px(10.0), (b.t + b.b) / 2.0, 10.0, c.on_surface_variant);
                }
            }
        }
        Some(3) => {
            let d = crate::shell::bar_data::current();
            let on = d.bluetooth.flatten().unwrap_or(false);
            ctx.text("Bluetooth", line(0.0), ctx.font(Face::Sans, 12.0, 500), Align::Start, c.on_surface);
            let sw = Box2::new(inner.r - ctx.px(52.0), inner.t, inner.r, inner.t + ctx.px(28.0));
            switch(ctx, sw, on);
            ctx.hit(sw, Hit::BluetoothToggle);
            let devs = sys_link::bt_devices();
            let connected = devs.iter().filter(|d| d.connected).count();
            ctx.text(&format!("{} devices paired ({connected} connected)", devs.len()), line(1.3), small, Align::Start, c.on_surface_variant);
            for (i, dv) in devs.iter().take(6).enumerate() {
                let b = Box2::new(inner.l, inner.t + ctx.px(68.0 + 34.0 * i as f32), inner.r, inner.t + ctx.px(98.0 + 34.0 * i as f32));
                ctx.icon("bluetooth", b.l + ctx.px(10.0), (b.t + b.b) / 2.0, 12.0, if dv.connected { ctx.accent_ink() } else { c.on_surface });
                ctx.text(&dv.name, Box2::new(b.l + ctx.px(28.0), b.t, b.r, b.b), f, Align::Start, c.on_surface);
                ctx.state_layer(b, ctx.px(15.0), &Hit::BtDevice(i));
                ctx.hit(b, Hit::BtDevice(i));
            }
            let ob = Box2::new(inner.r - ctx.px(110.0), inner.b - ctx.px(26.0), inner.r, inner.b);
            ctx.state_layer(ob, ctx.px(13.0), &Hit::OpenSettings("ms-settings:bluetooth"));
            ctx.text("Open settings", ob, small, Align::End, ctx.accent_ink());
            ctx.hit(ob, Hit::OpenSettings("ms-settings:bluetooth"));
        }
        Some(4) => {
            let batt = sys_link::battery();
            let first = match batt {
                Some(Some(b)) if b.charging && b.percent >= 100 => "Fully charged!".to_string(),
                Some(Some(b)) => format!("Remaining: {}%", b.percent),
                Some(None) => "No battery detected".to_string(),
                None => "Battery: no data".to_string(),
            };
            ctx.text(&first, line(0.0), f, Align::Start, c.on_surface);
            let mode = sys_link::power_mode();
            let name = match mode {
                Some(0) => "Power saver",
                Some(2) => "Performance",
                Some(_) => "Balanced",
                None => "unknown",
            };
            ctx.text(&format!("Power profile: {name}"), line(1.25), f, Align::Start, c.on_surface);
            // The segmented control: three glyphs, the chosen one in a primary circle.
            let seg = Box2::new(inner.l, inner.b - ctx.px(40.0), inner.l + ctx.px(196.0), inner.b);
            gfx::fill_rrect(ctx.kit, seg, seg.h() / 2.0, c.surface_container, 1.0);
            for (i, glyph) in ["energy_savings_leaf", "balance", "rocket_launch"].iter().enumerate() {
                let cx = seg.l + seg.w() * (i as f32 * 2.0 + 1.0) / 6.0;
                let cy = (seg.t + seg.b) / 2.0;
                let chosen = mode == Some(i as u8);
                if chosen {
                    gfx::fill_circle(ctx.kit, cx, cy, ctx.px(19.0), c.primary, 1.0);
                }
                let hit = Hit::PowerMode(i as u8);
                ctx.icon(glyph, cx, cy, 13.0, if chosen { c.on_primary } else { c.on_surface_variant });
                ctx.hit(Box2::new(cx - ctx.px(22.0), seg.t, cx + ctx.px(22.0), seg.b), hit);
            }
        }
        Some(6) => curtain(ctx, st, inner),
        Some(k) if k & crate::model::bar_widgets::GROUP_ITEM != 0 => {
            thumbnails(ctx, st, idx, inner, k ^ crate::model::bar_widgets::GROUP_ITEM);
        }
        Some(k) if k & 0x1000_0000 != 0 => {
            let key = k ^ 0x1000_0000;
            if let Some((tip, app)) = crate::shell::frame::tray_link::tip(key) {
                let first = tip.lines().next().unwrap_or("").to_string();
                ctx.text(if first.is_empty() { &app } else { &first }, line(0.0), f, Align::Start, c.on_surface);
                ctx.text(&app, line(0.9), small, Align::Start, c.outline);
            }
            // The program's own menu, as rows of the popout.
            let mut y = inner.t + ctx.px(46.0);
            for (i, item) in crate::shell::tray_menu::items(key).iter().take(MENU_ROWS).enumerate() {
                if item.separator {
                    let my = y + ctx.px(MENU_SEP / 2.0);
                    gfx::fill_rrect(ctx.kit, Box2::new(inner.l, my, inner.r, my + ctx.px(1.0)), 0.0, c.outline_variant, 1.0);
                    y += ctx.px(MENU_SEP);
                    continue;
                }
                let b = Box2::new(inner.l - ctx.px(6.0), y, inner.r + ctx.px(6.0), y + ctx.px(MENU_ROW - 2.0));
                let cy = (b.t + b.b) / 2.0;
                let ink = if item.enabled { c.on_surface } else { c.outline };
                if item.checked {
                    ctx.icon("check", b.l + ctx.px(14.0), cy, 11.0, ctx.accent_ink());
                }
                ctx.text(&item.text, Box2::new(b.l + ctx.px(30.0), b.t, b.r - ctx.px(24.0), b.b), f, Align::Start, ink);
                if item.submenu {
                    ctx.icon("chevron_right", b.r - ctx.px(12.0), cy, 11.0, c.on_surface_variant);
                }
                if item.enabled {
                    let hit = Hit::TrayMenu(key, i);
                    ctx.state_layer(b, ctx.px(10.0), &hit);
                    ctx.hit(b, hit);
                }
                y += ctx.px(MENU_ROW);
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------------------ a task group's panel

/// The line under a group's windows, logical px: its sound, and what can be done with the program.
const FOOT: f32 = 34.0;
/// The line of its habits under that; a panel of the tools alone: its width, and the program's name over them.
const HABITS: f32 = 32.0;
const TOOLS_WIDE: f32 = 264.0;
const NAMED: f32 = 34.0;

/// The accepted canvas's panel: a row (a column on a vertical edge) of cells, each the window's
/// icon and title over its live picture (a minimized one: its icon, veiled), the hovered one lit.
fn thumbnails(ctx: &mut Ctx, st: &State, idx: usize, inner: Box2, key: u64) {
    let c = ctx.c;
    let (exe, windows) = crate::shell::task_windows::group(key);
    let shown = crate::shell::task_windows::shown(key);
    if !shown.pictures {
        let icon = Box2::new(inner.l, inner.t, inner.l + ctx.px(26.0), inner.t + ctx.px(26.0));
        crate::shell::widgets::program_icon(ctx.kit, ctx.s * 26.0 / 19.0, exe.as_deref(), icon, c.on_surface_variant);
        let name = exe.as_deref().map(crate::model::procs::titled).or(windows.first().map(|w| w.title.clone())).unwrap_or_default();
        ctx.text(&name, Box2::new(icon.r + ctx.px(8.0), icon.t, inner.r, icon.b), ctx.font(Face::Sans, 12.5, 600), Align::Start, c.on_surface);
        let below = inner.t + ctx.px(NAMED);
        return foot(ctx, st, idx, Box2::new(inner.l, below, inner.r, below + ctx.px(28.0)), key, exe.as_deref(), windows.len());
    }
    let vertical = st.mons[idx].widget.as_ref().is_some_and(|w| matches!(w.side, Side::Left | Side::Right));
    let (cw, ch) = if vertical { (192.0, 150.0) } else { (232.0, 176.0) };
    let (shot_w, shot_h) = if vertical { (180.0, 112.0) } else { (220.0, 138.0) };
    let font = ctx.font(Face::Sans, 11.0, 400);
    let (cw, ch, gap) = (ctx.px(cw), ctx.px(ch), ctx.px(8.0));
    for (i, w) in windows.iter().take(THUMBS).enumerate() {
        let (l, t) = if vertical { (inner.l - ctx.px(4.0), inner.t - ctx.px(4.0) + (ch + gap) * i as f32) } else { (inner.l - ctx.px(4.0) + (cw + gap) * i as f32, inner.t - ctx.px(4.0)) };
        let cell = Box2::new(l, t, l + cw, t + ch);
        let hit = Hit::Thumb(key, i);
        ctx.state_layer(cell, ctx.px(8.0), &hit);
        let pad = ctx.px(6.0);
        let row = Box2::new(cell.l + pad, cell.t + pad, cell.r - pad, cell.t + pad + ctx.px(20.0));
        let icon = Box2::new(row.l, row.t + ctx.px(2.0), row.l + ctx.px(16.0), row.t + ctx.px(18.0));
        crate::shell::widgets::program_icon(ctx.kit, ctx.s * 16.0 / 19.0, exe.as_deref(), icon, c.on_surface_variant);
        let ink = if ctx.hovered(&hit) { c.on_surface } else { c.on_surface_variant };
        let close = Hit::ThumbClose(key, i);
        let cross = Box2::new(row.r - ctx.px(20.0), row.t, row.r, row.b);
        let near = ctx.hovered(&hit) || ctx.hovered(&close);
        ctx.text(&w.title, Box2::new(row.l + ctx.px(24.0), row.t, if near { cross.l - ctx.px(4.0) } else { row.r }, row.b), font, Align::Start, ink);
        let shot = Box2::new(cell.l + pad, row.b + pad, cell.l + pad + ctx.px(shot_w), row.b + pad + ctx.px(shot_h));
        gfx::fill_rrect(ctx.kit, shot, ctx.px(6.0), c.surface_container, 1.0);
        if w.minimized {
            let (mx, my) = ((shot.l + shot.r) / 2.0, (shot.t + shot.b) / 2.0);
            let mid = Box2::new(mx - ctx.px(20.0), my - ctx.px(20.0), mx + ctx.px(20.0), my + ctx.px(20.0));
            crate::shell::widgets::program_icon(ctx.kit, ctx.s * 40.0 / 19.0, exe.as_deref(), mid, c.outline);
        } else {
            let source = crate::shell::win::hwnd_of(w.id).0 as isize;
            crate::shell::frame::thumb::want(st.mons[idx].id, st.mons[idx].picture_hwnd(), source, Box2::new(shot.l + ctx.dx, shot.t + ctx.dy, shot.r + ctx.dx, shot.b + ctx.dy));
        }
        ctx.hit(cell, hit);
        // The cross answers over its window, and is drawn where the pointer can want it.
        ctx.hit(cross, close.clone());
        if near {
            if ctx.hovered(&close) {
                gfx::fill_rrect(ctx.kit, cross, ctx.px(5.0), c.error, 1.0);
            }
            ctx.icon("close", (cross.l + cross.r) / 2.0, (cross.t + cross.b) / 2.0, 10.0, if ctx.hovered(&close) { c.on_error } else { c.on_surface_variant });
        }
    }
    let n = windows.len().min(THUMBS) as f32;
    let below = if vertical { inner.t - ctx.px(4.0) + (ch + gap) * n } else { inner.t - ctx.px(4.0) + ch + ctx.px(6.0) };
    foot(ctx, st, idx, Box2::new(inner.l, below, inner.r, below + ctx.px(28.0)), key, exe.as_deref(), windows.len());
}

/// The line under them: how loud the program is where it has a sound, then another window of it, its pin, and
/// all of it closed.
fn foot(ctx: &mut Ctx, st: &State, idx: usize, row: Box2, key: u64, exe: Option<&str>, windows: usize) {
    let c = ctx.c;
    let Some(exe) = exe else { return };
    let pinned = st.mons[idx].widget.as_ref().and_then(|w| st.settings.shell.edge(w.side).widgets.get(w.index)).is_some_and(|w| w.pinned.iter().any(|p| p.eq_ignore_ascii_case(exe)));
    let side = row.h();
    let mut x = row.r;
    let mut buttons = vec![(Hit::GroupPin(key), "keep", pinned), (Hit::GroupNew(key), "add", false)];
    if windows > 1 {
        buttons.insert(0, (Hit::GroupClose(key), "close", false));
    }
    for (hit, glyph, on) in buttons {
        let b = Box2::new(x - side, row.t, x, row.b);
        if on {
            gfx::fill_rrect(ctx.kit, b, ctx.px(8.0), c.primary, 0.22);
        }
        ctx.state_layer(b, ctx.px(8.0), &hit);
        ctx.icon(glyph, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 11.0, if on { ctx.accent_ink() } else { c.on_surface_variant });
        ctx.hit(b, hit);
        x -= side + ctx.px(2.0);
    }
    let shown = crate::shell::task_windows::shown(key);
    habits(ctx, Box2::new(row.l, row.b + ctx.px(4.0), row.r, row.b + ctx.px(HABITS)), key, exe, &shown.habits);
    if !shown.volume {
        return;
    }
    let Some(v) = crate::shell::bar_data::current().voices.into_iter().find(|v| v.is(exe)) else { return };
    let hit = Hit::GroupMute(key);
    let b = Box2::new(row.l, row.t, row.l + side, row.b);
    ctx.state_layer(b, ctx.px(8.0), &hit);
    ctx.icon(if v.muted { "volume_off" } else { "volume_up" }, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 11.0, if v.muted { c.outline } else { c.on_surface });
    ctx.hit(b, hit);
    let track = Box2::new(b.r + ctx.px(8.0), row.t, x - ctx.px(6.0), row.b);
    if track.w() > ctx.px(30.0) {
        crate::shell::dress::slider(ctx.kit, &crate::shell::dress::now(), track, v.level as f32 / 100.0, !v.muted, ctx.s);
        let at = Box2::new(track.l + ctx.dx, track.t + ctx.dy, track.r + ctx.dx, track.b + ctx.dy);
        ctx.hit(track, Hit::Level(crate::shell::frame::panels::Level::Voice(key), at));
    }
}

/// How the program is held: a button to a habit, and in words the one that is pointed at.
fn habits(ctx: &mut Ctx, row: Box2, key: u64, exe: &str, tools: &[crate::model::tasks::Tool]) {
    let c = ctx.c;
    let side = row.h();
    let mut x = row.l;
    // In words: the one pointed at, else those that are on.
    let mut said = String::new();
    let mut held: Vec<&str> = Vec::new();
    for t in tools {
        let Some(h) = t.habit() else { continue };
        let on = crate::shell::automation::holds(exe, h);
        let hit = Hit::GroupHold(key, h);
        let b = Box2::new(x, row.t, x + side, row.b);
        if on {
            gfx::fill_rrect(ctx.kit, b, ctx.px(8.0), c.primary, 1.0);
            held.push(t.title());
        }
        ctx.state_layer(b, ctx.px(8.0), &hit);
        ctx.icon(t.icon(), (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 11.0, if on { c.on_primary } else { c.on_surface_variant });
        if ctx.hovered(&hit) {
            said = format!("{}: {}", t.title(), if on { "on" } else { "off" });
        }
        ctx.hit(b, hit);
        x += side + ctx.px(4.0);
    }
    if said.is_empty() {
        said = held.join(", ");
    }
    ctx.text(&said, Box2::new(x + ctx.px(4.0), row.t, row.r, row.b), ctx.font(Face::Sans, 10.0, 400), Align::Start, c.on_surface_variant);
}

// ------------------------------------------------------------------------------ the tray's curtain

/// The curtain's rows: every icon the tray holds.
// shortcut: at most 28 rows (the most a 1080-tall frame holds), the rest cut off; a
// scrolling list when a tray holds more.
fn curtain_items() -> Vec<crate::shell::frame::tray_link::TrayItem> {
    let mut items = crate::shell::frame::tray_link::items();
    items.truncate(28);
    items
}

/// The mode switch (all / pinned / chosen), then a row per icon: its picture (clicked and
/// hovered as in the bar), its tooltip and program, and the program's pin and hide toggles.
fn curtain(ctx: &mut Ctx, st: &State, inner: Box2) {
    use crate::model::tray_place::{listed, MODES};
    let c = ctx.c;
    let tray = &st.settings.tray;
    let seg = Box2::new(inner.l, inner.t, inner.r, inner.t + ctx.px(36.0));
    gfx::fill_rrect(ctx.kit, seg, seg.h() / 2.0, c.surface_container, 1.0);
    let w = seg.w() / MODES.len() as f32;
    for (i, word) in MODES.iter().enumerate() {
        let b = Box2::new(seg.l + w * i as f32, seg.t, seg.l + w * (i + 1) as f32, seg.b);
        let chosen = tray.mode.word() == *word;
        let hit = Hit::TrayMode(i);
        if chosen {
            gfx::fill_rrect(ctx.kit, b.grow(-ctx.px(3.0)), (b.h() - ctx.px(6.0)) / 2.0, c.primary, 1.0);
        } else {
            ctx.state_layer(b.grow(-ctx.px(3.0)), b.h() / 2.0, &hit);
        }
        let label = format!("{}{}", word[..1].to_uppercase(), &word[1..]);
        ctx.text(&label, b, ctx.font(Face::Sans, 11.0, 500), Align::Center, if chosen { c.on_primary } else { c.on_surface_variant });
        ctx.hit(b, hit);
    }
    let f = ctx.font(Face::Sans, 11.5, 400);
    let small = ctx.font(Face::Sans, 10.0, 400);
    let items = curtain_items();
    let pitch = ctx.px(34.0);
    PITCH.store(pitch.to_bits(), Ordering::Relaxed);
    // A row being dragged follows the pointer; the rows it passes step aside.
    let drag = *TRAY_DRAG.lock().unwrap_or_else(|e| e.into_inner());
    let dragged = drag.and_then(|(k, dy)| items.iter().position(|i| i.key == k).map(|from| (from, drop_at(from, dy, items.len()), dy)));
    for (i, item) in items.iter().enumerate() {
        let slot = match dragged {
            Some((from, _, dy)) if from == i => i as f32 + dy / pitch,
            Some((from, to, _)) if from < i && i <= to => i as f32 - 1.0,
            Some((from, to, _)) if to <= i && i < from => i as f32 + 1.0,
            _ => i as f32,
        };
        let t = seg.b + ctx.px(12.0) + pitch * slot;
        let row = Box2::new(inner.l, t, inner.r, t + ctx.px(30.0));
        if dragged.is_some_and(|(from, ..)| from == i) {
            gfx::fill_rrect(ctx.kit, row, ctx.px(15.0), c.surface_container_highest, 1.0);
        }
        let cy = (row.t + row.b) / 2.0;
        // The picture and the words: the icon itself, as in the bar.
        let face = Box2::new(row.l, row.t, row.r - ctx.px(72.0), row.b);
        let hit = Hit::CurtainIcon(item.key);
        ctx.state_layer(face, ctx.px(15.0), &hit);
        let size = ctx.px(18.0);
        let d = Box2::new(row.l + ctx.px(6.0), cy - size / 2.0, row.l + ctx.px(6.0) + size, cy + size / 2.0);
        match &item.bgra {
            Some(p) => crate::shell::widgets::tray_picture(ctx.kit, item.key, p, d, c.surface, c.on_surface),
            None => ctx.icon("apps", (d.l + d.r) / 2.0, cy, 12.0, c.secondary),
        }
        let first = item.tip.lines().next().unwrap_or("").trim();
        let words = Box2::new(d.r + ctx.px(10.0), row.t, face.r - ctx.px(4.0), row.b);
        let program = item.program.trim_end_matches(".exe");
        ctx.text(if first.is_empty() { program } else { first }, Box2::new(words.l, words.t, words.r, cy + ctx.px(2.0)), f, Align::Start, c.on_surface);
        ctx.text(program, Box2::new(words.l, cy, words.r, words.b), small, Align::Start, c.outline);
        ctx.hit(face, hit);
        // The icon's own two toggles: on, a primary glyph on a container circle.
        // Each list rules only in its own mode; the other's toggle is dimmed (a click on it
        // switches the mode too).
        use crate::model::tray_place::Mode;
        let (pinned, hidden) = (listed(&tray.pinned, &item.entry), listed(&tray.hidden, &item.entry));
        let toggles = [
            ("push_pin", pinned, tray.mode == Mode::Pinned, Hit::TrayPin(item.entry.clone())),
            (if hidden { "visibility_off" } else { "visibility" }, hidden, tray.mode == Mode::Chosen, Hit::TrayHide(item.entry.clone())),
        ];
        for (k, (glyph, on, live, hit)) in toggles.into_iter().enumerate() {
            let x = row.r - ctx.px(15.0 + 36.0 * (1 - k) as f32);
            let b = Box2::new(x - ctx.px(15.0), cy - ctx.px(15.0), x + ctx.px(15.0), cy + ctx.px(15.0));
            if on {
                gfx::fill_circle(ctx.kit, x, cy, ctx.px(15.0), c.secondary_container, if live { 1.0 } else { 0.4 });
            }
            ctx.state_layer(b, ctx.px(15.0), &hit);
            let ink = match (on, live) {
                (true, true) => c.on_secondary_container,
                (_, false) => c.outline,
                _ => c.on_surface_variant,
            };
            ctx.icon(glyph, x, cy, 11.5, ink);
            ctx.hit(b, hit);
        }
    }
}

/// A tray popout change, kept at once: the edit, then saved (the launcher's `>scheme` door).
fn tray_edit(id: &'static str, value: crate::model::settings::Value) {
    use crate::model::configurator::Intent;
    crate::shell::config_ui::post(Intent::Edit(id, value));
    crate::shell::config_ui::post(Intent::Apply);
}

/// The popout's Tray widget switched to `mode`, when it is in another.
fn tray_mode(mode: crate::model::tray_place::Mode) {
    use crate::model::shell_config::{WidgetEdit, WIDGETS};
    let st = crate::shell::frame::state();
    let (now, index) = (st.settings.tray.mode, st.settings.shell.popout_tray());
    drop(st);
    if let (true, Some(index)) = (now != mode, index) {
        tray_edit(WIDGETS, crate::model::settings::Value::Widget(WidgetEdit::SetTrayMode { index, mode }));
    }
}

/// The curtain row being dragged to a new place: its icon, and how far it moved (pixels).
static TRAY_DRAG: Mutex<Option<(u64, f32)>> = Mutex::new(None);
/// The curtain's row pitch as last painted (`f32` bits).
static PITCH: AtomicU32 = AtomicU32::new(0);

/// The row a drag from `from` by `dy` pixels lands on, among `n`.
fn drop_at(from: usize, dy: f32, n: usize) -> usize {
    let pitch = f32::from_bits(PITCH.load(Ordering::Relaxed)).max(1.0);
    (from as f32 + dy / pitch).round().clamp(0.0, n.saturating_sub(1) as f32) as usize
}

/// A curtain row dragged by `dy` so far (`None`: let go, or nothing dragged).
pub fn tray_drag(drag: Option<(u64, f32)>) {
    *TRAY_DRAG.lock().unwrap_or_else(|e| e.into_inner()) = drag;
}

/// A curtain row let go `dy` pixels from where it was pressed: the order kept, if it moved a row.
pub fn tray_drop(key: u64, dy: f32) {
    tray_drag(None);
    let present: Vec<String> = curtain_items().into_iter().map(|i| i.entry).collect();
    let Some(from) = crate::shell::frame::tray_link::items().iter().position(|i| i.key == key) else { return };
    let to = drop_at(from, dy, present.len());
    if to != from {
        let order = crate::shell::frame::state().settings.tray.order.clone();
        let next = crate::model::tray_place::reorder(&order, &present, from, to);
        tray_edit("frame.tray-order", crate::model::settings::Value::Text(crate::model::tray_place::join(&next)));
    }
}

/// `list` with the icon `entry` toggled, as the settings line spells it.
// shortcut: toggled against the settings in force, so two clicks before the first edit is
// applied lose one; the pump applies an edit within a frame, so it is not worth a queue.
fn toggled(list: &[String], entry: &str) -> crate::model::settings::Value {
    use crate::model::tray_place::{join, program, toggle};
    let siblings: Vec<String> =
        crate::shell::frame::tray_link::items().into_iter().map(|i| i.entry).filter(|e| program(e) == program(entry)).collect();
    crate::model::settings::Value::Text(join(&toggle(list, entry, &siblings)))
}

// ------------------------------------------------------------------------------ notifications

fn notifications(ctx: &mut Ctx, r: Box2) {
    let c = ctx.c;
    let list = notifs::list();
    let mut y = r.t + ctx.px(8.0);
    let l = r.l + ctx.px(20.0);
    let rr = r.r - ctx.px(6.0);
    let now = ctx.now;
    for n in &list {
        let h = ctx.px(if n.expanded { 108.0 } else { 54.0 });
        let off = n.x.at(now) as f32 * (rr - l + ctx.px(20.0)) + n.drag;
        let b = Box2::new(l + off, y, rr + off, y + h);
        gfx::fill_rrect(ctx.kit, b, ctx.px(16.0), c.surface_container, 1.0);
        let icx = b.l + ctx.px(30.0);
        let icy = b.t + ctx.px(27.0);
        gfx::fill_circle(ctx.kit, icx, icy, ctx.px(16.0), c.secondary_container, 1.0);
        ctx.icon("info", icx, icy, 13.0, c.on_secondary_container);
        let f = ctx.font(Face::Sans, 11.5, 500);
        let small = ctx.font(Face::Sans, 10.0, 400);
        let tl = b.l + ctx.px(56.0);
        let (sw, _) = gfx::measure(ctx.kit, &n.summary, f);
        // (A pixel more than it measures, or its last letters go for an ellipsis.)
        let sumw = (sw + 1.0).min(b.r - tl - ctx.px(70.0));
        ctx.text(&n.summary, Box2::new(tl, b.t + ctx.px(8.0), tl + sumw, b.t + ctx.px(28.0)), f, Align::Start, c.on_surface);
        ctx.text(&format!(" • {}", notifs::age(n.born, now)), Box2::new(tl + sumw, b.t + ctx.px(8.0), b.r - ctx.px(30.0), b.t + ctx.px(28.0)), small, Align::Start, c.outline);
        let body = Box2::new(tl, b.t + ctx.px(27.0), b.r - ctx.px(12.0), if n.expanded { b.b - ctx.px(8.0) } else { b.t + ctx.px(47.0) });
        if n.expanded {
            gfx::text_ex(ctx.kit, &n.body, body, small, Align::Start, c.on_surface_variant, 1.0, true);
        } else {
            ctx.text(&n.body, body, small, Align::Start, c.on_surface_variant);
        }
        let ex = Box2::new(b.r - ctx.px(30.0), b.t + ctx.px(6.0), b.r - ctx.px(8.0), b.t + ctx.px(28.0));
        ctx.icon(if n.expanded { "expand_less" } else { "expand_more" }, (ex.l + ex.r) / 2.0, (ex.t + ex.b) / 2.0, 11.0, c.on_surface_variant);
        ctx.hit(b, Hit::Notif(n.id));
        ctx.hit(ex, Hit::NotifExpand(n.id));
        // Expanded: the close button caelestia puts first in its action row.
        if n.expanded {
            let cb = Box2::new(b.r - ctx.px(60.0), b.t + ctx.px(6.0), b.r - ctx.px(36.0), b.t + ctx.px(28.0));
            ctx.state_layer(cb, ctx.px(11.0), &Hit::NotifClose(n.id));
            ctx.icon("close", (cb.l + cb.r) / 2.0, (cb.t + cb.b) / 2.0, 10.5, c.on_surface_variant);
            ctx.hit(cb, Hit::NotifClose(n.id));
        }
        y += h + ctx.px(6.0);
    }
}

// ------------------------------------------------------------------------------ clicks

/// A click on a drawer control. Returns whether something it shows changed.
pub fn act(id: crate::model::ids::MonitorId, hit: &Hit, button: Button) -> bool {
    use crate::shell::bar_data::{command, Command};
    match (hit, button) {
        (Hit::MediaPrevious, Button::Left) => command(Command::Previous),
        (Hit::MediaPlayPause, Button::Left) => command(Command::PlayPause),
        (Hit::MediaNext, Button::Left) => command(Command::Next),
        (Hit::SessionButton(k), Button::Left) => session_do(*k),
        (Hit::PowerMode(m), Button::Left) => sys_link::set_power_mode(*m),
        (Hit::WifiToggle, Button::Left) | (Hit::Toggle(0), Button::Left) => {
            let on = crate::shell::bar_data::current().wifi.flatten().unwrap_or(false);
            command(Command::Wifi(!on));
        }
        (Hit::BluetoothToggle, Button::Left) | (Hit::Toggle(1), Button::Left) => {
            let on = crate::shell::bar_data::current().bluetooth.flatten().unwrap_or(false);
            command(Command::Bluetooth(!on));
        }
        (Hit::Toggle(2), Button::Left) => {
            let muted = crate::shell::bar_data::current().mic.is_some_and(|(_, m)| m);
            command(Command::MicMute(!muted));
        }
        (Hit::Toggle(3), Button::Left) => {
            crate::shell::config_ui::open();
        }
        (Hit::Toggle(4), Button::Left) => crate::shell::bar_data::switch(crate::shell::bar_data::Switch::GameMode),
        (Hit::Toggle(5), Button::Left) => crate::shell::bar_data::switch(crate::shell::bar_data::Switch::Dnd),
        (Hit::KeepAwake, Button::Left) => sys_link::keep_awake(sys_link::keep_awake_since().is_none()),
        (Hit::BrightnessSchedule, Button::Left) => {
            if let Some(m) = crate::shell::frame::state().mons.iter_mut().find(|m| m.id == id) {
                m.schedule_open = !m.schedule_open;
            }
        }
        (Hit::BrightnessAuto, Button::Left) => crate::shell::brightness::edit(|s| s.1 = !s.1),
        (Hit::LauncherItem(i), Button::Left) => launcher_ui::choose(Some(*i)),
        (Hit::NotifExpand(n), Button::Left) => notifs::toggle_expand(*n),
        (Hit::NotifClose(n), Button::Left) => notifs::dismiss(*n),
        (Hit::LauncherClear, Button::Left) => {
            let mut st = crate::shell::frame::state();
            st.launcher.query.clear();
            st.launcher.selected = 0;
        }
        (Hit::WifiNetwork(i), Button::Left) => {
            if let Some(n) = sys_link::networks().get(*i) {
                if !n.connected && n.has_profile {
                    crate::shell::sysinfo::wifi_connect(&n.ssid);
                } else if !n.has_profile {
                    crate::shell::sources::open("ms-availablenetworks:");
                }
            }
        }
        (Hit::BtDevice(i), Button::Left) => {
            if let Some(d) = sys_link::bt_devices().get(*i) {
                crate::shell::sysinfo::bt_connect(d, !d.connected);
            }
        }
        (Hit::OpenSettings(uri), Button::Left) => {
            crate::shell::sources::open(uri);
        }
        (Hit::Notif(n), Button::Middle) => notifs::dismiss(*n),
        (Hit::Notif(n), Button::Left) => notifs::toggle_expand(*n),
        (Hit::TrayMode(i), Button::Left) => {
            // The mode of the Tray widget this popout belongs to, no other's.
            let mode = crate::model::tray_place::MODES.get(*i).and_then(|w| crate::model::tray_place::Mode::parse(w));
            let index = crate::shell::frame::state().settings.shell.popout_tray();
            if let (Some(mode), Some(index)) = (mode, index) {
                use crate::model::shell_config::{WidgetEdit, WIDGETS};
                tray_edit(WIDGETS, crate::model::settings::Value::Widget(WidgetEdit::SetTrayMode { index, mode }));
            }
        }
        (Hit::Thumb(key, i), Button::Left) => {
            if let Some(w) = crate::shell::task_windows::group(*key).1.get(*i) {
                crate::shell::frame::run_task(id, crate::model::tasks::land_on(w));
            }
            crate::shell::bar_panel::close();
        }
        // Closed windows leave the panel by themselves; the last one takes it along.
        (Hit::ThumbClose(key, i), Button::Left) | (Hit::Thumb(key, i), Button::Middle) => {
            let windows = crate::shell::task_windows::group(*key).1;
            if let Some(w) = windows.get(*i) {
                crate::shell::place::close(w.id);
            }
            if windows.len() < 2 {
                crate::shell::bar_panel::close();
            }
        }
        (Hit::GroupMute(key), Button::Left) => {
            if let Some(v) = crate::shell::task_windows::group(*key).0.and_then(|e| crate::shell::bar_data::current().voices.into_iter().find(|v| v.is(&e))) {
                command(Command::VoiceMute(v.exe, !v.muted));
            }
        }
        (Hit::GroupHold(key, h), Button::Left) => {
            if let Some(exe) = crate::shell::task_windows::group(*key).0 {
                crate::shell::automation::hold(&exe, *h, !crate::shell::automation::holds(&exe, *h));
            }
        }
        (Hit::GroupNew(key), Button::Left) => {
            let (exe, windows) = crate::shell::task_windows::group(*key);
            let t = crate::model::tasks::Task { exe, windows, focused: false, current: false, pinned: false };
            crate::shell::bar_panel::close();
            if let Some(r) = crate::model::tasks::new_instance(&t) {
                crate::shell::frame::run_task(id, r);
            }
        }
        (Hit::GroupPin(key), Button::Left) => {
            let at = crate::shell::frame::state().mons.iter().find(|m| m.id == id).and_then(|m| m.open_widget().map(|w| (w.side, w.index)));
            if let (Some((side, index)), Some(exe)) = (at, crate::shell::task_windows::group(*key).0) {
                let (flat, pins) = crate::shell::frame::widget_flat(side, index);
                let on = !pins.iter().any(|p| p.eq_ignore_ascii_case(&exe));
                crate::shell::task_menu::set_pins(flat, crate::model::tasks::with_pin(&pins, &exe, on));
            }
        }
        (Hit::GroupClose(key), Button::Left) => {
            for w in crate::shell::task_windows::group(*key).1 {
                crate::shell::place::close(w.id);
            }
            crate::shell::bar_panel::close();
        }
        (Hit::TrayMenu(key, i), Button::Left) => {
            // What opens further does so in the icon's own menu.
            if crate::shell::tray_menu::items(*key).get(*i).is_some_and(|m| m.submenu) {
                crate::shell::frame::tray_click(id, *key, None, Button::Right);
            } else {
                crate::shell::tray_menu::invoke(*key, *i);
            }
        }
        // A pin or an eye means its own mode: pressed in another, it switches to it as well.
        (Hit::TrayPin(name), Button::Left) => {
            let list = crate::shell::frame::state().settings.tray.pinned.clone();
            tray_edit("frame.tray-pinned", toggled(&list, name));
            tray_mode(crate::model::tray_place::Mode::Pinned);
        }
        (Hit::TrayHide(name), Button::Left) => {
            let list = crate::shell::frame::state().settings.tray.hidden.clone();
            tray_edit("frame.tray-hidden", toggled(&list, name));
            tray_mode(crate::model::tray_place::Mode::Chosen);
        }
        (Hit::WorkspaceTile(ws), Button::Left) => {
            crate::shell::frame::land(id, *ws);
        }
        _ => return false,
    }
    // What it shows changed: the render loop paints only marked monitors.
    if let Some(m) = crate::shell::frame::state().mons.iter_mut().find(|m| m.id == id) {
        m.dirty = true;
    }
    crate::shell::bar_data::want_refresh();
    true
}

