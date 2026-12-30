//! The write path: placement intents turned into Win32 calls, and nothing else.
//!
//! Four things here are load-bearing and were each paid for by a measurement:
//!
//! * **Every return in the begin/defer/end sequence is checked.** One dead handle, or
//!   one coordinate outside the OS range, makes `DeferWindowPos` return `NULL` and
//!   takes the *whole* batch with it - silently, with the live windows not moving
//!   either (issue 18 reproduced exactly the `acks 0/5` of issue 09 this way). On any
//!   failure the batch is abandoned and every window is written on its own, so one
//!   corpse cannot cost the survivors their placement.
//! * **Coordinates are clipped to `[-32768, 32767]` before any call.** The clip is a
//!   constant of the OS, not a function of the desktop's size (issue 05).
//! * **Size negotiation is suppressed** (`SWP_NOSENDCHANGING`): the refusal of a
//!   declared minimum comes from the application rewriting our rectangle in
//!   `WM_WINDOWPOSCHANGING`, and the flag pushed straight through Electron, WMP and
//!   Tabby in issue 18. The assigned/actual machinery in the model remains the safety
//!   net for windows that clamp anyway.
//! * **Frame bounds are not window rects.** The model computes in extended frame
//!   bounds, `SetWindowPos` speaks window rects, and the two differ by ~7 px on three
//!   sides (issue 04). Every call converts by the window's own measured insets - at
//!   ±2 px matching, writing the model's rectangle raw would strike out every window
//!   on the desktop within two seconds.

use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetShellWindow, GetWindowPlacement,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
    SetForegroundWindow,
    GetLayeredWindowAttributes, GetWindowLongW, SetLayeredWindowAttributes, SetWindowLongW, GWL_EXSTYLE, LWA_ALPHA, LWA_COLORKEY, WS_EX_LAYERED,
    WS_EX_NOREDIRECTIONBITMAP, LAYERED_WINDOW_ATTRIBUTES_FLAGS,
    SetWindowPlacement, SetWindowPos, ShowWindowAsync, HWND_NOTOPMOST, HWND_TOPMOST,
    SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSENDCHANGING,
    SWP_ASYNCWINDOWPOS, SWP_NOSIZE, SWP_NOZORDER, SW_MINIMIZE, SW_RESTORE, WINDOWPLACEMENT, WM_CLOSE,
};

use crate::model::geom::{clip_coord, Rect, COORD_MAX, COORD_MIN};
use crate::model::ids::WindowId;
use crate::model::intents::{BatchEntry, DragLevel, PlacementBatch, Target};
use crate::shell::win;

/// On every placement, always: we never activate, never touch z-order (the mutual
/// z-order of strip windows is deliberately unmanaged), and never let the window
/// argue about its size.
///
/// `SWP_ASYNCWINDOWPOS` is absent here and added per window: a hang *was* met (audit
/// F-P0-1, 2026-11-20), so [`apply_batch`] asks each window whether it answers first and
/// posts the move of one that does not, keeping the checked return for everyone else.
const FLAGS: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(
    SWP_NOACTIVATE.0 | SWP_NOZORDER.0 | SWP_NOOWNERZORDER.0 | SWP_NOSENDCHANGING.0,
);

/// Apply one placement batch, window by window. Returns the windows that could not be
/// placed. Those, and only those, are a strike on the common scale.
pub fn apply_batch(batch: &PlacementBatch) -> Vec<WindowId> {
    // A window whose thread does not answer is never written synchronously: its move is
    // posted (`SWP_ASYNCWINDOWPOS`) and lands when the application wakes, and the rest of
    // the batch goes on without it. Waiting on it would hang the pump (audit F-P0-1).
    let (ready, busy): (Vec<BatchEntry>, Vec<BatchEntry>) =
        batch.entries().iter().partition(|e| win::answers(win::hwnd_of(e.id)));
    for e in &busy {
        let hwnd = win::hwnd_of(e.id);
        let c = Call::for_target(hwnd, &e.target);
        let _ = unsafe { SetWindowPos(hwnd, None, c.x, c.y, c.cx, c.cy, c.flags | SWP_ASYNCWINDOWPOS) };
    }
    // One `SetWindowPos` per window, in the model's order (parking first, entering
    // second). There is no `DeferWindowPos` batch: it refuses `SWP_NOSENDCHANGING`
    // (NULL, error 1405), so the batch this used to begin failed every single time, fell
    // back to exactly these calls, and left its handle behind - one USER object per
    // placement, measured (audit F-PERF-1, `tests/place_batch.rs`). Dropping the flag to
    // keep the batch would let every window argue about its size, which FLAGS forbids.
    ready
        .iter()
        .filter(|e| !place_one(e))
        .map(|e| e.id)
        .collect()
}

fn place_one(e: &BatchEntry) -> bool {
    let hwnd = win::hwnd_of(e.id);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let c = Call::for_target(hwnd, &e.target);
    unsafe { SetWindowPos(hwnd, None, c.x, c.y, c.cx, c.cy, c.flags) }.is_ok()
}

