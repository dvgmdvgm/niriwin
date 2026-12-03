//! The frame's side of the notification area: the tray host's icons as the bar draws
//! them, and clicks sent back through it.

use crate::shell::frame::Button;
use crate::shell::tray_host::{self, TrayButton};

/// The tray's icons as the shell shows them: key, program (`tray_place::name`), the icon's own
/// list name (`tray_place::entry`), tooltip, pixels.
#[derive(Clone)]
pub struct TrayItem {
    pub key: u64,
    pub program: String,
    pub entry: String,
    pub tip: String,
    pub bgra: Option<(u32, u32, std::sync::Arc<Vec<u8>>)>,
}

/// Start hosting the notification area (the frame is the shell now).
pub fn start() {
    if !tray_host::running() {
        tray_host::start(changed);
    }
}

pub fn stop() {
    if tray_host::running() {
        tray_host::stop();
    }
}

fn changed() {
    // From the tray thread: the balloons become notifications, the bar repaints.
    for b in tray_host::take_balloons() {
        let app = tray_host::icons().into_iter().find(|i| i.key == b.key).map(|i| i.exe).unwrap_or_default();
        crate::shell::frame::notifs::push(app_name(&app), b.title, b.text);
    }
    // A tooltip that changed is not on screen; only the icons, their pictures and their
    // order are. Programs that rewrite their tip every second cost nothing.
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for i in tray_host::icons() {
        (i.key, i.hidden).hash(&mut h);
        // The pixels, not the upload: a program re-sending the same icon changes nothing.
        if let Some(b) = &i.bgra {
            b.2.hash(&mut h);
        }
    }
    let sig = h.finish();
    static SEEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if SEEN.swap(sig, std::sync::atomic::Ordering::Relaxed) != sig {
        crate::shell::frame::trace("repaint: tray");
        crate::shell::frame::repaint_all();
    }
}

fn app_name(exe: &str) -> String {
    std::path::Path::new(exe).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string()
}

/// Icons standing in for the host's (test seam, like `fix_clock`): `None` goes back to the host.
static FIXED: std::sync::Mutex<Option<Vec<TrayItem>>> = std::sync::Mutex::new(None);

pub fn fix_items(items: Option<Vec<TrayItem>>) {
    *FIXED.lock().unwrap_or_else(|e| e.into_inner()) = items;
}

/// The tray settings in force (`[frame]`'s lists), kept here because the bar paints under the
/// frame's state lock.
static TRAY: std::sync::Mutex<Option<crate::model::tray_place::Tray>> = std::sync::Mutex::new(None);

pub fn set_tray(t: crate::model::tray_place::Tray) {
    *TRAY.lock().unwrap_or_else(|e| e.into_inner()) = Some(t);
}

fn tray() -> crate::model::tray_place::Tray {
    TRAY.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

/// Every icon, in the remembered order (`tray-order`), the unlisted after in the host's.
pub fn items() -> Vec<TrayItem> {
    let order = tray().order;
    let mut items = hosted();
    items.sort_by_key(|i| crate::model::tray_place::rank(&order, &i.entry));
    items
}

/// The icons a Tray widget in `mode` puts in the bar, in order.
pub fn shown(mode: crate::model::tray_place::Mode) -> Vec<TrayItem> {
    let t = tray();
    items().into_iter().filter(|i| t.place_in(mode, &i.entry) == crate::model::tray_place::Place::Bar).collect()
}

fn hosted() -> Vec<TrayItem> {
    if let Some(fixed) = FIXED.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return fixed;
    }
    tray_host::icons()
        .into_iter()
        .filter(|i| !i.hidden)
        .map(|i| TrayItem {
            key: i.key,
            program: crate::model::tray_place::name(&i.exe),
            entry: crate::model::tray_place::entry(&i.exe, &i.id),
            tip: i.tip,
            bgra: i.bgra,
        })
        .collect()
}

/// The tooltip of an icon, for its popout.
pub fn tip(key: u64) -> Option<(String, String)> {
    tray_host::icons().into_iter().find(|i| i.key == key).map(|i| (i.tip, app_name(&i.exe)))
}

/// A click at (`x`, `y`) of the monitor at `origin` on the icon `key`.
pub fn click(key: u64, button: Button, x: f32, y: f32) {
    let b = match button {
        Button::Left => TrayButton::Left,
        Button::Right => TrayButton::Right,
        Button::Middle => TrayButton::Middle,
    };
    let mut p = windows::Win32::Foundation::POINT::default();
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) };
    let _ = (x, y);
    tray_host::click(key, b, p.x, p.y);
}
