//! **The shell's kind and the Frame shell's settings** (`[shell]`, `[frame]`;
//! `.scratch/caelestia-shell/spec.md`, Implementation Decisions). Pure: the values, their
//! defaults, their legal ranges and the file's spelling of each. Read by
//! [`crate::model::config`], drawn and written by [`crate::model::settings`].
//!
//! ```toml
//! [shell]
//! # kind = "bar"               # retired: read, never written (the keys: model::shell_config)
//!
//! [frame]                       # logical pixels unless said
//! skin = "amber"                # amber | glass | notch | drops | showcase | stickers | shade (crate::model::skin)
//! rounding = 25                 # the hole's corner radius
//! smoothing = 20
//! scale = 1.0                   # every size of the frame, times the monitor's DPI
//! dashboard = true              # and launcher, session, osd, notifications, utilities
//! win-opens-launcher = true
//! dangerous-actions = false     # shut down, restart, sign out in the launcher
//! hide-taskbar = true
//! workspaces = 5                # how many the bar's pill shows
//! weather-location = ""         # empty: found automatically
//! avatar = ""                   # empty: the Windows account picture
//! units = "metric"              # metric | imperial
//! brightness-schedule = [20, 40, 80, 100, 70, 40]  # model::brightness
//! brightness-auto = false
//! tray-mode = "all"             # all | pinned | chosen (crate::model::tray_place)
//! tray-pinned = []              # executable file names, lower case
//! tray-hidden = []
//! tray-order = []               # the order dragged in the tray's popout
//! ```
//!
//! (`thickness`, `bar-width` and `anim-scale` are old keys: read into the edges' thickness and the
//! one animation scale, `model::shell_config`, never kept here. `transparency`, `opacity`,
//! `scheme-source`, `variant` and `mode` are retired with the Frame look: read silently, never
//! written, see [`RETIRED`].)
//!
//! **`[frame]` is an old section** (ADR 0012): a file is written without it. Its keys live in
//! `[shell]` ([`SHELL_WIDE`]), the dashboard drawer's three in `dashboard-units`,
//! `dashboard-weather-location`, `dashboard-avatar` (and the pill's count in `dashboard-workspaces`),
//! `workspaces` and `tray-mode` on the widgets that use them. An old file's two are read onto
//! every such widget without its own ([`crate::model::shell_config`]).
//!
//! A value of the wrong type or out of its range leaves that key at its default and is
//! named, like every other section's; it never costs the rest of the file.

use toml_edit::Item;

use crate::model::automation;
use crate::model::skin::Skin;
use crate::model::tray_place::{self, Tray};

/// The `[frame]` keys that are the shell's own and keep their name under `[shell]`.
pub const SHELL_WIDE: [&str; 20] = [
    "skin", "rounding", "smoothing", "scale", "win-opens-launcher", "dangerous-actions", "hide-taskbar", "brightness-schedule",
    "brightness-auto", "tray-pinned", "tray-hidden", "tray-order", "step", "night-light-hours", "quiet-hours", "power-plugged",
    "power-battery", "power-programs", "program-habits", "quick-tiles",
];

/// The Frame look's keys, retired with it: read silently (any value), never kept, never written.
pub const RETIRED: [&str; 5] = ["transparency", "opacity", "scheme-source", "variant", "mode"];

/// The dashboard drawer's own keys: `dashboard-<key>` under `[shell]`, `<key>` in old `[frame]`.
pub const DASHBOARD: [&str; 4] = ["units", "weather-location", "avatar", "workspaces"];

/// Where `[frame]`'s `key` lives in the file now: `[shell]`, as the key or as the dashboard's.
pub fn shell_key(key: &str) -> String {
    match DASHBOARD.contains(&key) {
        true => format!("shell.dashboard-{key}"),
        false => format!("shell.{key}"),
    }
}

pub const UNITS: [&str; 2] = ["metric", "imperial"];

/// Legal ranges, inclusive - the reader's and the configurator's sliders'. (`THICKNESS`, `BAR_WIDTH`
/// and `ANIM_SCALE` are the old keys' ranges.)
pub const THICKNESS: (f32, f32) = (0.0, 40.0);
pub const ROUNDING: (f32, f32) = (0.0, 60.0);
pub const SMOOTHING: (f32, f32) = (0.0, 50.0);
pub const BAR_WIDTH: (f32, f32) = (30.0, 120.0);
pub const ANIM_SCALE: (f32, f32) = (0.0, 4.0);
pub const SCALE: (f32, f32) = (0.5, 2.0);
pub const WORKSPACES: (f32, f32) = (1.0, 10.0);
/// Percent a volume or brightness verb moves by.
pub const STEP: (f32, f32) = (1.0, 100.0);

/// Everything `[frame]` says. Sizes are logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameConfig {
    /// What the shell is made of ([`crate::model::skin`]).
    pub skin: Skin,
    pub rounding: f64,
    pub smoothing: f64,
    /// Multiplies every size of the frame (bands, bar, drawers, text) on top of the DPI.
    pub scale: f64,
    pub dashboard: bool,
    pub launcher: bool,
    pub session: bool,
    pub osd: bool,
    pub notifications: bool,
    pub utilities: bool,
    pub win_opens_launcher: bool,
    pub dangerous_actions: bool,
    pub hide_taskbar: bool,
    /// The file (or the configurator) wrote `hide-taskbar`: the taskbar rule then obeys it.
    pub hide_taskbar_set: bool,
    /// How many workspaces the bar's pill shows.
    pub workspaces: u32,
    /// Percent one `volume-up`, `brightness-down`, ... moves by.
    pub step: u32,
    /// Empty: found automatically.
    pub weather_location: String,
    /// Empty: the Windows account picture.
    pub avatar: String,
    /// One of [`UNITS`].
    pub units: String,
    /// Percent for each four-hour period, and whether it is applied
    /// ([`crate::model::brightness`]; written by its own window, not the settings table).
    pub brightness_schedule: [u32; crate::model::brightness::PERIODS],
    pub brightness_auto: bool,
    /// What is switched by itself.
    pub rules: crate::model::automation::Rules,
    /// The tiles of quick settings, in order ([`crate::model::tiles`]); `None`: the shell's own.
    pub tiles: Option<Vec<String>>,
    /// Which tray icons the bar shows.
    pub tray: Tray,
}