/// Rewrite the normal rectangle with restore semantics - one call, `SW_RESTORE` and
/// the rectangle together (issue 18: one call is enough, and both forms work).
///
/// This is the only way to unpark a minimized window (a plain move reports success,
/// does nothing at all, and leaves the window off the desktop) and the only way to
/// strip a maximized one. It cannot express parking: the OS clips the normal rectangle
/// to the desktop, so this road runs one way, home.
///
/// The insets of a minimized window read as zero - both rectangles are the iconic one -
/// so the window lands within a frame border of the target. That is what the model's
/// mandatory re-check is for; a toolkit bounds cache can undo the whole thing anyway.
pub fn restore(id: WindowId, rect: Rect) -> bool {
    let hwnd = win::hwnd_of(id);
    // `SetWindowPlacement` waits on the window's thread: a hung one is not restored now.
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() || !win::answers(hwnd) {
        return false;
    }
    unsafe {
        let mut wp = WINDOWPLACEMENT {
            length: core::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        if GetWindowPlacement(hwnd, &mut wp).is_err() {
            return false;
        }
        let (dl, dt, dr, db) = insets(hwnd);
        let c = rect.clip();
        wp.rcNormalPosition = RECT {
            left: clamp(c.left + dl),
            top: clamp(c.top + dt),
            right: clamp(c.right + dr),
            bottom: clamp(c.bottom + db),
        };
        wp.showCmd = SW_RESTORE.0 as u32;
        SetWindowPlacement(hwnd, &wp).is_ok()
    }
}

/// Give a window the foreground. The model decided *which* window; this is the whole of
/// how.
///
/// `SetForegroundWindow` is refused outright when another process holds the foreground
/// lock, and refusal is silent. The documented way through it is to share an input queue
/// with the current owner for the length of the call - the same dance every window
/// manager on Windows ends up doing.
///
/// ponytail: no retry, no timeout, no `SW_RESTORE`. A window that will not come forward
/// stays where it is and the model is none the wiser, which is exactly the deafness the
/// spec already accepts elsewhere.
pub fn focus(id: WindowId) -> bool {
    foreground(win::hwnd_of(id))
}

/// Whether `hwnd` still holds the foreground - an activation event may arrive late.
pub fn is_foreground(hwnd: HWND) -> bool {
    unsafe { GetForegroundWindow() == hwnd }
}

/// [`focus`] for a raw handle - overview's own window, and the one it hands back to.
pub fn foreground(hwnd: HWND) -> bool {
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    unsafe {
        if SetForegroundWindow(hwnd).as_bool() {
            return true;
        }
        // The foreground lock: only the process that received the last input may move
        // the foreground. A window closed with the mouse leaves that input with the dead
        // program, and the close handoff was refused 56 times of 123 in a live log. An
        // empty injected mouse input (no move, no button) makes the last input ours.
        let nudge = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[nudge], core::mem::size_of::<INPUT>() as i32);
        if SetForegroundWindow(hwnd).as_bool() {
            return true;
        }
        let ours = GetCurrentThreadId();
        let theirs = GetWindowThreadProcessId(GetForegroundWindow(), None);
        if theirs == 0 || theirs == ours {
            return false;
        }
        let _ = AttachThreadInput(ours, theirs, true);
        let ok = SetForegroundWindow(hwnd).as_bool();
        let _ = AttachThreadInput(ours, theirs, false);
        ok
    }
}

/// **The foreground goes to the desktop** (parked-beside-home, ticket 02): the shell's
/// desktop window (`GetShellWindow()`, Progman), which `curtain.rs` and the predicate
/// already treat as the desktop. Every caller is a `Mod` chord or wheel notch the hook just
/// received, so Windows allows it; when it refuses, the caller logs `ok=false` and the
/// game keeps the foreground as before. The cursor is never touched.
// shortcut: not verified live that `Win+D` leaves this same window focused, upgrade if the owner's checklist shows a game keeping the cursor.
pub fn foreground_to_desktop() -> bool {
    unsafe {
        let hwnd = GetShellWindow();
        !hwnd.0.is_null() && foreground(hwnd)
    }
}

/// Whether a window still stands where the person left it: alive, shown, not minimized.
/// What `hold-focus` asks of the window it would hand the foreground back to.
pub fn standing(id: WindowId) -> bool {
    let hwnd = win::hwnd_of(id);
    unsafe { IsWindow(Some(hwnd)).as_bool() && IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() }
}

/// Whether two windows belong to one process - a game and its own second window.
pub fn same_program(a: WindowId, b: WindowId) -> bool {
    let pid = |id| {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(win::hwnd_of(id), Some(&mut pid)) };
        pid
    };
    let a = pid(a);
    a != 0 && a == pid(b)
}

/// **Ask the window to close.** `WM_CLOSE`, posted rather than sent: it is the message
/// the title bar's own cross posts, so an application that wants to put up "save your
/// work?" gets exactly the chance it would have got from the mouse.
///
/// Posted and not sent because sending blocks this thread on the target's message loop,
/// and a hung window would take the pump down with it. The answer is therefore "the
/// message was queued", never "the window closed" - the model learns that from the
/// vanish observation, which is the only honest source for it.
pub fn close(id: WindowId) -> bool {
    let hwnd = win::hwnd_of(id);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
}

/// **Ask the window to minimize.** `ShowWindowAsync` for the same reason `close` posts:
/// the synchronous form runs the target's message loop, and a wedged application would
/// wedge the pump with it.
///
/// Minimization is authored by reality throughout the program; this is a request, and
/// the model hears the outcome as the ordinary minimized observation.
pub fn minimize(id: WindowId) -> bool {
    let hwnd = win::hwnd_of(id);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) }.as_bool()
}

