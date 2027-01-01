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
use crate::shell::frame::panels::{Ctl, Page};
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
            Group::Audio as u32 | Group::Radios as u32 | Group::Power as u32 | Group::Brightness as u32 | Group::System as u32 | Group::Media as u32 | Group::Voices as u32
        }
        Some(Kind::Media) => Group::Media as u32 | Group::Audio as u32 | Group::Voices as u32,
        Some(Kind::Sysmon) => Group::System as u32 | Group::Procs as u32,
        Some(Kind::Keyboard) => Group::Keyboard as u32,
        Some(Kind::Popout) => Group::Radios as u32 | Group::Power as u32 | Group::Voices as u32,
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
    *lock(&PAGE) = Page::None;
    forget_secret();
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
    if frame::widget_kind() != Some(Kind::QuickSettings) {
        forget_secret();
    }
    look_for_devices();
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

/// The power panel's verbs, in its order.
pub const POWER: [(&str, &str, crate::shell::sources::PowerVerb); 6] = {
    use crate::shell::sources::PowerVerb as V;
    [("Lock", "lock", V::Lock), ("Sleep", "bedtime", V::Sleep), ("Hibernate", "downloading", V::Hibernate), ("Restart", "cached", V::Restart), ("Shut down", "power_settings_new", V::ShutDown), ("Sign out", "logout", V::SignOut)]
};

/// The program waiting for its second click to be ended, and until when. By its name: the list under the
/// pointer is another one every second.
static ENDING: Mutex<Option<(String, u64)>> = Mutex::new(None);

pub fn ending() -> Option<String> {
    lock(&ENDING).clone().filter(|e| now_ms() < e.1).map(|e| e.0)
}

/// A press on `p` in the list of the busiest: the first arms it, the second ends it, helpers and all.
pub fn press_proc(p: &crate::model::procs::Proc) {
    if crate::model::procs::vital(&p.name) {
        return;
    }
    if ending().as_deref() == Some(p.name.as_str()) {
        *lock(&ENDING) = None;
        p.pids.iter().for_each(|pid| crate::shell::task_windows::end_process(*pid));
        bar_data::want_refresh();
    } else {
        *lock(&ENDING) = Some((p.name.clone(), now_ms() + bw::CONFIRM_MS));
    }
    frame::repaint_all();
}

/// When the timer rings, and the count of timers set: one that was put off does not ring.
static TIMER: Mutex<(Option<std::time::SystemTime>, u64)> = Mutex::new((None, 0));

/// The hour the timer rings, if one runs.
pub fn timer() -> Option<std::time::SystemTime> {
    lock(&TIMER).0
}

/// A timer of `minutes` from now; 0 puts off the one that runs.
pub fn set_timer(minutes: u64) {
    let mine = {
        let mut t = lock(&TIMER);
        t.1 += 1;
        t.0 = (minutes > 0).then(|| std::time::SystemTime::now() + Duration::from_secs(minutes * 60));
        t.1
    };
    frame::repaint_all();
    if minutes == 0 {
        return;
    }
    let _ = std::thread::Builder::new().name("timer".into()).spawn(move || {
        loop {
            let (at, last) = *lock(&TIMER);
            let Some(at) = at.filter(|_| last == mine) else { return };
            // By the wall clock: the time the machine slept counts.
            match at.duration_since(std::time::SystemTime::now()) {
                Ok(left) if !left.is_zero() => std::thread::sleep(left.min(Duration::from_secs(5))),
                _ => break,
            }
        }
        {
            let mut t = lock(&TIMER);
            if t.1 != mine {
                return;
            }
            t.0 = None;
        }
        unsafe {
            use windows::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC};
            let _ = PlaySoundW(windows::core::w!("SystemNotification"), None, SND_ALIAS | SND_ASYNC);
        }
        frame::tell("schedule", "Time is up", &format!("{minutes} minutes have passed."));
    });
}

/// The power verb waiting for its second click, if its window is still open.
pub fn armed() -> Option<u8> {
    lock(&CONFIRM).armed(now_ms())
}

