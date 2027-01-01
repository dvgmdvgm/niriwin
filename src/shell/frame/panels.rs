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
use crate::model::procs::titled as program;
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
    /// A power verb, by its place in [`bar_panel::POWER`].
    Power(u8),
    /// A widget that did not fit its zone, by its place in the edge's list (the overflow drawer).
    Overflow(u8),
    /// What is under quick settings' tiles.
    Page(Page),
    /// While the tiles are chosen: this one of all there are, shown or not.
    TileShown(u8),
    Awake,
    GameMode,
    Shot,
    Project,
    Cast,
    Lock,
    /// An output, a program's speaker, a network, a paired device, a plan: by its place in its list.
    Output(u8),
    VoiceMute(u8),
    Network(u8),
    Device(u8),
    /// A device in range, to pair with; whether the number it shows is the one shown here.
    Pair(u8),
    Answer(bool),
    /// Windows' media service is switched on.
    Sessions,
    PlanOf(u8),
    /// Join the network whose password was asked for; look for networks again.
    Join,
    Rescan,
    Open(Place),
    /// When Night light (Do not disturb: `true`) goes on by itself: never, at sunset, by the hour; and its
    /// start or end (`true`), earlier or later.
    When(bool, u8),
    Hour(bool, bool, i8),
    /// The power mode now; the one at the plug (`false`: on the battery), a program's, the next one round.
    Mode(u8),
    Source(bool),
    Rule(u8),
    /// A rule for the program in front.
    RuleFront,
    /// A timer of so many minutes; 0 stops it.
    Timer(u8),
    /// One of the busiest programs is ended.
    End(u8),
}

/// What stands under quick settings' tiles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    None,
    /// The tiles themselves are chosen.
    Edit,
    Sound,
    Wifi,
    Bluetooth,
    Night,
    Quiet,
    Power,
}

/// A page of Windows' own settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Network,
    /// Windows' own list of networks, which it shows with location off too; and where location is switched on.
    Networks,
    Location,
    Bluetooth,
    Pair,
}