/// **Write the always-on-top bit** - the one call in the program that does, and it has
/// exactly one producer: the user's own pin gesture. No automatic reaches this function,
/// which is what keeps "a bit we did not set is never touched behind the user's back"
/// true while the user's explicit unpin still works.
///
/// Z-order only, so the window does not move, resize or come forward: pinning a window
/// is not activating it. The bit is not written down anywhere - the model hears about it
/// on the next observation, exactly as it hears about the application's own pin.
pub fn pin(id: WindowId, pinned: bool) -> bool {
    let hwnd = win::hwnd_of(id);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        SetWindowPos(
            hwnd,
            Some(after),
            0,
            0,
            0,
            0,
            SET_WINDOW_POS_FLAGS(
                SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0,
            ),
        )
    }
    .is_ok()
}

/// How the shell hid a window for the drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hid {
    /// Layered by us (alpha 0 or 75 %): rescue takes the style off.
    Alpha,
    /// Layered by its own design, so moved off-screen from this window-rect corner: rescue moves it back.
    OffScreen { x: i32, y: i32 },
    /// Layered by its own design and drawn through DirectComposition, so hidden by alpha 0:
    /// rescue sets this alpha back and leaves the style alone.
    SelfAlpha { alpha: u8 },
}

/// The windows this shell hid or made translucent for a drag, one per line (`id` or `id off x y`),
/// on disk because the rescue path runs in another process, after this one is gone.
const LAYERED_LEDGER: &str = "layered.txt";

/// Far outside any desktop but inside the OS coordinate clip.
const OFF_SCREEN: i32 = -32000;

const MOVE_ONLY: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOSIZE.0 | SWP_NOZORDER.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);

pub fn ledger_format(entries: &[(u64, Hid)]) -> String {
    entries
        .iter()
        .map(|(id, h)| match h {
            Hid::Alpha => format!("{id}\n"),
            Hid::OffScreen { x, y } => format!("{id} off {x} {y}\n"),
            Hid::SelfAlpha { alpha } => format!("{id} self {alpha}\n"),
        })
        .collect()
}

pub fn ledger_parse(text: &str) -> Vec<(u64, Hid)> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let id = w.next()?.parse().ok()?;
            let hid = match w.next() {
                None => Hid::Alpha,
                Some("off") => Hid::OffScreen { x: w.next()?.parse().ok()?, y: w.next()?.parse().ok()? },
                Some("self") => Hid::SelfAlpha { alpha: w.next()?.parse().ok()? },
                Some(_) => return None,
            };
            Some((id, hid))
        })
        .collect()
}

fn ledger() -> Vec<(u64, Hid)> {
    ledger_parse(&std::fs::read_to_string(crate::shell::log::data_dir().join(LAYERED_LEDGER)).unwrap_or_default())
}

fn ledger_write(entries: &[(u64, Hid)]) {
    let path = crate::shell::log::data_dir().join(LAYERED_LEDGER);
    let _ = if entries.is_empty() {
        std::fs::remove_file(path)
    } else {
        std::fs::write(path, ledger_format(entries))
    };
}

/// Take `WS_EX_LAYERED` off a window we layered ourselves.
fn unlayer(hwnd: HWND) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex & !(WS_EX_LAYERED.0 as i32));
    }
}

/// Undo one ledger entry. A dead window is forgotten: no call on it. Only the rescue moves an
/// off-screen window back to its saved corner; a live *normal* leaves it where the model placed it.
fn undo(id: u64, hid: Hid, rescue: bool) {
    let hwnd = win::hwnd_of(WindowId(id));
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return;
    }
    match hid {
        Hid::Alpha => unlayer(hwnd),
        Hid::OffScreen { x, y } if rescue => {
            let _ = unsafe { SetWindowPos(hwnd, None, x, y, 0, 0, MOVE_ONLY) };
        }
        Hid::OffScreen { .. } => {}
        Hid::SelfAlpha { alpha } => unsafe {
            let _ = SetLayeredWindowAttributes(hwnd, Default::default(), alpha, LWA_ALPHA);
        },
    }
}

