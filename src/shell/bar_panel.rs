//! **The bar's panels** (ADR 0008, unified-shell ticket 16): quick settings, media, calendar,
//! the system monitor, the keyboard layouts, NiriWin's actions and power are drawers growing
//! out of their widget's edge - drawn by the frame's painter in every layout
//! ([`crate::shell::frame::panels`]), moving on its curves, one open per edge, closed by a press
//! outside. What is left here is the shell's own state behind them, like a hover: which month the
//! calendar shows, which power verb waits for its second click, the facts the actions page shows
//! that come from the config - and the doors a click goes through: the model's action (overview),
//! a config edit (animations, a preset) through the configurator's, a power verb on a worker.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use crate::model::bar_style as bs;
use crate::model::bar_widgets::{self as bw, Confirm, Panel};
use crate::model::drawers::Kind;
use crate::model::ids::MonitorId;
use crate::model::shell_config::Side;
use crate::model::skin::{Skin, SKINS};
use crate::shell::bar_data::{self, Group};
use crate::shell::frame::panels::Ctl;
use crate::shell::{frame, overlay};

static CONFIRM: Mutex<Confirm> = Mutex::new(Confirm::new());
/// Months away from this one the calendar shows.
static MONTH_STEP: AtomicI32 = AtomicI32::new(0);
static ANIMATIONS_ON: AtomicBool = AtomicBool::new(true);
static PRESET: AtomicU32 = AtomicU32::new(0);
static SKIN: AtomicU32 = AtomicU32::new(0);

/// The drawer a widget's panel is.
pub fn kind_of(p: Panel) -> Kind {
    match p {
        Panel::QuickSettings => Kind::QuickSettings,
        Panel::Media => Kind::Media,
        Panel::Calendar => Kind::Calendar,
        Panel::Sysmon => Kind::Sysmon,
        Panel::Keyboard => Kind::Keyboard,
        Panel::Actions => Kind::Actions,
        Panel::Power => Kind::Power,
        // The tray, network, Bluetooth, battery and active-window panels share one drawer, told apart by its item.
        Panel::Tray | Panel::TrayMenu(_) | Panel::Network | Panel::Bluetooth | Panel::Battery | Panel::ActiveWindow | Panel::Group(_) => Kind::Popout,
    }
}

/// The readings the open panel shows, as `bar_data` groups.
pub fn groups() -> u32 {
    match frame::widget_kind() {
        Some(Kind::QuickSettings) => {
            Group::Audio as u32 | Group::Radios as u32 | Group::Power as u32 | Group::Brightness as u32 | Group::System as u32 | Group::Media as u32
        }
        Some(Kind::Media) => Group::Media as u32,
        Some(Kind::Sysmon) => Group::System as u32,
        Some(Kind::Keyboard) => Group::Keyboard as u32,
        Some(Kind::Popout) => Group::Radios as u32 | Group::Power as u32,
        _ => 0,
    }
}

/// A click on a widget with a panel, on `side` of the monitor, in `zone`, spanning `anchor` along
/// that edge (device px; `text`: what the widget shows when it is icon-only there). The same
/// widget's again closes it, another one moves it.
pub fn toggle(monitor: MonitorId, index: usize, panel: Panel, side: Side, zone: crate::model::bar_widgets::Zone, anchor: (f32, f32), text: &str) {
    toggle_kind(monitor, index, kind_of(panel), side, zone, anchor, text, panel.popout_item());
}

/// [`toggle`] for a zone's "+N" pill: its drawer holds the widgets that did not fit (`text`: each
/// one's `index:kind`, comma apart); `index` is the first of them.
pub fn toggle_overflow(monitor: MonitorId, index: usize, side: Side, zone: crate::model::bar_widgets::Zone, anchor: (f32, f32), text: &str) {
    toggle_kind(monitor, index, Kind::Overflow, side, zone, anchor, text, None);
}