/// A slider the pointer drags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Volume,
    Mic,
    Brightness,
    /// The program of a Tasks group's panel, by the group's key.
    Voice(u64),
    /// A program of the mixer, by [`voice_key`]: while its slider is held others come and go.
    Program(u64),
    /// How far the track has played.
    Track,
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
    /// The chevron of what opens further.
    More { open: bool, on: bool },
    Entry { icon: &'static str, text: String, state: String, chosen: bool },
    /// A password being typed: how many characters.
    Secret(usize),
    /// The loads of the last minutes, processor and memory, percent.
    Graph(Vec<(f32, f32)>),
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
                Draw::Entry { text, state, .. } => out.extend([text.clone(), state.clone()]),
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
    /// A row that opens and closes `p` under it.
    fn opener(&mut self, text: &str, p: Page, now: Page) {
        let b = self.row(32.0);
        self.ctl(b, text, Ctl::Page(p), Draw::Row { icon: Some("volume_up"), text: text.into(), chosen: now == p, armed: false });
        self.put(Box2::new(b.r - 28.0, b.t, b.r - 4.0, b.b), "", None, Draw::More { open: now == p, on: false });
    }
    /// The name over a slider.
    fn over(&mut self, s: &str) {
        let r = self.row(14.0);
        self.y -= 6.0;
        self.text(Box2::new(r.l + 40.0, r.t, r.r, r.b), s, 11.0, false, true, Align::Start);
    }
    /// A quiet line of words.
    fn note(&mut self, s: &str) {
        let b = self.row(18.0);
        self.text(b, s, 12.0, false, true, Align::Start);
    }
    /// A row of a list: its glyph, its name, a quiet word at the end.
    fn entry(&mut self, icon: &'static str, text: &str, state: &str, c: Ctl, chosen: bool) {
        let b = self.row(30.0);
        self.y -= self.gap - 3.0;
        self.ctl(b, text, c, Draw::Entry { icon, text: text.into(), state: state.into(), chosen });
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
            let head = b.row(20.0);
            b.put(Box2::new(head.l, head.t, head.r - 28.0, head.b), "", None, Draw::Heading("Quick settings".into(), aside(line)));
            let page = bar_panel::page();
            b.ctl(Box2::new(head.r - 22.0, head.t - 1.0, head.r, head.b + 1.0), "Choose tiles", Ctl::Page(Page::Edit), Draw::IconButton(if page == Page::Edit { "check" } else { "edit" }));
            let muted = d.volume.is_some_and(|v| v.1);
            b.level(Some((if muted { "volume_off" } else { "volume_up" }, "Mute", Ctl::Mute)), "", "Volume", Level::Volume, d.volume.map(|v| v.0 as u32));
            let out = d.output.clone().unwrap_or_default();
            b.opener(if out.is_empty() { "Sound" } else { &out }, Page::Sound, page);
            if page == Page::Sound {
                sound_page(&mut b, &d);
            }
            let mic_muted = d.mic.is_some_and(|v| v.1);
            b.level(Some((if mic_muted { "mic_off" } else { "mic" }, "Microphone mute", Ctl::MicMute)), "", "Microphone", Level::Mic, d.mic.map(|v| v.0 as u32));
            if let Some(Some(v)) = d.brightness {
                b.level(None, "brightness_high", "Brightness", Level::Brightness, Some(v as u32));
            }
            if page != Page::Sound {
                tiles(&mut b, &d, page);
            }
            match page {
                Page::Wifi => wifi_page(&mut b),
                Page::Bluetooth => bluetooth_page(&mut b),
                Page::Night => hours_page(&mut b, "Night light", crate::shell::automation::rules().night, false),
                Page::Quiet => hours_page(&mut b, "Do not disturb", crate::shell::automation::rules().quiet, true),
                Page::Power => power_page(&mut b, &d),
                _ => {}
            }
            // An open page has the room of what stands under it: the panel stays on a low screen.
            let whole = matches!(page, Page::None | Page::Edit);
            let playing = d.media.clone().flatten().filter(|_| whole);
            if let Some(m) = &playing {
                let card = b.row(64.0);
                b.put(card, "", None, Draw::Card);
                b.put(Box2::new(card.l + 8.0, card.t + 8.0, card.l + 52.0, card.b - 8.0), "", None, Draw::Art(1.0));
                let tx = card.l + 62.0;
                let tr = card.r - 8.0 - 3.0 * 30.0 - 3.0 * 10.0;
                b.text(Box2::new(tx, card.t + 8.0, tr, card.t + 24.0), &m.title, 12.0, true, false, Align::Start);
                b.text(Box2::new(tx, card.t + 24.0, tr, card.t + 38.0), &m.artist, 11.0, false, true, Align::Start);
                b.put(Box2::new(tx, card.t + 38.5, tr, card.t + 50.5), "Position", seek(m), Draw::Progress { frac: progress(m), wide: false });
                media_keys(&mut b, card.r - 8.0 - 3.0 * 30.0 - 2.0 * 10.0, card.t + 17.0, m.playing, 10.0);
                sessions_off(&mut b, &d);
            }
            if whole {
                b.line(
                    32.0,
                    6.0,
                    vec![
                        ("Overview".into(), Ctl::Overview, Some("grid_view"), false, false),
                        ("Animations".into(), Ctl::Animations, Some("schedule"), bar_panel::animations_on(), false),
                        ("Configurator".into(), Ctl::Configurator, Some("settings"), false, false),
                    ],
                );
            }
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
                    let p = b.row(12.0);
                    b.put(p, "Position", seek(&m), Draw::Progress { frac: progress(&m), wide: true });
                    let k = b.row(30.0);
                    if let (Some(at), Some(len)) = (m.position, m.length) {
                        b.text(k, &mmss(at), 11.0, false, true, Align::Start);
                        b.text(k, &mmss(len), 11.0, false, true, Align::End);
                    }
                    media_keys(&mut b, (k.l + k.r) / 2.0 - 45.0 - 12.0, k.t, m.playing, 12.0);
                    // The player's own volume, then everyone's.
                    if let Some((i, v)) = d.player.as_ref().and_then(|p| d.voices.iter().enumerate().find(|(_, v)| v.is(p))) {
                        voice(&mut b, i, v);
                        b.over("Everything");
                    }
                    let muted = d.volume.is_some_and(|v| v.1);
                    b.level(Some((if muted { "volume_off" } else { "volume_up" }, "Mute", Ctl::Mute)), "", "Volume", Level::Volume, d.volume.map(|v| v.0));
                    sessions_off(&mut b, &d);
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
            let month = format!("{} {y}", MONTHS[(m - 1) as usize]);
            b.put(Box2::new(r.l + 30.0, r.t, r.r - 30.0, r.b), "Back to today", (step != 0).then_some(Hit::Panel(Ctl::Month(-step))), Draw::Text { s: month, px: 13.0, bold: true, muted: false, align: Align::Center });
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
            // A timer: the kitchen's, a break's.
            match bar_panel::timer() {
                Some(at) => {
                    let left = at.duration_since(std::time::SystemTime::now()).map_or(0, |d| d.as_secs().div_ceil(60));
                    b.button(Some("schedule"), &format!("Timer: {left} min left, press to stop"), Ctl::Timer(0), true, false);
                }
                None => {
                    let r = b.row(18.0);
                    b.text(r, "Timer", 12.0, false, true, Align::Start);
                    b.line(32.0, 4.0, [5u8, 15, 25, 60].map(|m| (format!("{m} min"), Ctl::Timer(m), None, false, false)).into());
                }
            }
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
            if d.loads.len() > 1 {
                let r = b.row(54.0);
                b.put(r, "", None, Draw::Graph(d.loads.clone()));
            }
            // Who takes it: pressed twice, a program is ended.
            let ending = bar_panel::ending();
            for (i, p) in d.procs.iter().enumerate() {
                let r = b.row(26.0);
                b.y -= 5.0;
                let sure = ending.as_deref() == Some(p.name.as_str());
                let state = if sure { "Press again to end".into() } else { format!("{:.0}%   {} MB", p.cpu, p.memory >> 20) };
                let draw = Draw::Entry { icon: if sure { "close" } else { "apps" }, text: program(&p.name), state, chosen: sure };
                b.put(r, &program(&p.name), (!crate::model::procs::vital(&p.name)).then_some(Hit::Panel(Ctl::End(i as u8))), draw);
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
            for (i, (verb, icon, _)) in bar_panel::POWER.into_iter().enumerate() {
                let on = armed == Some(i as u8);
                let label = if on { format!("{verb} - click again") } else { verb.to_string() };
                b.button(Some(icon), &label, Ctl::Power(i as u8), false, on);
            }
            b.done()
        }
    }
}

