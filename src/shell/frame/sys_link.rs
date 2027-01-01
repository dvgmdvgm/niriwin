//! The frame's side of the system readings it shows beyond the bar's (`bar_data`): the
//! weather, the machine, the user, temperatures, storage, cover art, the visualiser - read
//! from `shell::sysinfo`, `shell::visualiser` and `shell::media_art`.

use std::sync::Arc;

use crate::shell::sysinfo::{self, Group, PowerMode};

pub struct Weather {
    pub temp: f32,
    pub description: String,
    pub icon: String,
}

pub type Pixels = (u32, u32, Arc<Vec<u8>>);

fn wake() {
    crate::shell::frame::data_changed();
}

/// Start or stop the readings only the frame shows. The radios (`wifi`, `bluetooth`) are
/// scanned while a widget or drawer that shows them is placed ([`crate::model::services`]).
pub fn want_with(on: bool, wifi: bool, bluetooth: bool) {
    let mut groups = if on { Group::System as u32 | Group::Sensors as u32 | Group::Identity as u32 | Group::Weather as u32 } else { 0 };
    if wifi {
        groups |= Group::Wifi as u32;
    }
    if bluetooth {
        groups |= Group::Bluetooth as u32;
    }
    sysinfo::want(groups, wake);
}

pub fn weather() -> Option<Weather> {
    sysinfo::current().weather.map(|w| Weather { temp: w.temp_c, description: w.condition, icon: w.icon.to_string() })
}

/// The user's picture: the one the settings name (`custom`), else the account's.
pub fn avatar(custom: &str) -> Option<Pixels> {
    if !custom.is_empty() {
        if let Some(p) = crate::shell::media_art::picture_file(custom) {
            return Some(p);
        }
    }
    sysinfo::current().picture.flatten().map(|p| (p.width, p.height, p.bgra))
}

pub fn os_name() -> String {
    sysinfo::current().os.unwrap_or_else(|| "Windows".to_string())
}

pub fn user_name() -> String {
    sysinfo::current().user.unwrap_or_default()
}

pub fn uptime() -> String {
    sysinfo::current().uptime.unwrap_or_else(|| {
        let ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
        crate::model::weather::uptime(ms / 1000)
    })
}

/// GPU temperature (°C) and usage (%).
pub fn gpu() -> (Option<f32>, Option<f32>) {
    match sysinfo::current().gpu {
        Some(g) => (g.temp, g.usage),
        None => (None, None),
    }
}

pub fn cpu_temp() -> Option<f32> {
    sysinfo::current().cpu_temp.flatten()
}

/// Memory used and total, GiB.
pub fn memory_gib() -> Option<(f32, f32)> {
    sysinfo::current().memory
}

/// The system drive, used and total, GiB.
pub fn storage() -> Option<(f64, f64)> {
    sysinfo::current().storage.map(|(u, t)| (u as f64, t as f64))
}

pub fn cover() -> Option<Pixels> {
    crate::shell::media_art::cover()
}

pub fn visualiser() -> Vec<f32> {
    crate::shell::visualiser::bars()
}

fn player_name() -> Option<String> {
    crate::shell::media_art::player()
}

/// 0 saver, 1 balanced, 2 performance.
pub fn power_mode() -> Option<u8> {
    sysinfo::current().power_mode.map(|m| match m {
        PowerMode::Saver => 0,
        PowerMode::Balanced => 1,
        PowerMode::Performance => 2,
    })
}

pub fn set_power_mode(m: u8) {
    sysinfo::set_power_mode(match m {
        0 => PowerMode::Saver,
        2 => PowerMode::Performance,
        _ => PowerMode::Balanced,
    });
}

pub fn keep_awake(on: bool) {
    sysinfo::keep_awake(on);
}

pub fn keep_awake_since() -> Option<std::time::Instant> {
    sysinfo::current().keep_awake
}

pub fn networks() -> Vec<sysinfo::WifiNetwork> {
    sysinfo::current().networks.unwrap_or_default()
}

pub fn bt_devices() -> Vec<sysinfo::BtDevice> {
    sysinfo::current().bt_devices.unwrap_or_default()
}

/// The bars of a network's signal; whole where Windows does not say how strong it is.
pub fn wifi_glyph(n: &sysinfo::WifiNetwork) -> &'static str {
    match n.signal {
        0 | 75.. => "wifi",
        50..=74 => "network_wifi_3_bar",
        25..=49 => "network_wifi_2_bar",
        _ => "network_wifi_1_bar",
    }
}

/// The player's name: by the program that plays where it is known, a browser's app id is a number.
pub fn player() -> Option<String> {
    crate::shell::bar_data::current().player.map(|exe| crate::shell::media_art::app_name(&exe)).or_else(player_name)
}

pub fn battery() -> Option<Option<crate::shell::bar_data::Battery>> {
    crate::shell::bar_data::current().battery
}
