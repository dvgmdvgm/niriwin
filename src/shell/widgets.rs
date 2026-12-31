//! **The one widget painter** (one-shell): every widget on every edge is drawn by the Amber look in
//! [`preset`], in the form [`crate::model::shell_slots`] gives it for the edge's orientation. This
//! module holds what that look and the drawers share: the workspaces a widget shows, a program's
//! icon, the clock, the status glyphs.

use crate::model::bar::{BarSnapshot, Pill};
use crate::model::bar_widgets::{Kind, Widget};
use crate::model::frame::Box2;
use crate::shell::bar_data::Data;
use crate::shell::frame::gfx;
use crate::shell::paint::Kit;

pub mod preset;

/// The workspaces a plain Workspaces widget shows: all of them, or the page of its own count that
/// holds the active one. The first is the page's place in the snapshot.
pub(crate) fn visible<'a>(snap: &'a BarSnapshot, w: &Widget) -> (usize, &'a [Pill]) {
    let Some(n) = w.workspaces.map(|n| (n as usize).max(1)) else { return (0, &snap.pills) };
    let first = snap.pills.iter().position(|p| p.active).unwrap_or(0) / n * n;
    (first, &snap.pills[first.min(snap.pills.len())..(first + n).min(snap.pills.len())])
}

/// The text of a widget that is only a glyph on a vertical edge: its drawer shows it.
pub fn icon_only_text(kind: Kind, d: &crate::shell::bar_data::Data) -> String {
    match kind {
        Kind::Media => match &d.media {
            Some(Some(m)) => format!("{} - {}", m.title, m.artist),
            _ => "No media".into(),
        },
        Kind::Sysmon => format!("CPU {}  RAM {}", pct(d.cpu), pct(d.ram)),
        Kind::Keyboard => d.layout.clone().unwrap_or_else(|| "--".into()),
        _ => String::new(),
    }
}

fn pct(v: Option<f32>) -> String {
    v.map_or("--".into(), |v| format!("{v:.0}%"))
}

/// A program's icon centred in `cell` (19 logical px), or a window glyph while it has none.
pub fn program_icon(kit: &Kit, scale: f32, exe: Option<&str>, cell: Box2, ink: u32) {
    let size = 19.0 * scale;
    let (cx, cy) = ((cell.l + cell.r) / 2.0, (cell.t + cell.b) / 2.0);
    if let Some(exe) = exe {
        if let Some((w, h, bgra)) = crate::shell::icons::icon_for(exe) {
            kit.icon(cx - size / 2.0, cy - size / 2.0, size, &exe.to_lowercase(), w, h, &bgra);
            return;
        }
    }
    gfx::icon_ex(kit, "web_asset", cx, cy, 13.0 * 4.0 / 3.0 * scale, ink, 1.0, true);
}

/// The hour and the minute, two digits each.
pub fn clock() -> (String, String) {
    let t = crate::shell::frame::local_time();
    (format!("{:02}", t.hour), format!("{:02}", t.minute))
}

pub fn network_icon(d: &Data) -> &'static str {
    match (&d.wifi, &d.network) {
        (_, Some(Some(_))) => "wifi",
        // No wireless network, but traffic: a cable.
        _ if d.down.is_some() => "lan",
        _ => "wifi_off",
    }
}

pub fn bluetooth_icon(d: &Data) -> &'static str {
    match d.bluetooth {
        Some(Some(true)) => "bluetooth",
        _ => "bluetooth_disabled",
    }
}

pub fn battery_icon(d: &Data) -> &'static str {
    match &d.battery {
        Some(Some(b)) if b.charging => "battery_charging_full",
        Some(Some(b)) => match b.percent {
            90..=100 => "battery_full",
            75..=89 => "battery_6_bar",
            60..=74 => "battery_5_bar",
            45..=59 => "battery_4_bar",
            30..=44 => "battery_3_bar",
            15..=29 => "battery_2_bar",
            _ => "battery_1_bar",
        },
        // A desktop: the power mode stands in, as in caelestia.
        _ => crate::shell::frame::drawers_paint::power_mode_icon(),
    }
}

/// What the status widget shows that comes from readings, as one number: a change is a repaint.
pub fn signature() -> u64 {
    use std::hash::{Hash, Hasher};
    let d = crate::shell::bar_data::current();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (network_icon(&d), bluetooth_icon(&d), battery_icon(&d)).hash(&mut h);
    let sky = crate::shell::frame::sys_link::weather().map(|w| (w.temp.round() as i32, w.icon, w.description));
    (sky, crate::shell::frame::notifs::list().iter().filter(|n| !n.leaving).count()).hash(&mut h);
    h.finish()
}