/// Quick settings' tiles, two to a line, 6 px apart; while they are chosen, all there are.
fn tiles(b: &mut Build, d: &bar_data::Data, page: Page) {
    use crate::model::tiles as t;
    let chosen = crate::shell::bar_panel::tiles();
    let edit = page == Page::Edit;
    let list: Vec<t::Tile> = if edit { t::TILES.to_vec() } else { chosen.iter().filter_map(|k| t::find(k)).collect() };
    if list.is_empty() {
        return;
    }
    let lines = list.len().div_ceil(2) as f32;
    let row = b.row(54.0 * lines - 6.0);
    let w = (row.w() - 6.0) / 2.0;
    let on_off = |v: Option<bool>| (v.unwrap_or(false), v.map_or("\u{2014}", |on| if on { "On" } else { "Off" }).to_string());
    let rules = crate::shell::automation::rules();
    for (i, tile) in list.into_iter().enumerate() {
        let (x, y) = (row.l + (w + 6.0) * (i % 2) as f32, row.t + 54.0 * (i / 2) as f32);
        let at = Box2::new(x, y, x + w, y + 48.0);
        if edit {
            // Its place among those that stand there, or that it does not.
            let n = chosen.iter().position(|k| k == tile.key);
            let state = n.map_or("Not shown".to_string(), |n| format!("Tile {}", n + 1));
            b.ctl(at, tile.name, Ctl::TileShown(i as u8), Draw::Tile { icon: tile.icon, name: tile.name.into(), state, on: n.is_some() });
            continue;
        }
        let (c, page_of, (on, state)) = match tile.key {
            "wifi" => {
                let on = d.wifi.flatten().unwrap_or(false);
                let net = d.network.clone().flatten().filter(|n| on && !n.is_empty());
                (Ctl::Wifi, Some(Page::Wifi), (on, net.unwrap_or_else(|| on_off(d.wifi.map(|w| w.unwrap_or(false))).1)))
            }
            "bluetooth" => {
                let on = d.bluetooth.flatten().unwrap_or(false);
                let dev = crate::shell::frame::sys_link::bt_devices().into_iter().find(|x| on && x.connected).map(|x| x.name);
                (Ctl::Bluetooth, Some(Page::Bluetooth), (on, dev.unwrap_or_else(|| on_off(d.bluetooth.map(|w| w.unwrap_or(false))).1)))
            }
            "night-light" => (Ctl::NightLight, Some(Page::Night), by_itself(on_off(Some(d.night_light.unwrap_or(false))), rules.night)),
            "dnd" => (Ctl::Dnd, Some(Page::Quiet), by_itself(on_off(Some(d.dnd.unwrap_or(false))), rules.quiet)),
            "power" => (Ctl::Plan, Some(Page::Power), (false, d.plan.as_ref().map_or("\u{2014}".into(), |p| p.0.clone()))),
            "keep-awake" => (Ctl::Awake, None, on_off(Some(crate::shell::frame::sys_link::keep_awake_since().is_some()))),
            "game-mode" => (Ctl::GameMode, None, on_off(d.game_mode)),
            "mic" => (Ctl::MicMute, None, on_off(d.mic.map(|m| !m.1))),
            "screenshot" => (Ctl::Shot, None, (false, "Take one".into())),
            "project" => (Ctl::Project, None, (false, "Choose".into())),
            "cast" => (Ctl::Cast, None, (false, "Find a screen".into())),
            _ => (Ctl::Lock, None, (false, "Now".into())),
        };
        b.ctl(at, tile.name, c, Draw::Tile { icon: tile.icon, name: tile.name.into(), state, on });
        if let Some(p) = page_of {
            b.ctl(Box2::new(at.r - 24.0, at.t, at.r, at.b), &format!("{}: more", tile.name), Ctl::Page(p), Draw::More { open: page == p, on });
        }
    }
}