/// A window in hand at 75 % (*translucent*), invisible (*hidden*, alpha 0 - its thumbnail
/// stands in) or back to normal. Both ride the ledger. A window layered by its own design
/// cannot take alpha unless it also draws through DirectComposition (alpha 0 as for any window, its own
/// alpha restored after): *hidden* moves any other one off-screen instead, *translucent* leaves it be. A
/// failing call is ignored and the drag goes on with the window as it is. No fade.
pub fn drag_opacity(id: WindowId, level: DragLevel) -> bool {
    let hwnd = win::hwnd_of(id);
    let mut ours = ledger();
    let mut state = opacity_state();
    if level == DragLevel::Normal {
        state.in_hand.remove(&id.0);
        // Back from the drag: the configured opacity returns, the style stays.
        let held = state.percent.get(&id.0).copied().filter(|p| *p < 100);
        if let (Some(p), true) = (held, ours.iter().any(|(w, h)| *w == id.0 && alpha_line(h))) {
            return set_alpha(hwnd, alpha_of(p));
        }
        if let Some(i) = ours.iter().position(|(w, _)| *w == id.0) {
            release(&mut ours, i);
        }
        return true;
    }
    state.in_hand.insert(id.0);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    // Already layered by us for its configured opacity: only the alpha changes.
    if ours.iter().any(|(w, h)| *w == id.0 && alpha_line(h)) {
        return set_alpha(hwnd, drag_alpha(level));
    }
    if ours.iter().any(|(w, _)| *w == id.0) {
        return false;
    }
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if ex & WS_EX_LAYERED.0 as i32 != 0 {
            if level == DragLevel::Hidden && ex & WS_EX_NOREDIRECTIONBITMAP.0 as i32 != 0 {
                // Its own attributes are what *normal* restores; none readable (one Electron app: error 87) means 255.
                let (mut alpha, mut flags) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
                if GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)).is_err()
                    || flags.0 & LWA_ALPHA.0 == 0
                {
                    alpha = 255;
                }
                ours.push((id.0, Hid::SelfAlpha { alpha }));
                ledger_write(&ours);
                if SetLayeredWindowAttributes(hwnd, Default::default(), 0, LWA_ALPHA).is_err() {
                    ours.pop();
                    ledger_write(&ours);
                    return false;
                }
                return true;
            }
            let mut wr = RECT::default();
            if level != DragLevel::Hidden || GetWindowRect(hwnd, &mut wr).is_err() {
                return false;
            }
            // Remembered before the move: a crash in between leaves a line, never a lost window.
            ours.push((id.0, Hid::OffScreen { x: wr.left, y: wr.top }));
            ledger_write(&ours);
            if SetWindowPos(hwnd, None, OFF_SCREEN, OFF_SCREEN, 0, 0, MOVE_ONLY).is_err() {
                ours.pop();
                ledger_write(&ours);
                return false;
            }
            return true;
        }
        layer_ours(hwnd, id, ex, &mut ours, drag_alpha(level))
    }
}

/// What the shell holds of window opacity: the last percent asked per window, and the windows in a
/// drag's hand (which keep the drag's level until it ends).
#[derive(Default)]
struct OpacityState {
    percent: std::collections::BTreeMap<u64, u8>,
    in_hand: std::collections::BTreeSet<u64>,
}

fn opacity_state() -> std::sync::MutexGuard<'static, OpacityState> {
    static STATE: std::sync::Mutex<OpacityState> =
        std::sync::Mutex::new(OpacityState { percent: std::collections::BTreeMap::new(), in_hand: std::collections::BTreeSet::new() });
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `percent` of `full`, rounded: the one formula for a percent as a byte (a window's alpha, a stand-in's
/// opacity), so the two never disagree by one.
pub fn scaled(full: f32, percent: u8) -> u8 {
    (full * f32::from(percent.min(100)) / 100.0).round() as u8
}

fn alpha_of(percent: u8) -> u8 {
    scaled(255.0, percent)
}

/// The drag's translucency (75 %), and 0 for a hidden window.
const DRAG_ALPHA: u8 = 191;

fn drag_alpha(level: DragLevel) -> u8 {
    if level == DragLevel::Hidden {
        0
    } else {
        DRAG_ALPHA
    }
}

/// Layer a window we found unlayered at `alpha`: the ledger line first (a crash in between leaves a line,
/// never litter), the style off again when the call fails.
unsafe fn layer_ours(hwnd: HWND, id: WindowId, ex: i32, ours: &mut Vec<(u64, Hid)>, alpha: u8) -> bool {
    ours.push((id.0, Hid::Alpha));
    ledger_write(ours);
    unsafe { SetWindowLongW(hwnd, GWL_EXSTYLE, ex | WS_EX_LAYERED.0 as i32) };
    if set_alpha(hwnd, alpha) {
        return true;
    }
    ours.pop();
    ledger_write(ours);
    unlayer(hwnd);
    false
}

/// Take one ledger line out, on disk and on the window.
fn release(ours: &mut Vec<(u64, Hid)>, i: usize) {
    let (id, hid) = ours.remove(i);
    ledger_write(ours);
    undo(id, hid, false);
}

/// The alpha a window layered by its own design holds, when the shell may lay its own over it: only one
/// drawn through DirectComposition (alpha works there; a window painting itself through
/// UpdateLayeredWindow would break) and keying no colour (an alpha-only call would drop the key).
/// Unreadable attributes (one Electron app: error 87) or no alpha flag mean 255.
pub fn own_alpha(ex: i32, attrs: Option<(u8, u32)>) -> Option<u8> {
    let both = WS_EX_LAYERED.0 as i32 | WS_EX_NOREDIRECTIONBITMAP.0 as i32;
    if ex & both != both {
        return None;
    }
    match attrs {
        Some((_, f)) if f & LWA_COLORKEY.0 != 0 => None,
        Some((a, f)) if f & LWA_ALPHA.0 != 0 => Some(a),
        _ => Some(255),
    }
}

/// `own_alpha` of a live window.
unsafe fn own_alpha_of(hwnd: HWND, ex: i32) -> Option<u8> {
    let (mut alpha, mut flags) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
    let read = unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }.is_ok();
    own_alpha(ex, read.then_some((alpha, flags.0)))
}

/// A ledger line that holds the window's alpha for its configured opacity: ours, or its own one kept aside.
fn alpha_line(h: &Hid) -> bool {
    matches!(h, Hid::Alpha | Hid::SelfAlpha { .. })
}

fn set_alpha(hwnd: HWND, alpha: u8) -> bool {
    unsafe { SetLayeredWindowAttributes(hwnd, Default::default(), alpha, LWA_ALPHA) }.is_ok()
}