#[allow(clippy::too_many_arguments)]
fn toggle_kind(monitor: MonitorId, index: usize, kind: Kind, side: Side, zone: crate::model::bar_widgets::Zone, anchor: (f32, f32), text: &str, item: Option<u64>) {
    MONTH_STEP.store(0, Ordering::Relaxed);
    lock(&CONFIRM).disarm();
    frame::open_widget(monitor, index, kind, side, zone, anchor, text, item);
    changed();
}

pub fn close() {
    if frame::close_widgets() {
        changed();
    }
}

/// The open panel changed (opened, closed, dismissed by a press outside): its readings are
/// gathered while it is up.
pub fn changed() {
    bar_data::want_panel(groups());
    crate::shell::bar::repaint_all();
}

/// The facts the actions page shows that come from the config.
pub fn set_config_facts(animations_on: bool, preset: bs::Preset, skin: Skin) {
    SKIN.store(skin as u32, Ordering::Relaxed);
    ANIMATIONS_ON.store(animations_on, Ordering::Relaxed);
    PRESET.store(preset as u32, Ordering::Relaxed);
}

pub fn animations_on() -> bool {
    ANIMATIONS_ON.load(Ordering::Relaxed)
}

pub fn preset() -> usize {
    PRESET.load(Ordering::Relaxed) as usize
}

/// The skin that is worn; on the thread drawing the configurator's picture, the draft's.
pub fn skin() -> Skin {
    if let Some(k) = crate::shell::bar::draft_skin() {
        return k;
    }
    SKINS[SKIN.load(Ordering::Relaxed) as usize]
}

pub fn month_step() -> i32 {
    MONTH_STEP.load(Ordering::Relaxed)
}

pub fn step_month(delta: i32) {
    MONTH_STEP.fetch_add(delta, Ordering::Relaxed);
    frame::repaint_all();
}

/// The power verb waiting for its second click, if its window is still open.
pub fn armed() -> Option<u8> {
    lock(&CONFIRM).armed(now_ms())
}

/// A press on power verb `which`: the first arms it, the second (inside its window) acts.
pub fn press_power(which: u8) {
    let which = which.min(3);
    if lock(&CONFIRM).press(which, now_ms()) {
        close();
        let verb = [crate::shell::sources::PowerVerb::Lock, crate::shell::sources::PowerVerb::Sleep, crate::shell::sources::PowerVerb::Restart, crate::shell::sources::PowerVerb::SignOut][which as usize];
        std::thread::spawn(move || crate::shell::sources::power(verb));
    } else {
        frame::repaint_all();
        // The armed state lapses by itself: look again when its window has passed.
        let _ = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(bw::CONFIRM_MS + 50));
            frame::repaint_all();
        });
    }
}

/// NiriWin's own actions: overview is the model's (the verb a key would send), the rest are
/// config edits through the configurator's door, so its window sees them as unsaved edits.
pub fn act(what: Ctl) {
    use crate::model::configurator::Intent;
    use crate::model::settings::Value;
    let monitor = frame::widget_monitor();
    match what {
        Ctl::Overview => {
            close();
            if let Some(m) = monitor {
                crate::shell::bar::push_act(m, crate::model::actions::Action::ToggleOverview);
            }
        }
        Ctl::Animations => {
            let on = !animations_on();
            for id in ["animations.strip.enabled", "animations.workspace.enabled", "animations.overview.enabled"] {
                crate::shell::config_ui::post(Intent::Edit(id, Value::Flag(on)));
            }
        }
        Ctl::Configurator => {
            close();
            crate::shell::config_ui::open();
        }
        Ctl::Reload => {
            close();
            crate::shell::config_io::request_reload();
            overlay::wake();
        }
        Ctl::Preset(i) => {
            if let Some(p) = bs::PRESETS.get(i as usize) {
                crate::shell::config_ui::post(Intent::Edit("bar.preset", Value::Chosen(p.word())));
            }
        }
        Ctl::Skin(i) => {
            if let Some(k) = SKINS.get(i as usize) {
                frame::choose_skin(*k);
            }
        }
        _ => {}
    }
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