/// A switch's word with the hours it goes by.
fn by_itself((on, state): (bool, String), h: crate::model::automation::Hours) -> (bool, String) {
    use crate::model::automation::Hours;
    match h {
        Hours::Never => (on, state),
        Hours::Sunset => (on, format!("{state}, by sunset")),
        Hours::Between(a, z) => {
            let t = if on { z } else { a };
            (on, format!("{state} till {:02}:{:02}", t / 60, t % 60))
        }
    }
}

/// How many rows a page lists.
const LISTED: usize = 6;

fn sound_page(b: &mut Build, d: &bar_data::Data) {
    for (i, o) in d.outputs.iter().take(LISTED).enumerate() {
        b.button(Some(if o.chosen { "check" } else { "volume_up" }), &o.name, Ctl::Output(i as u8), o.chosen, false);
    }
    // The mixer: every program with a sound of its own.
    for (i, v) in d.voices.iter().take(LISTED).enumerate() {
        voice(b, i, v);
    }
    b.button(Some("settings"), "Sound settings", Ctl::Sound, false, false);
}

/// The `i`th program's volume: its name over a slider.
fn voice(b: &mut Build, i: usize, v: &crate::shell::mixer::Voice) {
    b.over(&program(&v.exe));
    b.level(Some((if v.muted { "volume_off" } else { "volume_up" }, "Mute program", Ctl::VoiceMute(i as u8))), "", "Program volume", Level::Program(voice_key(&v.exe)), Some(v.level));
}

/// With Windows' media service off a player is seen and not worked: said, with the way out of it.
fn sessions_off(b: &mut Build, d: &bar_data::Data) {
    if d.no_sessions {
        b.note("Windows' media service is off: no pause, no skip, no seek");
        b.button(Some("play_arrow"), "Turn it on (Windows asks first)", Ctl::Sessions, false, false);
    }
}

fn voice_key(exe: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    exe.hash(&mut h);
    h.finish()
}