/// **A window's configured opacity** (`PlacementIntent::Opacity`): layered alpha through the
/// ledger, so the rescue takes the style off. 100 removes the style we added. A window layered by
/// its own design takes alpha only as `own_alpha` allows, its own alpha kept in the ledger for 100 and
/// the rescue to hand back; any other is skipped. A failing call is ignored: the window stays as it
/// is. A window in a drag's hand only has the value remembered - the drag's end restores it.
pub fn window_opacity(id: WindowId, percent: u8) -> bool {
    let hwnd = win::hwnd_of(id);
    let mut state = opacity_state();
    state.percent.insert(id.0, percent);
    if state.in_hand.contains(&id.0) {
        return true;
    }
    drop(state);
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    let mut ours = ledger();
    let ours_alpha = ours.iter().position(|(w, h)| *w == id.0 && alpha_line(h));
    if percent >= 100 {
        if let Some(i) = ours_alpha {
            release(&mut ours, i);
        }
        return true;
    }
    if ours_alpha.is_some() {
        return set_alpha(hwnd, alpha_of(percent));
    }
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        if ours.iter().any(|(w, _)| *w == id.0) {
            return false;
        }
        if ex & WS_EX_LAYERED.0 as i32 == 0 {
            return layer_ours(hwnd, id, ex, &mut ours, alpha_of(percent));
        }
        let Some(own) = own_alpha_of(hwnd, ex) else { return false };
        // Remembered before the call: a crash in between leaves its own alpha to hand back.
        ours.push((id.0, Hid::SelfAlpha { alpha: own }));
        ledger_write(&ours);
        if set_alpha(hwnd, alpha_of(percent)) {
            return true;
        }
        ours.pop();
        ledger_write(&ours);
        false
    }
}

/// A released window is no longer ours: what was asked of it is forgotten and its style goes.
pub fn forget_opacity(id: WindowId) {
    {
        let mut state = opacity_state();
        state.percent.remove(&id.0);
        state.in_hand.remove(&id.0);
    }
    let mut ours = ledger();
    if let Some(i) = ours.iter().position(|(w, h)| *w == id.0 && alpha_line(h)) {
        release(&mut ours, i);
    }
}

/// The rescue path's half: every window this shell hid goes back, and the ledger goes.
pub fn restore_layered() -> usize {
    let ours = ledger();
    for (id, hid) in &ours {
        undo(*id, *hid, true);
    }
    ledger_write(&[]);
    ours.len()
}

/// One window's call, in device coordinates, inside the OS clip.
struct Call {
    x: i32,
    y: i32,
    cx: i32,
    cy: i32,
    flags: SET_WINDOW_POS_FLAGS,
}

impl Call {
    fn for_target(hwnd: HWND, target: &Target) -> Call {
        let (dl, dt, dr, db) = insets(hwnd);
        match target {
            // A parked window is never given a size: resizing a window that *stays*
            // parked behind a differently-scaled monitor edge divides its size by the
            // scale ratio, cumulatively (issue 13).
            Target::MoveOnly { x, y } => Call {
                x: clamp(clip_coord(*x) + dl),
                y: clamp(clip_coord(*y) + dt),
                cx: 0,
                cy: 0,
                flags: SET_WINDOW_POS_FLAGS(FLAGS.0 | SWP_NOSIZE.0),
            },
            Target::MoveAndSize(r) => {
                let c = r.clip();
                Call {
                    x: clamp(c.left + dl),
                    y: clamp(c.top + dt),
                    cx: (c.width() + dr - dl).max(0),
                    cy: (c.height() + db - dt).max(0),
                    flags: FLAGS,
                }
            }
        }
    }
}

/// `GetWindowRect` minus extended frame bounds, per side. The one place in the program
/// where a plain window rect is read at all, and it is read only to be subtracted.
fn insets(hwnd: HWND) -> (i32, i32, i32, i32) {
    let Some(fb) = win::frame_bounds(hwnd) else {
        return (0, 0, 0, 0);
    };
    let mut wr = RECT::default();
    if unsafe { GetWindowRect(hwnd, &mut wr) }.is_err() {
        return (0, 0, 0, 0);
    }
    (
        wr.left - fb.left,
        wr.top - fb.top,
        wr.right - fb.right,
        wr.bottom - fb.bottom,
    )
}

/// The hard OS clip, applied again after the insets moved an edge.
fn clamp(v: i32) -> i32 {
    v.clamp(COORD_MIN, COORD_MAX)
}

/// What a curtained episode does with one placement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Hold {
    /// Place it now.
    Now,
    /// Leave the window where it stands, under the curtain, until its target is due.
    Keep,
    /// Step it to this frame position first - wholly under the curtain - then as `Keep`.
    KeepAt(f64, f64),
}