impl Default for FrameConfig {
    fn default() -> Self {
        FrameConfig {
            skin: Skin::Amber,
            rounding: 25.0,
            smoothing: 20.0,
            scale: 1.0,
            dashboard: true,
            launcher: true,
            session: true,
            osd: true,
            notifications: true,
            utilities: true,
            win_opens_launcher: true,
            dangerous_actions: false,
            hide_taskbar: true,
            hide_taskbar_set: false,
            workspaces: 5,
            step: 10,
            weather_location: String::new(),
            avatar: String::new(),
            units: UNITS[0].to_string(),
            brightness_schedule: crate::model::brightness::DEFAULT_SCHEDULE,
            brightness_auto: false,
            rules: Default::default(),
            tiles: None,
            tray: Tray::default(),
        }
    }
}

/// Whether `n` lies in `range`, both ends included.
pub fn in_range(n: f64, range: (f32, f32)) -> bool {
    n >= f64::from(range.0) && n <= f64::from(range.1)
}

impl FrameConfig {
    /// The switch a key names, for the reader and the settings table alike.
    pub fn switch(&mut self, key: &str) -> Option<&mut bool> {
        Some(match key {
            "dashboard" => &mut self.dashboard,
            "launcher" => &mut self.launcher,
            "session" => &mut self.session,
            "osd" => &mut self.osd,
            "notifications" => &mut self.notifications,
            "utilities" => &mut self.utilities,
            "win-opens-launcher" => &mut self.win_opens_launcher,
            "dangerous-actions" => &mut self.dangerous_actions,
            "hide-taskbar" => &mut self.hide_taskbar,
            _ => return None,
        })
    }

    /// One `[frame]` key from the file. `false` - an unknown key, or a value of the wrong
    /// type or range - leaves the key at what it was, for the caller to name.
    pub fn read(&mut self, key: &str, value: &Item) -> bool {
        let num = |range| value.as_float().or_else(|| value.as_integer().map(|n| n as f64)).filter(|n| in_range(*n, range));
        let text = value.as_str();
        // An array of strings, every one of them, as names (lower case, as the editor keeps them).
        let names = || {
            let a = value.as_array()?;
            a.iter().map(|v| v.as_str().map(|s| s.trim().to_lowercase())).collect::<Option<Vec<String>>>()
        };
        if let Some(slot) = self.switch(key) {
            let read = value.as_bool().map(|b| *slot = b).is_some();
            self.hide_taskbar_set |= read && key == "hide-taskbar";
            return read;
        }
        match key {
            "skin" => text.and_then(Skin::parse).map(|k| self.skin = k),
            "rounding" => num(ROUNDING).map(|n| self.rounding = n),
            "smoothing" => num(SMOOTHING).map(|n| self.smoothing = n),
            "scale" => num(SCALE).map(|n| self.scale = n),
            "workspaces" => value
                .as_integer()
                .filter(|n| in_range(*n as f64, WORKSPACES))
                .map(|n| self.workspaces = n as u32),
            "step" => value.as_integer().filter(|n| in_range(*n as f64, STEP)).map(|n| self.step = n as u32),
            k if RETIRED.contains(&k) => Some(()),
            "weather-location" => text.map(|t| self.weather_location = t.trim().to_string()),
            "avatar" => text.map(|t| self.avatar = t.trim().to_string()),
            "units" => text
                .and_then(|t| UNITS.iter().find(|u| u.eq_ignore_ascii_case(t.trim())))
                .map(|u| self.units = u.to_string()),
            "brightness-schedule" => crate::model::brightness::parse(value).map(|s| self.brightness_schedule = s),
            "brightness-auto" => value.as_bool().map(|b| self.brightness_auto = b),
            "night-light-hours" => text.and_then(automation::Hours::parse).map(|h| self.rules.night = h),
            "quiet-hours" => text.and_then(automation::Hours::parse).map(|h| self.rules.quiet = h),
            "power-plugged" => text.and_then(automation::mode).map(|m| self.rules.plugged = m),
            "power-battery" => text.and_then(automation::mode).map(|m| self.rules.battery = m),
            "power-programs" => names().map(|n| self.rules.programs = automation::read_programs(n.iter().map(String::as_str))),
            "program-habits" => names().map(|n| self.rules.habits = automation::read_habits(n.iter().map(String::as_str))),
            "quick-tiles" => names().map(|n| self.tiles = Some(crate::model::tiles::known(n))),
            "tray-mode" => text.and_then(tray_place::Mode::parse).map(|m| self.tray.mode = m),
            "tray-pinned" => names().map(|n| self.tray.pinned = n),
            "tray-hidden" => names().map(|n| self.tray.hidden = n),
            "tray-order" => names().map(|n| self.tray.order = n),
            _ => None,
        }
        .is_some()
    }
}