fn wifi_page(b: &mut Build) {
    use crate::shell::frame::sys_link;
    let asks = bar_panel::secret();
    let now = crate::shell::sysinfo::current();
    let nets = sys_link::networks();
    if bar_data::current().wifi.flatten() == Some(false) {
        b.note("Wi-Fi is off");
    } else if nets.is_empty() && !now.wifi_hidden {
        b.note("No networks in range");
    }
    for (i, n) in nets.iter().take(LISTED).enumerate() {
        let state = if now.wifi_busy.as_ref() == Some(&n.ssid) {
            "Connecting\u{2026}"
        } else if n.connected {
            "Connected"
        } else if n.has_profile {
            "Saved"
        } else if n.secured {
            "Secured"
        } else {
            "Open"
        };
        b.entry(sys_link::wifi_glyph(n), &n.ssid, state, Ctl::Network(i as u8), n.connected);
        if let Some(s) = asks.as_ref().filter(|s| s.ssid == n.ssid) {
            let r = b.row(34.0);
            b.put(Box2::new(r.l + 20.0, r.t, r.r - 76.0, r.b), "Password", Some(Hit::Inert), Draw::Secret(s.typed.chars().count()));
            b.ctl(Box2::new(r.r - 70.0, r.t, r.r, r.b), "Join", Ctl::Join, Draw::Row { icon: None, text: "Join".into(), chosen: true, armed: false });
        }
    }
    if now.wifi_hidden {
        b.y += 4.0;
        b.note("Location is off, so Windows hides the networks in range");
        b.line(32.0, 6.0, vec![("All networks".into(), Ctl::Open(Place::Networks), Some("wifi"), false, false), ("Turn on location".into(), Ctl::Open(Place::Location), Some("settings"), false, false)]);
        return;
    }
    b.line(32.0, 6.0, vec![("Look again".into(), Ctl::Rescan, Some("refresh"), false, false), ("Network settings".into(), Ctl::Open(Place::Network), Some("settings"), false, false)]);
}

fn bluetooth_page(b: &mut Build) {
    let now = crate::shell::sysinfo::current();
    let busy = |name: &str, state| if now.bt_busy.as_deref() == Some(name) { "Connecting\u{2026}" } else { state };
    if let Some(a) = &now.bt_asks {
        if a.confirm {
            b.note(&format!("Does {} show {}?", a.name, a.pin));
            b.line(32.0, 6.0, vec![("It does".into(), Ctl::Answer(true), Some("check"), true, false), ("No".into(), Ctl::Answer(false), Some("close"), false, false)]);
        } else {
            b.note(&format!("Type {} on {}", a.pin, a.name));
        }
    }
    if bar_data::current().bluetooth.flatten() == Some(false) {
        b.note("Bluetooth is off");
    } else {
        for (i, v) in now.bt_devices.iter().flatten().take(LISTED).enumerate() {
            b.entry("bluetooth", &v.name, busy(&v.name, if v.connected { "Connected" } else { "Connect" }), Ctl::Device(i as u8), v.connected);
        }
        b.y += 4.0;
        b.note(if now.bt_found.is_empty() { "Looking for devices in range\u{2026}" } else { "In range" });
        for (i, f) in now.bt_found.iter().take(LISTED).enumerate() {
            b.entry("add", &f.name, busy(&f.name, "Pair"), Ctl::Pair(i as u8), false);
        }
    }
    b.y += 4.0;
    b.line(32.0, 6.0, vec![("Add by hand".into(), Ctl::Open(Place::Pair), Some("add"), false, false), ("Bluetooth settings".into(), Ctl::Open(Place::Bluetooth), Some("settings"), false, false)]);
}

/// When `what` goes on by itself; `quiet` says whose hours the buttons move.
fn hours_page(b: &mut Build, what: &str, h: crate::model::automation::Hours, quiet: bool) {
    use crate::model::automation::Hours;
    let r = b.row(18.0);
    b.text(r, &format!("{what} by itself"), 12.0, false, true, Align::Start);
    b.line(
        32.0,
        4.0,
        vec![
            ("Never".into(), Ctl::When(quiet, 0), None, h == Hours::Never, false),
            ("At sunset".into(), Ctl::When(quiet, 1), None, h == Hours::Sunset, false),
            ("By the hour".into(), Ctl::When(quiet, 2), None, matches!(h, Hours::Between(..)), false),
        ],
    );
    if let Hours::Between(from, to) = h {
        let r = b.row(30.0);
        let half = r.w() / 2.0;
        for (i, (word, t)) in [("From", from), ("To", to)].into_iter().enumerate() {
            let l = r.l + half * i as f32;
            let end = i == 1;
            b.text(Box2::new(l, r.t, l + 36.0, r.b), word, 12.0, false, true, Align::Start);
            b.ctl(Box2::new(l + 38.0, r.t, l + 68.0, r.b), &format!("{word}: earlier"), Ctl::Hour(quiet, end, -1), Draw::IconButton("remove"));
            b.text(Box2::new(l + 68.0, r.t, l + 116.0, r.b), &format!("{:02}:{:02}", t / 60, t % 60), 13.0, true, false, Align::Center);
            b.ctl(Box2::new(l + 116.0, r.t, l + 146.0, r.b), &format!("{word}: later"), Ctl::Hour(quiet, end, 1), Draw::IconButton("add"));
        }
    }
}