/// A press on power verb `which`: the first arms it, the second (inside its window) acts.
pub fn press_power(which: u8) {
    let which = which.min(POWER.len() as u8 - 1);
    if lock(&CONFIRM).press(which, now_ms()) {
        close();
        let verb = POWER[which as usize].2;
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

static PAGE: Mutex<Page> = Mutex::new(Page::None);
static TILES: Mutex<Option<Vec<String>>> = Mutex::new(None);

/// What stands under quick settings' tiles.
pub fn page() -> Page {
    *lock(&PAGE)
}

/// Opens `p`, or closes it if it is the one that is open.
pub fn turn_to(p: Page) {
    let mut now = lock(&PAGE);
    *now = if *now == p { Page::None } else { p };
    let wifi = *now == Page::Wifi;
    drop(now);
    forget_secret();
    if wifi {
        crate::shell::sysinfo::wifi_scan();
    }
    look_for_devices();
    frame::repaint_all();
}

/// Devices in range are looked for while their page is open, and no longer.
fn look_for_devices() {
    static LOOKING: AtomicBool = AtomicBool::new(false);
    let on = frame::widget_kind() == Some(Kind::QuickSettings) && page() == Page::Bluetooth;
    if LOOKING.swap(on, Ordering::Relaxed) != on {
        crate::shell::bluetooth::look(on);
    }
}

/// The tiles the config has (`None`: the shell's own).
pub fn configure_tiles(tiles: Option<Vec<String>>) {
    *lock(&TILES) = tiles;
}

pub fn tiles() -> Vec<String> {
    crate::model::tiles::of(lock(&TILES).as_deref())
}

/// The tiles from now on, saved.
pub fn set_tiles(list: Vec<String>) {
    let text = list.join(", ");
    *lock(&TILES) = Some(list);
    crate::shell::automation::keep("frame.quick-tiles", text);
    frame::repaint_all();
}

/// The program of the window in front: what a rule may be made for.
pub fn front() -> Option<String> {
    let w = crate::shell::task_windows::foreground();
    let h = crate::shell::win::hwnd_of(w);
    crate::shell::win::is_a_stranger(h).then(|| crate::shell::win::exe_of(h)).flatten()
}

/// A network's password, being typed: kept in memory until it is sent or the panel turns away.
#[derive(Clone)]
pub struct Secret {
    pub ssid: String,
    pub typed: String,
}

static SECRET: Mutex<Option<Secret>> = Mutex::new(None);

pub fn secret() -> Option<Secret> {
    lock(&SECRET).clone()
}

/// Whether the keyboard is the password's.
pub fn wants_keys() -> bool {
    lock(&SECRET).is_some()
}

/// A character of it, or the last one taken back (`None`).
pub fn type_secret(c: Option<char>) {
    if let Some(s) = lock(&SECRET).as_mut() {
        match c {
            // 63 characters is the longest a password of Wi-Fi is, 64 the key itself in hex.
            Some(c) if s.typed.chars().count() < 64 => s.typed.push(c),
            Some(_) => {}
            None => {
                s.typed.pop();
            }
        }
    }
    frame::repaint_all();
}

pub fn forget_secret() {
    if lock(&SECRET).take().is_some() {
        frame::keys_for_panel(false);
    }
}

/// A press on the `i`th network: left if it is the one we are on, joined if Windows can, its password asked
/// for if not.
pub fn join(i: usize) {
    let Some(n) = crate::shell::frame::sys_link::networks().into_iter().nth(i) else { return };
    let asked = secret().is_some_and(|s| s.ssid == n.ssid);
    forget_secret();
    if n.connected {
        crate::shell::sysinfo::wifi_leave();
    } else if n.has_profile {
        crate::shell::sysinfo::wifi_connect(&n.ssid);
    } else if !n.secured {
        crate::shell::sysinfo::wifi_join(&n.ssid, "");
    } else if !asked {
        *lock(&SECRET) = Some(Secret { ssid: n.ssid, typed: String::new() });
        frame::keys_for_panel(true);
    }
    frame::repaint_all();
}

/// The password sent with its network.
pub fn send_secret() {
    if let Some(s) = secret() {
        // Shorter than eight characters it is none, and Windows would only say so later.
        if s.typed.chars().count() >= 8 {
            crate::shell::sysinfo::wifi_join(&s.ssid, &s.typed);
            forget_secret();
            frame::repaint_all();
        }
    }
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_timer_can_be_looked_at_while_it_runs_and_put_off() {
        set_timer(5);
        std::thread::sleep(Duration::from_millis(50));
        let left = timer().expect("it runs").duration_since(std::time::SystemTime::now()).unwrap();
        assert!((290..=300).contains(&left.as_secs()), "{left:?}");
        set_timer(0);
        assert_eq!(timer(), None);
    }
}
