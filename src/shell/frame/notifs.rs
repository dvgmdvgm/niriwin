//! **The frame's notifications** (caelestia's `modules/notifications`): cards in the
//! top-right corner that slide in from the right, time out after five seconds unless the
//! pointer is on them, expand to show their whole text, and go on a click of their close
//! button, a middle click, or a sideways drag. What arrives: the balloons of the programs
//! in the notification area, and the program's own messages.

use std::sync::Mutex;

use crate::model::ease::{Anim, Motion, EMPHASIZED, EMPHASIZED_DECEL};

pub const TIMEOUT_MS: f64 = 5000.0;
const ENTER: Motion = Motion { ms: 500.0, curve: EMPHASIZED_DECEL };
const LEAVE: Motion = Motion { ms: 400.0, curve: EMPHASIZED };

#[derive(Clone, Debug)]
pub struct Notif {
    pub id: u64,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub born: f64,
    pub until: f64,
    pub expanded: bool,
    /// 1 off to the right .. 0 in place; 2 leaving.
    pub x: Anim,
    pub leaving: bool,
    /// Pixels the hand has dragged it sideways.
    pub drag: f32,
}

static LIST: Mutex<Vec<Notif>> = Mutex::new(Vec::new());
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

fn lock() -> std::sync::MutexGuard<'static, Vec<Notif>> {
    LIST.lock().unwrap_or_else(|e| e.into_inner())
}

static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether notifications are taken: a layout is on and its notifications drawer is.
pub fn set_on(on: bool) {
    ON.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub fn taken() -> bool {
    ON.load(std::sync::atomic::Ordering::Relaxed)
}

/// A new notification.
pub fn push(app: String, summary: String, body: String) {
    if !ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    push_always(app, summary, body);
}

/// A new notification, whether or not the frame is on (offscreen shots).
pub fn push_always(app: String, summary: String, body: String) {
    let now = crate::shell::frame::now_ms();
    let scale = crate::shell::frame::state().settings.anim_scale;
    let mut x = Anim::new(1.0, ENTER).with_scale(scale);
    x.go(0.0, now);
    let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    lock().insert(0, Notif { id, app, summary, body, born: now, until: now + TIMEOUT_MS, expanded: false, x, leaving: false, drag: 0.0 });
    crate::shell::frame::repaint_all();
}

/// Every card gone at once (test seam: one shot must not inherit another's).
pub fn clear() {
    lock().clear();
}

pub fn list() -> Vec<Notif> {
    lock().clone()
}

pub fn dismiss(id: u64) {
    let now = crate::shell::frame::now_ms();
    if let Some(n) = lock().iter_mut().find(|n| n.id == id) {
        n.leaving = true;
        n.x.go_with(2.0, LEAVE, now);
    }
    crate::shell::frame::repaint_all();
}

pub fn set_drag(id: u64, dx: f32) {
    if let Some(n) = lock().iter_mut().find(|n| n.id == id) {
        n.drag = dx;
        n.until = n.until.max(crate::shell::frame::now_ms() + TIMEOUT_MS);
    }
}

pub fn toggle_expand(id: u64) {
    if let Some(n) = lock().iter_mut().find(|n| n.id == id) {
        n.expanded = !n.expanded;
        n.until = n.until.max(crate::shell::frame::now_ms() + TIMEOUT_MS);
    }
    crate::shell::frame::repaint_all();
}

/// Time passes: while one card is under the pointer all keep their time (one that left would move the rest
/// from under a click), expired ones leave, gone ones are dropped.
pub fn tick(now: f64, hovered: Option<u64>) {
    let mut l = lock();
    for n in l.iter_mut() {
        if hovered.is_some() && !n.leaving {
            n.until = n.until.max(now + 1000.0);
        } else if !n.leaving && now >= n.until {
            n.leaving = true;
            n.x.go_with(2.0, LEAVE, now);
        }
    }
    l.retain(|n| !(n.leaving && !n.x.running(now)));
}

pub fn moving(now: f64) -> bool {
    lock().iter().any(|n| n.x.running(now))
}

pub fn next_deadline() -> Option<f64> {
    lock().iter().filter(|n| !n.leaving).map(|n| n.until).reduce(f64::min)
}

/// "now", "5m", "2h".
pub fn age(born: f64, now: f64) -> String {
    let s = ((now - born) / 1000.0).max(0.0) as u64;
    match s {
        0..=59 => "now".to_string(),
        60..=3599 => format!("{}m", s / 60),
        _ => format!("{}h", s / 3600),
    }
}