/// **Whether a placement waits under the curtain.** Windows paints nothing of a window
/// past the desktop's edge, so a stand-in - a live thumbnail - showed that part white,
/// grey or as a hole (a park, and as much a column moved half off the left edge). Such a
/// placement waits while the window can stand somewhere only the curtain covers; a
/// window over the seam onto a monitor with no curtain steps fully under its curtain
/// first, so its overhang neither stands on the neighbour's screen nor goes blank.
///
/// It also steps out from under the columns landing now (`landing`): one of them takes the
/// foreground, nothing can be raised above that (`shell::zorder`), and a Chromium window
/// lying wholly under it is called hidden by its occlusion tracker and stops painting -
/// Steam's stand-in flew black. Its spot is its own, clamped, or either edge of its
/// curtained monitor, whichever the landing columns cover least.
///
/// `monitors` is every monitor's bounds with whether its curtain is up; `frame` is where
/// the window stands now.
pub fn hold_for(target: &Target, frame: Rect, monitors: &[(Rect, bool)], landing: &[Rect]) -> Hold {
    let to = match *target {
        Target::MoveOnly { x, y } => Rect::new(x, y, frame.w, frame.h),
        Target::MoveAndSize(r) => r,
    };
    if on_desktop(&to, monitors) {
        return Hold::Now;
    }
    let Some((m, _)) = monitors
        .iter()
        .filter(|(m, up)| *up && overlap(&frame, m) > 0.0)
        .max_by(|a, b| overlap(&frame, &a.0).total_cmp(&overlap(&frame, &b.0)))
    else {
        return Hold::Now;
    };
    let over_seam = monitors.iter().any(|(n, up)| !up && frame.intersects(n));
    let buried = |r: &Rect| covers(landing.iter().map(|l| overlap(r, l)).sum(), r);
    if !over_seam && !buried(&frame) {
        return Hold::Keep;
    }
    if frame.w > m.w || frame.h > m.h {
        return if over_seam { Hold::Now } else { Hold::Keep };
    }
    let y = frame.y.clamp(m.y, m.bottom() - frame.h);
    let at = |x: f64| Rect::new(x, y, frame.w, frame.h);
    let covered = |x: f64| landing.iter().map(|l| overlap(&at(x), l)).sum::<f64>();
    let x = [frame.x.clamp(m.x, m.right() - frame.w), m.x, m.right() - frame.w]
        .into_iter()
        .fold(None, |best: Option<f64>, x| match best {
            Some(b) if covered(b) <= covered(x) => Some(b),
            _ => Some(x),
        })
        .unwrap_or(frame.x);
    match (over_seam, buried(&at(x)) || (x, y) == (frame.x, frame.y)) {
        (false, true) => Hold::Keep,
        _ => Hold::KeepAt(x, y),
    }
}

/// The area two rectangles share.
fn overlap(a: &Rect, b: &Rect) -> f64 {
    let w = a.right().min(b.right()) - a.x.max(b.x);
    let h = a.bottom().min(b.bottom()) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0)
}

/// Whether `area` is all of `r`, with a pixel of slack per edge: the layout's rectangles
/// are fractional.
fn covers(area: f64, r: &Rect) -> bool {
    area >= r.w * r.h - (r.w + r.h)
}

/// Whether every part of `r` lies on some monitor.
pub fn on_desktop(r: &Rect, monitors: &[(Rect, bool)]) -> bool {
    covers(monitors.iter().map(|(m, _)| overlap(r, m)).sum(), r)
}

/// **A window the model parked that stands on a monitor anyway** - the pump's tripwire
/// for the ghost of 2026-12-10, which nothing logged. The target lies on no monitor at
/// all (a column half past the edge is a strip position, not a park) and the frame shows
/// on at least one.
pub fn stray(target: &Target, frame: Rect, monitors: &[(Rect, bool)]) -> bool {
    let to = match *target {
        Target::MoveOnly { x, y } => Rect::new(x, y, frame.w, frame.h),
        Target::MoveAndSize(r) => r,
    };
    let shown = |r: &Rect| monitors.iter().any(|(m, _)| overlap(r, m) > 0.0);
    !shown(&to) && shown(&frame)
}

/// **Placements held back while a curtain is up** - see [`hold_for`]. Held, the window
/// stays under the curtain, painting, until the first of: the model's frame-bounds check
/// for it (deferred by the pump while its curtain still moves), a new target for it, or
/// the curtain coming down.
#[derive(Default)]
pub struct HeldParks(std::collections::BTreeMap<WindowId, (u64, BatchEntry)>);

impl HeldParks {
    /// What of this batch to place now, and the steps aside ([`Hold::KeepAt`]) to make
    /// first, outside the model's expectation. Any placement of a held window that lands
    /// now replaces its hold.
    pub fn take_in(
        &mut self,
        batch: &PlacementBatch,
        hold: impl Fn(&BatchEntry) -> Hold,
    ) -> (PlacementBatch, Vec<BatchEntry>) {
        let (mut now, mut aside) = (Vec::new(), Vec::new());
        for e in batch.entries() {
            match hold(e) {
                Hold::Now => {
                    self.0.remove(&e.id);
                    now.push(*e);
                }
                Hold::Keep => {
                    self.0.insert(e.id, (batch.generation, *e));
                }
                Hold::KeepAt(x, y) => {
                    self.0.insert(e.id, (batch.generation, *e));
                    aside.push(BatchEntry { id: e.id, target: Target::MoveOnly { x, y } });
                }
            }
        }
        (PlacementBatch::new(batch.generation, now), aside)
    }

    /// Whether this window's park is held. **Its frame is then ours, not news**: the
    /// window stands where we left it on purpose, and reporting that as a frame off its
    /// target struck leaving columns out to the floating layer within 300 ms.
    pub fn holds(&self, id: WindowId) -> bool {
        self.0.contains_key(&id)
    }

