//! **The bar's seven panels, as the content of drawers** (unified-shell ticket 16): quick
//! settings, media, calendar, the system monitor, the keyboard layouts, NiriWin's actions and
//! power. A drawer grows out of its widget's edge; this file says what is inside it - a
//! [`plan`] of named controls laid out in logical pixels, from the readings as they stand - and
//! paints that plan with the frame's painter, whichever layout it is in. The look is the
//! owner-accepted canvas (`design-source/canvas/bar-drawers/`): the same tiles, rows and inks as
//! the old Slint panel, 12 px of padding and 4 px tiles.
//! Every string is today's (`COPY.md`).

use crate::model::bar_style::{self as bs, Colours};
use crate::model::bar_widgets as bw;
use crate::model::drawers::Kind;
use crate::model::frame::Box2;
use crate::shell::bar_data::{self, Command};
use crate::shell::bar_panel;
use crate::shell::frame::gfx::{self, Align, Face, Font};
use crate::shell::frame::paint::Ctx;
use crate::shell::frame::Hit;

/// The seven kinds that are a widget's drawer.
pub const KINDS: [Kind; 7] = [Kind::QuickSettings, Kind::Media, Kind::Calendar, Kind::Sysmon, Kind::Keyboard, Kind::Actions, Kind::Power];

/// The seven, and the shelf's drawer (its own content, [`crate::shell::frame::shelf_ui`]).
pub fn is_panel(k: Kind) -> bool {
    KINDS.contains(&k) || matches!(k, Kind::Shelf | Kind::Overflow)
}

/// What a click on a control asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctl {
    Mute,
    MicMute,
    /// The output's name: opens the system's sound settings.
    Sound,
    Wifi,
    Bluetooth,
    NightLight,
    Dnd,
    Plan,
    Previous,
    PlayPause,
    Next,
    Overview,
    Animations,
    Configurator,
    Reload,
    /// A preset, by its place in [`bs::PRESETS`].
    Preset(u8),
    /// A skin, by its place in [`crate::model::skin::SKINS`].
    Skin(u8),
    /// The calendar a month back (-1) or on (1).
    Month(i32),
    /// A keyboard layout, by its place in the list.
    Layout(u8),
    /// A power verb: lock, sleep, restart, sign out.
    Power(u8),
    /// A widget that did not fit its zone, by its place in the edge's list (the overflow drawer).
    Overflow(u8),
}

/// A slider the pointer drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Volume,
    Mic,
    Brightness,
    /// A period of the brightness schedule, by its place (the OSD's schedule panel).
    Period(u8),
}