/// The power mode now, the one for the plug and for the battery, and those of programs.
fn power_page(b: &mut Build, d: &bar_data::Data) {
    let rules = crate::shell::automation::rules();
    let now = crate::shell::frame::sys_link::power_mode();
    let title = |m: Option<u8>| match m {
        None => "Leave it",
        Some(0) => "Efficiency",
        Some(1) => "Balanced",
        _ => "Performance",
    };
    let r = b.row(18.0);
    b.text(r, "Power mode", 12.0, false, true, Align::Start);
    b.line(32.0, 4.0, (0..3u8).map(|m| (title(Some(m)).to_string(), Ctl::Mode(m), Some(["energy_savings_leaf", "balance", "rocket_launch"][m as usize]), now == Some(m), false)).collect());
    let portable = matches!(d.battery, Some(Some(_)));
    let mut rows = vec![("At the plug", rules.plugged, Ctl::Source(true))];
    if portable {
        rows.push(("On the battery", rules.battery, Ctl::Source(false)));
    }
    for (what, m, c) in rows {
        b.entry(if what == "At the plug" { "bolt" } else { "battery_full" }, what, title(m), c, m.is_some());
    }
    for (i, (exe, m)) in rules.programs.iter().take(LISTED).enumerate() {
        b.entry("apps", &format!("While {exe} runs"), title(Some(*m)), Ctl::Rule(i as u8), true);
    }
    if let Some(exe) = bar_panel::front().filter(|e| rules.rule_of(e).is_none()) {
        b.button(Some("add"), &format!("{} while {} runs", title(Some(2)), program(&exe)), Ctl::RuleFront, false, false);
    }
    if let Some((plan, all)) = d.plan.as_ref().filter(|p| p.1.len() > 1) {
        let r = b.row(18.0);
        b.text(r, "Power plan", 12.0, false, true, Align::Start);
        for (i, p) in all.iter().take(LISTED).enumerate() {
            b.button(Some(if p == plan { "check" } else { "battery_full" }), p, Ctl::PlanOf(i as u8), p == plan, false);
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

/// A place in a track, in minutes and seconds.
pub fn mmss(v: f64) -> String {
    format!("{}:{:02}", v as u64 / 60, v as u64 % 60)
}

/// The track's line pressed or dragged, where the player says how long the track is.
pub fn seek(m: &bar_data::Media) -> Option<Hit> {
    m.length.filter(|l| *l > 0.0).map(|_| Hit::Level(Level::Track, Box2::default()))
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
        // In a skin a slider is the skin's own, as it is in a menu.
        Draw::Track(Some(f)) if crate::shell::skin::drawing().is_some() => crate::shell::dress::slider(k, &crate::shell::dress::now(), b, *f, true, s),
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
                    gfx::icon(k, i, b.l + 17.0 * s, centre.1, 12.0 * s, if *armed { c.on_accent } else if *chosen { ctx.accent_ink() } else { c.foreground }, 1.0);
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
            // A tile that opens further keeps its end for the chevron.
            gfx::text(k, name, Box2::new(tx, b.t + 6.0 * s, b.r - 6.0 * s, centre.1), font(ctx, 12.0, 600), Align::Start, ink, 1.0);
            gfx::text(k, state, Box2::new(tx, centre.1, b.r - 6.0 * s, b.b - 6.0 * s), font(ctx, 11.0, 400), Align::Start, if *on { gfx::mix(c.accent, c.on_accent, 0.75) } else { c.muted }, 1.0);
        }
        Draw::More { open, on } => {
            if hovered {
                gfx::fill_rrect(k, b.grow(-2.0 * s), r, if *on { c.on_accent } else { c.foreground }, 0.12);
            }
            let ink = if *on { gfx::mix(c.accent, c.on_accent, 0.8) } else { c.muted };
            gfx::icon(k, if *open { "expand_less" } else { "expand_more" }, centre.0, centre.1, 10.0 * s, ink, 1.0);
        }
        Draw::Entry { icon, text, state, chosen } => {
            if hovered {
                gfx::fill_rrect(k, b, r, c.surface, 1.0);
            }
            gfx::icon(k, icon, b.l + 17.0 * s, centre.1, 12.0 * s, if *chosen { ctx.accent_ink() } else { c.foreground }, 1.0);
            let end = b.r - 8.0 * s;
            let wide = gfx::measure(k, state, font(ctx, 11.0, 400)).0 + 8.0 * s;
            gfx::text(k, text, Box2::new(b.l + 36.0 * s, b.t, end - wide, b.b), font(ctx, 12.0, if *chosen { 600 } else { 400 }), Align::Start, c.foreground, 1.0);
            gfx::text(k, state, Box2::new(end - wide, b.t, end, b.b), font(ctx, 11.0, 400), Align::End, if *chosen { ctx.accent_ink() } else { c.muted }, 1.0);
        }
        Draw::Secret(n) => {
            gfx::fill_rrect(k, b, r, c.surface, 1.0);
            gfx::stroke_rrect(k, b, r, s.max(1.0), c.accent, 1.0);
            let inner = Box2::new(b.l + 12.0 * s, b.t, b.r - 8.0 * s, b.b);
            if *n == 0 {
                gfx::text(k, "Password", inner, font(ctx, 12.0, 400), Align::Start, c.muted, 1.0);
            }
            for i in 0..(*n).min((inner.w() / (9.0 * s)) as usize) {
                gfx::fill_circle(k, inner.l + (4.0 + 9.0 * i as f32) * s, centre.1, 2.6 * s, c.foreground, 1.0);
            }
        }
        Draw::Card => gfx::fill_rrect(k, b, r, c.surface, 1.0),
        Draw::Art(size) => {
            if let Some((w, h, px)) = crate::shell::frame::sys_link::cover() {
                return gfx::image(k, &format!("cover@{}", px.as_ptr() as usize), w, h, &px, b, 1.0, Some(r.min(b.h() / 2.0)));
            }
            gfx::fill_rrect(k, b, if *size > 1.0 { r } else { r / 2.0 }, if *size > 1.0 { c.surface } else { c.stroke }, 1.0);
            gfx::icon(k, "music_note", centre.0, centre.1, 12.0 * s * size, c.muted, 1.0);
        }
        Draw::Graph(v) => {
            gfx::fill_rrect(k, b, r, c.surface, 1.0);
            let at = b.grow(-6.0 * s);
            for (rgb, pick) in [(c.muted, 1), (c.accent, 0)] {
                let y = |p: &(f32, f32)| at.b - at.h() * (if pick == 0 { p.0 } else { p.1 } / 100.0).clamp(0.0, 1.0);
                let x = |i: usize| at.l + at.w() * i as f32 / (v.len() - 1) as f32;
                for (i, w) in v.windows(2).enumerate() {
                    gfx::line(k, x(i), y(&w[0]), x(i + 1), y(&w[1]), 1.6 * s, rgb, 1.0, true);
                }
            }
        }
        Draw::Progress { frac, wide } => {
            // It is a target too: the line lies in its middle, thicker under the pointer.
            let half = (if *wide { 2.0 } else { 1.5 } + if hovered { 1.0 } else { 0.0 }) * s;
            let b = Box2::new(b.l, centre.1 - half, b.r, centre.1 + half);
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
        Level::Voice(key) => match crate::shell::task_windows::group(key).0 {
            Some(exe) => Command::VoiceLevel(exe, v),
            None => return,
        },
        Level::Track => Command::Seek(frac.clamp(0.0, 1.0)),
        Level::Program(key) => match bar_data::current().voices.iter().find(|p| voice_key(&p.exe) == key) {
            Some(p) => Command::VoiceLevel(p.exe.clone(), v),
            None => return,
        },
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
        Level::Voice(key) => crate::shell::task_windows::group(key).0.and_then(|e| d.voices.iter().find(|v| v.is(&e)).map(|v| v.level)),
        // The wheel over a track is no way to find a place in it.
        Level::Track => return,
        Level::Program(key) => d.voices.iter().find(|p| voice_key(&p.exe) == key).map(|v| v.level),
        Level::Period(i) => crate::shell::brightness::schedule().0.get(i as usize).copied(),
    };
    set_level(l, now.unwrap_or(0) as f32 / 100.0 + delta as f32 / 1200.0);
}

/// A press on one of the rules of what goes by itself: the new one is saved, and is in force.
fn rule(c: Ctl) {
    use crate::model::automation::{mode_word, spell_programs, Hours};
    use crate::shell::automation::{keep, rules};
    let r = rules();
    let next = |m: Option<u8>| m.map_or(Some(0), |m| (m < 2).then_some(m + 1));
    let hours = |quiet: bool, h: Hours| keep(if quiet { "frame.quiet-hours" } else { "frame.night-light-hours" }, h.spelled());
    match c {
        Ctl::When(quiet, w) => hours(quiet, [Hours::Never, Hours::Sunset, if quiet { Hours::Between(23 * 60, 8 * 60) } else { Hours::Between(21 * 60, 7 * 60) }][w.min(2) as usize]),
        Ctl::Hour(quiet, end, by) => hours(quiet, if quiet { r.quiet } else { r.night }.moved(end, i32::from(by) * 30)),
        Ctl::Source(plug) => {
            let (id, m) = if plug { ("frame.power-plugged", r.plugged) } else { ("frame.power-battery", r.battery) };
            crate::shell::config_ui::post(crate::model::configurator::Intent::Keep(id, crate::model::settings::Value::Chosen(mode_word(next(m)))));
        }
        // Round its modes, and away after the last.
        Ctl::Rule(i) => {
            if let Some((exe, m)) = r.programs.get(i as usize) {
                keep("frame.power-programs", spell_programs(&r.with_rule(exe, next(Some(*m)))).join(", "));
            }
        }
        _ => {
            if let Some(exe) = bar_panel::front() {
                crate::shell::automation::set_rule(&exe, Some(2));
            }
        }
    }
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
        Ctl::Page(p) => bar_panel::turn_to(p),
        Ctl::TileShown(i) => {
            if let Some(t) = crate::model::tiles::TILES.get(i as usize) {
                bar_panel::set_tiles(crate::model::tiles::flipped(&bar_panel::tiles(), t.key));
            }
        }
        Ctl::Awake => {
            let link = crate::shell::frame::sys_link::keep_awake_since().is_none();
            crate::shell::frame::sys_link::keep_awake(link);
        }
        Ctl::GameMode => bar_data::switch(bar_data::Switch::GameMode),
        Ctl::Shot => settings("ms-screenclip:"),
        Ctl::Project => settings("displayswitch.exe"),
        Ctl::Cast => settings("ms-settings-connectabledevices:devicediscovery"),
        Ctl::Lock => {
            bar_panel::close();
            std::thread::spawn(|| crate::shell::sources::power(crate::shell::sources::PowerVerb::Lock));
        }
        Ctl::Output(i) => {
            if let Some(o) = d.outputs.get(i as usize) {
                bar_data::command(Command::Output(o.id.clone()));
            }
        }
        Ctl::VoiceMute(i) => {
            if let Some(v) = d.voices.get(i as usize) {
                bar_data::command(Command::VoiceMute(v.exe.clone(), !v.muted));
            }
        }
        Ctl::Network(i) => bar_panel::join(i as usize),
        Ctl::Join => bar_panel::send_secret(),
        Ctl::Rescan => crate::shell::sysinfo::wifi_scan(),
        Ctl::Device(i) => {
            if let Some(v) = crate::shell::frame::sys_link::bt_devices().get(i as usize) {
                crate::shell::sysinfo::bt_connect(v, !v.connected);
            }
        }
        Ctl::Pair(i) => {
            if let Some(f) = crate::shell::sysinfo::current().bt_found.into_iter().nth(i as usize) {
                crate::shell::bluetooth::pair(f);
            }
        }
        Ctl::Answer(yes) => crate::shell::bluetooth::answer(yes),
        Ctl::Sessions => {
            bar_panel::close();
            std::thread::spawn(crate::shell::sources::allow_sessions);
        }
        Ctl::Open(p) => settings(match p {
            Place::Networks => "ms-availablenetworks:",
            Place::Location => "ms-settings:privacy-location",
            Place::Network => "ms-settings:network-wifi",
            Place::Bluetooth => "ms-settings:bluetooth",
            Place::Pair => "DevicePairingWizard.exe",
        }),
        Ctl::PlanOf(i) => {
            if let Some(p) = d.plan.and_then(|(_, all)| all.get(i as usize).cloned()) {
                bar_data::command(Command::Plan(p));
            }
        }
        Ctl::Timer(m) => bar_panel::set_timer(u64::from(m)),
        Ctl::End(i) => {
            if let Some(p) = d.procs.get(i as usize) {
                bar_panel::press_proc(p);
            }
        }
        Ctl::Mode(m) => crate::shell::frame::sys_link::set_power_mode(m),
        Ctl::When(..) | Ctl::Hour(..) | Ctl::Source(_) | Ctl::Rule(_) | Ctl::RuleFront => rule(c),
    }
}