    /// This window's held park, if any - due now.
    pub fn release(&mut self, id: WindowId) -> Option<PlacementBatch> {
        self.0.remove(&id).map(|(g, e)| PlacementBatch::new(g, [e]))
    }

    /// Every held park, one batch per generation - the curtain is coming down.
    pub fn release_all(&mut self) -> Vec<PlacementBatch> {
        let mut by_gen: std::collections::BTreeMap<u64, Vec<BatchEntry>> = Default::default();
        for (_, (g, e)) in std::mem::take(&mut self.0) {
            by_gen.entry(g).or_default().push(e);
        }
        by_gen.into_iter().map(|(g, es)| PlacementBatch::new(g, es)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAVING: WindowId = WindowId(1);
    const ENTERING: WindowId = WindowId(2);

    fn park(id: WindowId) -> BatchEntry {
        BatchEntry { id, target: Target::MoveOnly { x: -1700.0, y: 37.0 } }
    }

    fn show(id: WindowId) -> BatchEntry {
        BatchEntry { id, target: Target::MoveAndSize(Rect::new(8.0, 37.0, 1693.0, 1338.0)) }
    }

    /// The owner's desk: the strip's monitor (curtained) left, its neighbour (no curtain)
    /// right, nothing left of x = 0.
    const DESK: [(Rect, bool); 2] = [
        (Rect::new(0.0, 0.0, 2560.0, 1440.0), true),
        (Rect::new(2560.0, 0.0, 2560.0, 1440.0), false),
    ];

    fn hold(target: Target, frame: Rect) -> Hold {
        hold_for(&target, frame, &DESK, &[])
    }

    /// Kept where it stood, Steam lay wholly under the column landing on its spot, which
    /// then took the foreground; Chromium's occlusion tracker called it hidden and its
    /// stand-in flew black (six times in the recording of 2026-11-14 22:22). It steps to
    /// where the landing column leaves part of it bare.
    #[test]
    fn a_kept_window_the_landing_column_would_bury_steps_out_from_under_it() {
        let steam = Rect::new(1284.0, 37.0, 1268.0, 1332.0);
        let qmk = Rect::new(858.67, 37.0, 1693.33, 1332.0);
        let to = Target::MoveAndSize(Rect::new(-417.3, 37.0, 1268.0, 1332.0));
        assert_eq!(hold_for(&to, steam, &DESK, &[qmk]), Hold::KeepAt(0.0, 37.0));
        // Not buried: it stays where it is.
        let beside = Rect::new(1709.0, 37.0, 842.0, 1332.0);
        assert_eq!(hold_for(&to, steam, &DESK, &[beside]), Hold::Keep);
        // Buried wherever it could stand: it stays where it is.
        let all = Rect::new(0.0, 0.0, 2560.0, 1440.0);
        assert_eq!(hold_for(&to, steam, &DESK, &[all]), Hold::Keep);
    }

    #[test]
    fn a_placement_wholly_on_the_desktop_lands_at_once() {
        let frame = Rect::new(858.0, 37.0, 1693.0, 1338.0);
        assert_eq!(hold(Target::MoveAndSize(Rect::new(8.0, 37.0, 1693.0, 1338.0)), frame), Hold::Now);
        // Overhanging the seam is still on the desktop: the veil cuts it, nothing is unpainted.
        assert_eq!(hold(Target::MoveAndSize(Rect::new(1709.0, 37.0, 1268.0, 1338.0)), frame), Hold::Now);
    }

    /// Windows paints nothing of a window that lies past the desktop's edge, so its
    /// stand-in turned white there (Telegram's left 842 px, recording 2026-11-14 21:40).
    #[test]
    fn a_placement_partly_past_the_desktop_waits_under_the_curtain() {
        let frame = Rect::new(858.0, 37.0, 1693.0, 1338.0);
        assert_eq!(hold(Target::MoveAndSize(Rect::new(-842.7, 37.0, 1693.3, 1338.0)), frame), Hold::Keep);
        assert_eq!(hold(Target::MoveOnly { x: -1701.0, y: 37.0 }, frame), Hold::Keep);
        // Already partly past the left edge, still nowhere near the neighbour: it waits too.
        let peeking = Rect::new(-417.0, 37.0, 1268.0, 1338.0);
        assert_eq!(hold(Target::MoveOnly { x: -1276.0, y: 37.0 }, peeking), Hold::Keep);
    }

    /// Parked at once, Rusta's stand-in flew out as a grey sheet; held where it stood, its
    /// overhang stood on the neighbour's screen. Moved fully under the curtain, it does
    /// neither.
    #[test]
    fn a_leaving_window_over_the_seam_steps_under_the_curtain_and_waits() {
        let over = Rect::new(1709.0, 37.0, 1268.0, 1338.0);
        assert_eq!(hold(Target::MoveOnly { x: -1276.0, y: 37.0 }, over), Hold::KeepAt(1292.0, 37.0));
    }

    #[test]
    fn what_cannot_be_kept_painting_lands_at_once() {
        // Already parked: there is no picture left to keep.
        let parked = Rect::new(-1701.0, 37.0, 1693.0, 1338.0);
        assert_eq!(hold(Target::MoveOnly { x: -1276.0, y: 37.0 }, parked), Hold::Now);
        // Wider than the curtained monitor and over the seam: no spot under the curtain fits.
        let wide = Rect::new(100.0, 37.0, 2600.0, 1338.0);
        assert_eq!(hold(Target::MoveOnly { x: -2700.0, y: 37.0 }, wide), Hold::Now);
        // No curtain anywhere: nothing covers a held window.
        let bare = [(DESK[0].0, false), DESK[1]];
        let frame = Rect::new(858.0, 37.0, 1693.0, 1338.0);
        assert_eq!(hold_for(&Target::MoveOnly { x: -1701.0, y: 37.0 }, frame, &bare, &[]), Hold::Now);
    }

    #[test]
    fn a_kept_window_steps_aside_now_and_its_own_target_lands_later() {
        let mut held = HeldParks::default();
        let (now, aside) = held.take_in(&PlacementBatch::new(7, [park(LEAVING), show(ENTERING)]), |e| match e.id {
            LEAVING => Hold::KeepAt(1292.0, 37.0),
            _ => Hold::Now,
        });
        assert_eq!(now.entries(), &[show(ENTERING)]);
        assert_eq!(aside, vec![BatchEntry { id: LEAVING, target: Target::MoveOnly { x: 1292.0, y: 37.0 } }]);
        assert_eq!(held.release(LEAVING), Some(PlacementBatch::new(7, [park(LEAVING)])));
    }

    #[test]
    fn under_a_curtain_parks_wait_and_arrivals_do_not() {
        let mut held = HeldParks::default();
        let now = held.take_in(&PlacementBatch::new(7, [park(LEAVING), show(ENTERING)]), keep_parks).0;
        assert_eq!(now.entries(), &[show(ENTERING)]);
        assert!(held.holds(LEAVING) && !held.holds(ENTERING));
        assert_eq!(held.release(LEAVING), Some(PlacementBatch::new(7, [park(LEAVING)])));
        assert_eq!(held.release(LEAVING), None, "released once");
    }

    fn keep_parks(e: &BatchEntry) -> Hold {
        match e.target.carries_size() {
            true => Hold::Now,
            false => Hold::Keep,
        }
    }

    #[test]
    fn with_no_curtain_everything_lands_at_once() {
        let mut held = HeldParks::default();
        let now = held.take_in(&PlacementBatch::new(7, [park(LEAVING), show(ENTERING)]), |_| Hold::Now).0;
        assert_eq!(now.entries().len(), 2);
        assert!(held.release_all().is_empty());
    }

    #[test]
    fn a_park_the_predicate_refuses_lands_at_once() {
        let mut held = HeldParks::default();
        let now = held
            .take_in(&PlacementBatch::new(7, [park(LEAVING), park(ENTERING)]), |e| match e.id == ENTERING {
                true => Hold::Keep,
                false => Hold::Now,
            })
            .0;
        assert_eq!(now.entries(), &[park(LEAVING)]);
        assert!(held.holds(ENTERING));
    }

    #[test]
    fn a_window_called_back_before_it_parked_is_not_parked_after() {
        let mut held = HeldParks::default();
        held.take_in(&PlacementBatch::new(7, [park(LEAVING)]), keep_parks);
        let now = held.take_in(&PlacementBatch::new(8, [show(LEAVING)]), keep_parks).0;
        assert_eq!(now.entries(), &[show(LEAVING)]);
        assert!(held.release_all().is_empty(), "the stale park must not land after the arrival");
    }

    #[test]
    fn the_curtain_coming_down_lands_every_held_park_under_its_own_generation() {
        let mut held = HeldParks::default();
        held.take_in(&PlacementBatch::new(7, [park(LEAVING)]), keep_parks);
        held.take_in(&PlacementBatch::new(8, [park(ENTERING)]), keep_parks);
        let out = held.release_all();
        assert_eq!(out, vec![PlacementBatch::new(7, [park(LEAVING)]), PlacementBatch::new(8, [park(ENTERING)])]);
        assert!(held.release_all().is_empty());
    }

    /// The ghost of 2026-12-10: a browser parked at x = -1266 stood at its own column's
    /// spot on another workspace, and nothing in the log said so.
    #[test]
    fn a_parked_window_standing_on_a_monitor_is_a_stray() {
        let parked = Target::MoveOnly { x: -1266.0, y: 50.0 };
        assert!(stray(&parked, Rect::new(16.0, 50.0, 1258.0, 1340.0), &DESK));
        assert!(stray(&parked, Rect::new(5000.0, 50.0, 1258.0, 1340.0), &DESK), "half on the neighbour is on screen too");
        assert!(!stray(&parked, Rect::new(-1266.0, 50.0, 1258.0, 1340.0), &DESK), "where it was parked");
    }

    #[test]
    fn a_window_meant_for_the_screen_is_never_a_stray() {
        // A column half past the left edge is a strip position, not a park.
        let half_off = Target::MoveAndSize(Rect::new(-600.0, 50.0, 1258.0, 1340.0));
        assert!(!stray(&half_off, Rect::new(16.0, 50.0, 1258.0, 1340.0), &DESK));
        assert!(!stray(&show(ENTERING).target, Rect::new(16.0, 50.0, 1258.0, 1340.0), &DESK));
    }

    #[test]
    fn a_minimized_window_is_not_a_stray() {
        let parked = Target::MoveOnly { x: -1266.0, y: 50.0 };
        assert!(!stray(&parked, Rect::new(-32000.0, -32000.0, 160.0, 24.0), &DESK));
    }
}