/// How one item is drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Draw {
    Heading(String, String),
    Text { s: String, px: f32, bold: bool, muted: bool, align: Align },
    Num(String),
    Icon(&'static str),
    IconButton(&'static str),
    Track(Option<f32>),
    Row { icon: Option<&'static str>, text: String, chosen: bool, armed: bool },
    Tile { icon: &'static str, name: String, state: String, on: bool },
    Card,
    Art(f32),
    Progress { frac: f32, wide: bool },
    Day { n: i32, here: bool, today: bool },
}

/// One thing in a drawer: its box (logical px from the drawer's corner), its accessible name,
/// what it asks when pressed, how it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub b: Box2,
    pub name: String,
    pub hit: Option<Hit>,
    pub draw: Draw,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub w: f32,
    pub h: f32,
    pub items: Vec<Item>,
}

impl Plan {
    /// Every string the drawer shows.
    pub fn texts(&self) -> Vec<String> {
        let mut out = Vec::new();
        for i in &self.items {
            match &i.draw {
                Draw::Heading(a, b) => out.extend([a.clone(), b.clone()]),
                Draw::Text { s, .. } | Draw::Num(s) => out.push(s.clone()),
                Draw::Row { text, .. } => out.push(text.clone()),
                Draw::Tile { name, state, .. } => out.extend([name.clone(), state.clone()]),
                _ => {}
            }
        }
        out
    }
}

/// The drawer's width, logical px: the old panel's.
const WIDTH: f32 = 380.0;

const PAD: f32 = 12.0;

struct Build {
    pad: f32,
    iw: f32,
    gap: f32,
    y: f32,
    items: Vec<Item>,
}

impl Build {
    fn new(gap: f32) -> Build {
        Build { pad: PAD, iw: WIDTH - 2.0 * PAD, gap, y: PAD, items: Vec::new() }
    }
    /// The next full-width row, `h` high.
    fn row(&mut self, h: f32) -> Box2 {
        let b = Box2::new(self.pad, self.y, self.pad + self.iw, self.y + h);
        self.y += h + self.gap;
        b
    }
    fn put(&mut self, b: Box2, name: &str, hit: Option<Hit>, draw: Draw) {
        self.items.push(Item { b, name: name.into(), hit, draw });
    }
    fn ctl(&mut self, b: Box2, name: &str, c: Ctl, draw: Draw) {
        self.put(b, name, Some(Hit::Panel(c)), draw);
    }
    fn text(&mut self, b: Box2, s: &str, px: f32, bold: bool, muted: bool, align: Align) {
        self.put(b, "", None, Draw::Text { s: s.into(), px, bold, muted, align });
    }
    fn heading(&mut self, caption: &str, aside: &str) {
        let b = self.row(20.0);
        self.put(b, "", None, Draw::Heading(caption.into(), aside.into()));
    }
    /// An icon button, a slider and its number: one 30 px line.
    fn level(&mut self, button: Option<(&'static str, &str, Ctl)>, icon: &'static str, name: &str, l: Level, value: Option<u32>) {
        let b = self.row(30.0);
        let (x0, x1) = (b.l + 30.0 + 10.0, b.r - 28.0 - 10.0);
        match button {
            Some((glyph, bname, c)) => self.ctl(Box2::new(b.l, b.t, b.l + 30.0, b.b), bname, c, Draw::IconButton(glyph)),
            None => self.put(Box2::new(b.l, b.t, b.l + 30.0, b.b), "", None, Draw::Icon(icon)),
        }
        let frac = value.map(|v| v.min(100) as f32 / 100.0);
        self.put(Box2::new(x0, b.t, x1, b.b), name, Some(Hit::Level(l, Box2::default())), Draw::Track(frac));
        let num = value.map_or("\u{2014}".to_string(), |v| v.to_string());
        self.put(Box2::new(b.r - 28.0, b.t, b.r, b.b), "", None, Draw::Num(num));
    }
    /// Equal-width buttons on one 32 px line.
    fn line(&mut self, h: f32, gap: f32, cells: Vec<(String, Ctl, Option<&'static str>, bool, bool)>) {
        let b = self.row(h);
        let n = cells.len() as f32;
        let w = (b.w() - gap * (n - 1.0)) / n;
        for (i, (text, c, icon, chosen, armed)) in cells.into_iter().enumerate() {
            let x = b.l + (w + gap) * i as f32;
            self.ctl(Box2::new(x, b.t, x + w, b.b), &text.clone(), c, Draw::Row { icon, text, chosen, armed });
        }
    }
    fn button(&mut self, icon: Option<&'static str>, text: &str, c: Ctl, chosen: bool, armed: bool) {
        let b = self.row(32.0);
        self.ctl(b, text, c, Draw::Row { icon, text: text.into(), chosen, armed });
    }
    fn done(self) -> Plan {
        Plan { w: WIDTH, h: self.y - self.gap + self.pad, items: self.items }
    }
}

/// The drawer's plan.
pub fn plan(kind: Kind, widget_text: &str) -> Plan {
    let d = bar_data::current();
    let text = |r: bw::Reading| match r {
        bw::Reading::Value(v) => v,
        bw::Reading::NoData => "\u{2014}".into(),
    };
    // An icon-only widget on a vertical edge has no room for its text: the drawer says it.
    let aside = |default: String| if widget_text.is_empty() { default } else { widget_text.to_string() };
    let armed = bar_panel::armed();
    match kind {
        Kind::QuickSettings => {
            let mut b = Build::new(10.0);
            let battery = d.battery.flatten();
            let line = battery.and_then(|x| bw::battery_line(Some(x.percent), x.minutes_left)).unwrap_or_default();
            b.heading("Quick settings", &aside(line));
            let muted = d.volume.is_some_and(|v| v.1);
            b.level(Some((if muted { "volume_off" } else { "volume_up" }, "Mute", Ctl::Mute)), "", "Volume", Level::Volume, d.volume.map(|v| v.0 as u32));
            let out = d.output.clone().unwrap_or_default();
            b.button(Some("volume_up"), if out.is_empty() { "Sound settings" } else { &out }, Ctl::Sound, false, false);
            let mic_muted = d.mic.is_some_and(|v| v.1);
            b.level(Some((if mic_muted { "mic_off" } else { "mic" }, "Microphone mute", Ctl::MicMute)), "", "Microphone", Level::Mic, d.mic.map(|v| v.0 as u32));
            if let Some(Some(v)) = d.brightness {
                b.level(None, "brightness_high", "Brightness", Level::Brightness, Some(v as u32));
            }
            // The tiles: three to a line, two lines, 6 px apart.
            let row = b.row(48.0 * 2.0 + 6.0);
            let w = (row.w() - 12.0) / 3.0;
            let wifi = d.wifi.flatten().unwrap_or(false);
            let bt = d.bluetooth.flatten().unwrap_or(false);
            let net = d.network.clone().flatten().unwrap_or_default();
            let plan_name = d.plan.as_ref().map(|p| p.0.clone()).unwrap_or_default();
            let (night, dnd) = (d.night_light.unwrap_or(false), d.dnd.unwrap_or(false));
            let on_off = |on: bool| -> String { if on { "On".into() } else { "Off".into() } };
            let tiles: [(&str, &'static str, String, bool, Ctl, bool); 5] = [
                ("Wi-Fi", "wifi", if wifi { if net.is_empty() { "On".into() } else { net } } else { "Off".into() }, wifi, Ctl::Wifi, d.wifi.is_some()),
                ("Bluetooth", "bluetooth", if bt { "On".into() } else { "Off".into() }, bt, Ctl::Bluetooth, d.bluetooth.is_some()),
                ("Night light", "bedtime", on_off(night), night, Ctl::NightLight, true),
                ("Do not disturb", "notifications_off", on_off(dnd), dnd, Ctl::Dnd, true),
                ("Power plan", "battery_full", plan_name, false, Ctl::Plan, d.plan.is_some()),
            ];
            for (i, (name, icon, state, on, c, known)) in tiles.into_iter().enumerate() {
                let (cx, cy) = ((i % 3) as f32, (i / 3) as f32);
                let tb = Box2::new(row.l + (w + 6.0) * cx, row.t + 54.0 * cy, row.l + (w + 6.0) * cx + w, row.t + 54.0 * cy + 48.0);
                let state = if known { state } else { "\u{2014}".into() };
                b.ctl(tb, name, c, Draw::Tile { icon, name: name.into(), state, on });
            }
            if let Some(Some(m)) = d.media.clone() {
                let card = b.row(64.0);
                b.put(card, "", None, Draw::Card);
                b.put(Box2::new(card.l + 8.0, card.t + 8.0, card.l + 52.0, card.b - 8.0), "", None, Draw::Art(1.0));
                let tx = card.l + 62.0;
                let tr = card.r - 8.0 - 3.0 * 30.0 - 3.0 * 10.0;
                b.text(Box2::new(tx, card.t + 8.0, tr, card.t + 24.0), &m.title, 12.0, true, false, Align::Start);
                b.text(Box2::new(tx, card.t + 24.0, tr, card.t + 38.0), &m.artist, 11.0, false, true, Align::Start);
                b.put(Box2::new(tx, card.t + 43.0, tr, card.t + 46.0), "", None, Draw::Progress { frac: progress(&m), wide: false });
                media_keys(&mut b, card.r - 8.0 - 3.0 * 30.0 - 2.0 * 10.0, card.t + 17.0, m.playing, 10.0);
            }
            b.line(
                32.0,
                6.0,
                vec![
                    ("Overview".into(), Ctl::Overview, Some("grid_view"), false, false),
                    ("Animations".into(), Ctl::Animations, Some("schedule"), bar_panel::animations_on(), false),
                    ("Configurator".into(), Ctl::Configurator, Some("settings"), false, false),
                ],
            );
            b.done()
        }
        Kind::Media => {
            let mut b = Build::new(10.0);
            let m = d.media.clone().flatten();
            b.heading("Media", &aside(m.as_ref().map_or(String::new(), |m| if m.playing { "Playing" } else { "Paused" }.into())));
            match m {
                None => {
                    let r = b.row(40.0);
                    b.text(r, if d.media.is_some() { "Nothing is playing" } else { "\u{2014}" }, 12.0, false, true, Align::Start);
                }
                Some(m) => {
                    let r = b.row(64.0);
                    b.put(Box2::new(r.l, r.t, r.l + 64.0, r.b), "", None, Draw::Art(1.5));
                    let tx = r.l + 76.0;
                    b.text(Box2::new(tx, r.t + 6.0, r.r, r.t + 26.0), &m.title, 14.0, true, false, Align::Start);
                    b.text(Box2::new(tx, r.t + 26.0, r.r, r.t + 44.0), &m.artist, 12.0, false, true, Align::Start);
                    b.text(Box2::new(tx, r.t + 44.0, r.r, r.t + 60.0), &m.album, 11.0, false, true, Align::Start);
                    let p = b.row(4.0);
                    b.put(p, "", None, Draw::Progress { frac: progress(&m), wide: true });
                    let k = b.row(30.0);
                    media_keys(&mut b, (k.l + k.r) / 2.0 - 45.0 - 12.0, k.t, m.playing, 12.0);
                }
            }
            b.done()
        }
        Kind::Calendar => {
            let mut b = Build::new(8.0);
            let (year, month, day) = crate::shell::sources::today();
            let step = bar_panel::month_step();
            let total = year * 12 + month as i32 - 1 + step;
            let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
            let prev = if m == 1 { bw::days_in(y - 1, 12) } else { bw::days_in(y, m - 1) };
            const MONTHS: [&str; 12] =
                ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
            let r = b.row(30.0);
            b.ctl(Box2::new(r.l, r.t, r.l + 30.0, r.b), "Previous month", Ctl::Month(-1), Draw::IconButton("chevron_left"));
            b.text(Box2::new(r.l + 30.0, r.t, r.r - 30.0, r.b), &format!("{} {y}", MONTHS[(m - 1) as usize]), 13.0, true, false, Align::Center);
            b.ctl(Box2::new(r.r - 30.0, r.t, r.r, r.b), "Next month", Ctl::Month(1), Draw::IconButton("chevron_right"));
            let cell = b.iw / 7.0;
            let r = b.row(24.0);
            for (i, w) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].into_iter().enumerate() {
                b.text(Box2::new(r.l + cell * i as f32, r.t, r.l + cell * (i + 1) as f32, r.b), w, 12.0, false, true, Align::Center);
            }
            let grid = bw::month_grid(bw::days_in(y, m), bw::weekday(y, m, 1), prev);
            for week in 0..6 {
                let r = b.row(30.0);
                for c in 0..7 {
                    let i = week * 7 + c;
                    let Some(&(n, here)) = grid.get(i) else { continue };
                    let today = here && step == 0 && n == day && i < 42;
                    b.put(Box2::new(r.l + cell * c as f32, r.t, r.l + cell * (c + 1) as f32, r.b), "", None, Draw::Day { n: n as i32, here, today });
                }
            }
            let r = b.row(16.0);
            b.text(r, &aside(crate::shell::sources::long_date()), 12.0, false, true, Align::Center);
            b.done()
        }
        Kind::Sysmon => {
            let mut b = Build::new(8.0);
            b.heading("System", &aside(String::new()));
            let battery = match d.battery {
                Some(Some(x)) => format!("{}%{}", x.percent, if x.charging { ", charging" } else { "" }),
                Some(None) => "None".into(),
                None => "\u{2014}".into(),
            };
            let rows = [
                ("CPU", text(bw::percent(d.cpu))),
                ("RAM", text(bw::percent(d.ram))),
                ("Down", text(bw::rate(d.down))),
                ("Up", text(bw::rate(d.up))),
                ("Battery", battery),
            ];
            for (k, v) in rows {
                let r = b.row(26.0);
                b.text(r, k, 12.0, false, true, Align::Start);
                let none = v == "\u{2014}";
                b.text(r, &v, 12.0, false, none, Align::End);
            }
            b.done()
        }
        Kind::Keyboard => {
            let mut b = Build::new(4.0);
            b.heading("Keyboard layout", &aside(String::new()));
            let current = d.layout.clone().unwrap_or_default();
            let layouts = d.layouts.clone().unwrap_or_default();
            if layouts.is_empty() {
                let r = b.row(28.0);
                b.text(r, "\u{2014}", 12.0, false, true, Align::Start);
            }
            for (i, (code, name)) in layouts.iter().enumerate() {
                b.button(Some("keyboard"), &format!("{code}  {name}"), Ctl::Layout(i as u8), *code == current, false);
            }
            b.done()
        }
        Kind::Actions => {
            let mut b = Build::new(4.0);
            b.heading("NiriWin", &aside(String::new()));
            let on = bar_panel::animations_on();
            b.button(Some("grid_view"), "Overview", Ctl::Overview, false, false);
            b.button(Some("schedule"), if on { "Animations: on" } else { "Animations: off" }, Ctl::Animations, on, false);
            b.button(Some("settings"), "Open configurator", Ctl::Configurator, false, false);
            b.button(Some("refresh"), "Reload config", Ctl::Reload, false, false);
            let r = b.row(22.0);
            b.text(r, "Presets", 12.0, false, true, Align::Start);
            let chosen = bar_panel::preset();
            b.line(32.0, 4.0, bs::PRESETS.iter().enumerate().map(|(i, p)| (p.letter().to_string(), Ctl::Preset(i as u8), None, *p as usize == chosen, false)).collect());
            let r = b.row(22.0);
            b.text(r, "Skin", 12.0, false, true, Align::Start);
            let worn = bar_panel::skin();
            // The two that stand on the user's edges, then the five that draw all of themselves.
            for (from, row) in [(0, &crate::model::skin::SKINS[..2]), (2, &crate::model::skin::SKINS[2..5]), (5, &crate::model::skin::SKINS[5..])] {
                b.line(32.0, 4.0, row.iter().enumerate().map(|(i, k)| (k.title().to_string(), Ctl::Skin((from + i) as u8), None, *k == worn, false)).collect());
            }
            b.done()
        }
        Kind::Overflow => {
            // `widget_text` is the hidden widgets as `index:kind`, comma apart.
            let mut b = Build::new(4.0);
            b.heading("More", "");
            for (i, k) in widget_text.split(',').filter_map(|e| e.split_once(':')).filter_map(|(i, w)| Some((i.parse::<u8>().ok()?, bw::Kind::parse(w)?))) {
                b.button(Some(overflow_icon(k)), k.title(), Ctl::Overflow(i), false, false);
            }
            b.done()
        }
        _ => {
            // Power.
            let mut b = Build::new(4.0);
            b.heading("Power", &aside(if armed.is_some() { "Click again to confirm".into() } else { String::new() }));
            for (i, (verb, icon)) in [("Lock", "lock"), ("Sleep", "bedtime"), ("Restart", "cached"), ("Sign out", "logout")].into_iter().enumerate() {
                let on = armed == Some(i as u8);
                let label = if on { format!("{verb} - click again") } else { verb.to_string() };
                b.button(Some(icon), &label, Ctl::Power(i as u8), false, on);
            }
            b.done()
        }
    }
}

/// The glyph of a hidden widget's row.
fn overflow_icon(k: bw::Kind) -> &'static str {
    use bw::Kind as K;
    match k {
        K::Clock => "schedule",
        K::Media => "music_note",
        K::Sysmon => "speed",
        K::Keyboard => "keyboard",
        K::QuickSettings => "volume_up",
        K::Actions => "grid_view",
        K::Power => "power_settings_new",
        K::Layer => "window",
        K::Deaf => "mic_off",
        K::Shelf => "inventory",
        K::Tray => "expand_less",
        _ => "apps",
    }
}

fn progress(m: &bar_data::Media) -> f32 {
    match (m.position, m.length) {
        (Some(p), Some(l)) if l > 0.0 => (p / l).clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

/// Previous, play or pause, next: three 30 px buttons from (`x`, `y`), `gap` apart.
fn media_keys(b: &mut Build, x: f32, y: f32, playing: bool, gap: f32) {
    let keys: [(&'static str, &str, Ctl); 3] = [
        ("skip_previous", "Previous", Ctl::Previous),
        (if playing { "pause" } else { "play_arrow" }, if playing { "Pause" } else { "Play" }, Ctl::PlayPause),
        ("skip_next", "Next", Ctl::Next),
    ];
    for (i, (icon, name, c)) in keys.into_iter().enumerate() {
        let l = x + (30.0 + gap) * i as f32;
        b.ctl(Box2::new(l, y, l + 30.0, y + 30.0), name, c, Draw::IconButton(icon));
    }
}

/// The drawer's size (logical px).
pub fn size(kind: Kind, widget_text: &str) -> (f32, f32) {
    if kind == Kind::Shelf {
        return crate::shell::frame::shelf_ui::size();
    }
    let p = plan(kind, widget_text);
    (p.w, p.h)
}

// ---------------------------------------------------------------------------- painting

/// The inks: the preset's colours.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub c: Colours,
}

impl Look {
    pub fn of_preset(c: Colours) -> Look {
        Look { c }
    }
    fn tile(&self) -> f32 {
        if crate::shell::skin::drawing().is_some() { 12.0 } else { 4.0 }
    }
}

/// Paint the drawer of `kind` whose rest place is `rest` (device px) and record its hits.
pub fn paint(ctx: &mut Ctx, kind: Kind, widget_text: &str, rest: Box2, look: &Look) {
    if kind == Kind::Shelf {
        return crate::shell::frame::shelf_ui::paint(ctx, rest, look);
    }
    let p = plan(kind, widget_text);
    let s = ctx.s;
    for it in &p.items {
        let b = Box2::new(rest.l + it.b.l * s, rest.t + it.b.t * s, rest.l + it.b.r * s, rest.t + it.b.b * s);
        let hit = it.hit.clone().map(|h| if let Hit::Level(l, _) = h { Hit::Level(l, b) } else { h });
        let hovered = hit.as_ref().is_some_and(|h| ctx.hovered(h));
        draw(ctx, look, it, b, hovered);
        if let Some(h) = hit {
            ctx.hit(b, h);
        }
    }
}

fn font(ctx: &Ctx, px: f32, weight: u16) -> Font {
    Font::new(Face::Sans, px * ctx.s, weight)
}

fn draw(ctx: &Ctx, look: &Look, it: &Item, b: Box2, hovered: bool) {
    let (k, s, c) = (ctx.kit, ctx.s, look.c);
    let r = look.tile() * s;
    let centre = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
    match &it.draw {
        Draw::Heading(caption, aside) => {
            gfx::text(k, caption, b, font(ctx, 13.0, 600), Align::Start, c.foreground, 1.0);
            gfx::text(k, aside, b, font(ctx, 12.0, 400), Align::End, c.muted, 1.0);
        }
        Draw::Text { s: t, px, bold, muted, align } => {
            gfx::text(k, t, b, font(ctx, *px, if *bold { 600 } else { 400 }), *align, if *muted { c.muted } else { c.foreground }, 1.0);
        }
        Draw::Num(t) => gfx::text(k, t, b, font(ctx, 12.0, 400), Align::End, c.muted, 1.0),
        Draw::Icon(name) => gfx::icon(k, name, centre.0, centre.1, 12.0 * s, c.foreground, 1.0),
        Draw::IconButton(name) => {
            if hovered {
                gfx::fill_rrect(k, b, r, c.surface, 1.0);
            }
            gfx::icon(k, name, centre.0, centre.1, 12.0 * s, c.foreground, 1.0);
        }
        Draw::Track(frac) => {
            let t = Box2::new(b.l, centre.1 - 2.0 * s, b.r, centre.1 + 2.0 * s);
            gfx::fill_rrect(k, t, 2.0 * s, c.stroke, 1.0);
            if let Some(f) = frac {
                gfx::fill_rrect(k, Box2::new(t.l, t.t, t.l + t.w() * f, t.b), 2.0 * s, c.accent, 1.0);
                let x = (b.l + b.w() * f).clamp(b.l + 6.0 * s, b.r - 6.0 * s);
                gfx::fill_circle(k, x, centre.1, 6.0 * s, c.foreground, 1.0);
            }
        }
        Draw::Row { icon, text, chosen, armed } => {
            let bg = if *armed {
                Some(c.accent)
            } else if *chosen || hovered {
                Some(c.surface)
            } else {
                None
            };
            if let Some(bg) = bg {
                gfx::fill_rrect(k, b, r, bg, 1.0);
            }
            let ink = if *armed { c.on_accent } else { c.foreground };
            match icon {
                Some(i) => {
                    gfx::icon(k, i, b.l + 17.0 * s, centre.1, 12.0 * s, if *armed { c.on_accent } else if *chosen { c.accent } else { c.foreground }, 1.0);
                    gfx::text(k, text, Box2::new(b.l + 36.0 * s, b.t, b.r - 8.0 * s, b.b), font(ctx, 12.0, 400), Align::Start, ink, 1.0);
                }
                None => gfx::text(k, text, b, font(ctx, 12.0, 400), Align::Center, ink, 1.0),
            }
        }
        Draw::Tile { icon, name, state, on } => {
            let bg = if *on { c.accent } else if hovered { gfx::mix(c.surface, c.foreground, 0.1) } else { c.surface };
            gfx::fill_rrect(k, b, r, bg, 1.0);
            let ink = if *on { c.on_accent } else { c.foreground };
            gfx::icon(k, icon, b.l + 17.0 * s, centre.1, 12.0 * s, ink, 1.0);
            let tx = b.l + 34.0 * s;
            gfx::text(k, name, Box2::new(tx, b.t + 6.0 * s, b.r - 6.0 * s, centre.1), font(ctx, 12.0, 600), Align::Start, ink, 1.0);
            gfx::text(k, state, Box2::new(tx, centre.1, b.r - 6.0 * s, b.b - 6.0 * s), font(ctx, 11.0, 400), Align::Start, if *on { gfx::mix(c.accent, c.on_accent, 0.75) } else { c.muted }, 1.0);
        }
        Draw::Card => gfx::fill_rrect(k, b, r, c.surface, 1.0),
        Draw::Art(size) => {
            gfx::fill_rrect(k, b, if *size > 1.0 { r } else { r / 2.0 }, if *size > 1.0 { c.surface } else { c.stroke }, 1.0);
            gfx::icon(k, "music_note", centre.0, centre.1, 12.0 * s * size, c.muted, 1.0);
        }
        Draw::Progress { frac, wide } => {
            gfx::fill_rrect(k, b, 2.0 * s, c.stroke, 1.0);
            gfx::fill_rrect(k, Box2::new(b.l, b.t, b.l + b.w() * frac, b.b), 2.0 * s, if *wide { c.accent } else { c.foreground }, 1.0);
        }
        Draw::Day { n, here, today } => {
            if *today {
                gfx::fill_rrect(k, b, r, c.accent, 1.0);
            }
            let ink = if *today { c.on_accent } else if *here { c.foreground } else { gfx::mix(c.background, c.muted, 0.6) };
            gfx::text(k, &n.to_string(), b, font(ctx, 12.0, 400), Align::Center, ink, 1.0);
        }
    }
}

// ------------------------------------------------------------------------------ clicks

/// A press on a drawer's slider at `frac` (0..1) of its track.
pub fn set_level(l: Level, frac: f32) {
    let v = (frac.clamp(0.0, 1.0) * 100.0).round() as u32;
    bar_data::command(match l {
        Level::Volume => Command::Volume(v),
        Level::Mic => Command::Mic(v),
        Level::Brightness => Command::Brightness(v),
        Level::Period(i) => {
            crate::shell::brightness::edit(|s| s.0[i as usize % s.0.len()] = v);
            crate::shell::frame::repaint_all();
            return;
        }
    });
}

/// A wheel turn on a drawer's slider: a notch (120) is 10 %.
pub fn nudge_level(l: Level, delta: i32) {
    let d = bar_data::current();
    let now = match l {
        Level::Volume => d.volume.map(|v| v.0),
        Level::Mic => d.mic.map(|v| v.0),
        Level::Brightness => d.brightness.flatten(),
        Level::Period(i) => crate::shell::brightness::schedule().0.get(i as usize).copied(),
    };
    set_level(l, now.unwrap_or(0) as f32 / 100.0 + delta as f32 / 1200.0);
}

/// A click on a control: what the old panel's callbacks did, through the same doors.
pub fn click(c: Ctl) {
    let d = bar_data::current();
    let settings = |uri: &'static str| {
        bar_panel::close();
        std::thread::spawn(move || crate::shell::sources::open(uri));
    };
    match c {
        Ctl::Mute => bar_data::command(Command::Mute(!d.volume.is_some_and(|v| v.1))),
        Ctl::MicMute => bar_data::command(Command::MicMute(!d.mic.is_some_and(|v| v.1))),
        Ctl::Sound => settings("ms-settings:sound"),
        Ctl::Wifi => bar_data::command(Command::Wifi(!d.wifi.flatten().unwrap_or(false))),
        Ctl::Bluetooth => bar_data::command(Command::Bluetooth(!d.bluetooth.flatten().unwrap_or(false))),
        Ctl::NightLight => bar_data::switch(bar_data::Switch::NightLight),
        Ctl::Dnd => bar_data::switch(bar_data::Switch::Dnd),
        Ctl::Plan => {
            if let Some((now, all)) = d.plan {
                if let Some(i) = all.iter().position(|p| *p == now) {
                    bar_data::command(Command::Plan(all[(i + 1) % all.len()].clone()));
                }
            }
        }
        Ctl::Previous => bar_data::command(Command::Previous),
        Ctl::PlayPause => bar_data::command(Command::PlayPause),
        Ctl::Next => bar_data::command(Command::Next),
        Ctl::Overview | Ctl::Animations | Ctl::Configurator | Ctl::Reload | Ctl::Preset(_) | Ctl::Skin(_) => bar_panel::act(c),
        Ctl::Month(delta) => bar_panel::step_month(delta),
        Ctl::Layout(i) => {
            if let Some((code, _)) = d.layouts.unwrap_or_default().get(i as usize) {
                bar_data::command(Command::Layout(code.clone()));
            }
        }
        Ctl::Power(which) => bar_panel::press_power(which),
        Ctl::Overflow(i) => crate::shell::frame::press_hidden(i as usize),
    }
}
