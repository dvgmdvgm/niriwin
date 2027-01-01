//! The one z-order write the program makes: the floating layer, raised or sunken.
//!
//! Everything here is mechanism; the decision (who is in the layer, and whether it is
//! up or down) was taken in [`crate::model::floating`]. Three facts carry the file, and
//! the first two were **measured on the live desktop**, not read anywhere:
//!
//! * **`HWND_TOP` does not work on a foreign window.** With the foreground held by
//!   somebody else, `SetWindowPos(hwnd, HWND_TOP, …)` returns `TRUE` and moves nothing -
//!   the same silent refusal `SetForegroundWindow` gives, and `AttachThreadInput` does
//!   not buy it either (measured: a window at the bottom of a 40-window stack stayed
//!   there). Inserting **after a named window** is not restricted and does work, so a
//!   raise is spelled "put this directly above whatever is at the top of the ordinary
//!   band". `HWND_BOTTOM` is not restricted either, so sinking is one call and always
//!   lands.
//!
//!   **The active window is the ceiling.** The same measurement, one window further:
//!   nothing this program can call puts a float above the window that currently holds
//!   the foreground, and that is a bound of the platform, not of this file. Raising is
//!   therefore best-effort, and the two ways past it were both refused long before this
//!   ticket: writing `WS_EX_TOPMOST` onto a float **from here** is an automatic changing
//!   foreign state that would survive our own crash with nobody left to undo it (issue
//!   15), and taking the foreground back is stealing focus the user gave to something
//!   else. The ceiling is bypassed instead of fought, and only on the user's own say-so:
//!   the pin gesture puts a window in the always-on-top band, which is a separate range
//!   above this one, and `shell::place::pin` is the only call that writes the bit.
//! * **The anchor must not be a topmost window.** "If `hWndInsertAfter` is a topmost
//!   window, the window being positioned becomes a topmost window" - that would write
//!   `WS_EX_TOPMOST` onto one of our floats and leave it there after a crash. The
//!   anchor is therefore the first visible window *without* that bit.
//! * **Only the windows the model named are touched.** The mutual z-order of strip
//!   windows is deliberately unmanaged, and every ordinary placement carries
//!   `SWP_NOZORDER` (`shell::place`). An always-on-top window never reaches [`apply`] at
//!   all: `HWND_BOTTOM` strips the bit, and nobody could put it back. That is also why
//!   sinking a pinned window is not refused anywhere - it is not expressible.

use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetTopWindow, GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindow,
    IsWindowVisible, SetWindowPos, GWL_EXSTYLE, GW_HWNDNEXT, HWND_BOTTOM, HWND_TOPMOST, SET_WINDOW_POS_FLAGS,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
};

use crate::model::attrs::WS_EX_TOPMOST;
use crate::model::ids::WindowId;
use crate::shell::win;

/// **The program's own always-on-top windows, lowest first** (ADR 0027): which of two lies over the other is
/// written here and nowhere else. `HWND_TOPMOST` by hand means "over everything of ours too", and whoever said
/// it last won: a tab strip that moved came out over an open dashboard.
///
/// A tab strip and the focus ring at rest are not here: they belong to a window, and lie right under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    /// The empty windows that hold an edge's space.
    Edge,
    /// The live copy of the desktop while things move, and the ring and the tab strips on it.
    Curtain,
    Flight,
    Strip,
    Overview,
    /// The shell: its bands and whatever comes out of them.
    Shell,
    /// What is in the hand over the overview.
    Carried,
    Flash,
    /// Key tips and the sheet of chords: they name what is under them.
    Sheet,
    Menu,
    Picker,
}

/// Every window that was ever given a tier and is still there.
static TIERS: Mutex<Vec<(isize, Tier)>> = Mutex::new(Vec::new());

/// **A window of `tier` goes to its place in the stack**, and to `at` on the screen (`None`: it stays where it is).
/// It lands right under the lowest of our higher windows that it touches, so nothing is over them for even a
/// frame; with none of those there, at the top of the band. To be shown, hand in `SWP_SHOWWINDOW`: a hidden
/// window shown by a call of its own goes to the top of the band (measured, `seam.rs`).
pub fn put(hwnd: HWND, tier: Tier, at: Option<Place>, flags: SET_WINDOW_POS_FLAGS) {
    let (x, y, w, h) = at.unwrap_or_default();
    let flags = flags | SWP_NOACTIVATE | if at.is_none() { SWP_NOMOVE | SWP_NOSIZE } else { SET_WINDOW_POS_FLAGS(0) };
    unsafe {
        // The window above may be gone by now: this one still has to get where it goes.
        if SetWindowPos(hwnd, Some(slot(hwnd, tier, at)), x, y, w, h, flags).is_err() {
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, w, h, flags);
        }
    }
}

fn slot(hwnd: HWND, tier: Tier, at: Option<Place>) -> HWND {
    let mut tiers = TIERS.lock().unwrap_or_else(|e| e.into_inner());
    let me = hwnd.0 as isize;
    tiers.retain(|(h, _)| *h != me && unsafe { IsWindow(Some(HWND(*h as *mut _))) }.as_bool());
    tiers.push((me, tier));
    let rect = |h: HWND| {
        let mut r = RECT::default();
        unsafe { GetWindowRect(h, &mut r) }.ok().map(|()| (r.left, r.top, r.right - r.left, r.bottom - r.top))
    };
    let Some(at) = at.or_else(|| rect(hwnd)) else { return HWND_TOPMOST };
    let mut band = Vec::new();
    let mut cur = unsafe { GetTopWindow(None) }.ok();
    while let Some(h) = cur {
        if unsafe { IsWindowVisible(h) }.as_bool() {
            if unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST == 0 {
                break;
            }
            if let Some((_, t)) = tiers.iter().find(|(x, _)| *x == h.0 as isize) {
                band.extend(rect(h).map(|r| (h.0 as isize, *t, r)));
            }
        }
        cur = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok();
    }
    lowest_over(&band, me, tier, at).map_or(HWND_TOPMOST, |h| HWND(h as *mut core::ffi::c_void))
}

/// A rectangle as `SetWindowPos` has it: x, y, w, h.
type Place = (i32, i32, i32, i32);

/// The lowest window of `band` (ours, top first) that has to stay over `me`, a window of `tier` at `at`.
pub fn lowest_over(band: &[(isize, Tier, Place)], me: isize, tier: Tier, at: Place) -> Option<isize> {
    let meets = |r: Place| r.0 < at.0 + at.2 && at.0 < r.0 + r.2 && r.1 < at.1 + at.3 && at.1 < r.1 + r.3;
    band.iter().rev().find(|(h, t, r)| *h != me && *t > tier && meets(*r)).map(|(h, ..)| *h)
}

/// Z-order only: nothing moves, nothing resizes, nothing is activated, and an owner
/// chain is not dragged along with the window.
const FLAGS: SET_WINDOW_POS_FLAGS =
    SET_WINDOW_POS_FLAGS(SWP_NOMOVE.0 | SWP_NOSIZE.0 | SWP_NOACTIVATE.0 | SWP_NOOWNERZORDER.0);

/// Put the layer where the model says it belongs. Returns how many windows were
/// actually written - **zero when the layer is already there**, which is what lets the
/// model re-assert it as often as it likes without disturbing anything.
pub fn apply(floats: &[WindowId], sunken: bool) -> usize {
    if sunken {
        return floats
            .iter()
            .filter(|id| place(win::hwnd_of(**id), HWND_BOTTOM))
            .count();
    }
    let band = ordinary_band();
    // In the band's own order, so what the user's clicks left on top of what inside the
    // layer survives being raised as a whole (MRU is Windows', not ours).
    let ours: Vec<HWND> = band
        .iter()
        .filter(|h| floats.iter().any(|id| win::hwnd_of(*id) == **h))
        .copied()
        .collect();
    if ours.is_empty() {
        return 0;
    }
    // Already the top of the band: nothing to write, and writing anyway would flatten
    // the layer's own order for no reason.
    if band.iter().take(ours.len()).all(|h| ours.contains(h)) {
        return 0;
    }
    // Top-most of ours first, each inserted directly **below** the previous one (that is
    // what `hWndInsertAfter` means), so the layer arrives in the order it already had.
    // Going bottom-most first, as this once did, turned the layer upside down.
    let mut anchor = band[0];
    let mut done = 0;
    for hwnd in ours {
        if hwnd != anchor && place(hwnd, anchor) {
            done += 1;
        }
        anchor = hwnd;
    }
    done
}

fn place(hwnd: HWND, after: HWND) -> bool {
    if !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return false;
    }
    // A hung window's z-order is posted, never waited for (audit F-P0-1).
    let flags = if crate::shell::win::answers(hwnd) { FLAGS } else { FLAGS | windows::Win32::UI::WindowsAndMessaging::SWP_ASYNCWINDOWPOS };
    unsafe { SetWindowPos(hwnd, Some(after), 0, 0, 0, 0, flags) }.is_ok()
}

/// Registration order for a set of curtain participants: **deepest first**.
///
/// `depths` are the participants' positions in [`ordinary_band`] - `0` is the top - in
/// the participants' own order, and the result is their indices, deepest first. DWM
/// composes thumbnails in the order they were registered, so registering by this order
/// is what gives a stand-in the depth its window actually has; a float, which the model
/// appends last among the participants, otherwise spends the whole episode drawn in
/// front of everything.
///
/// A window the band does not hold is `0`: the band excludes exactly the always-on-top
/// ones, and above the band is where a pinned window belongs. The sort is stable, so
/// ties keep the order the model sent them in.
pub fn deepest_first(depths: &[usize]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..depths.len()).collect();
    order.sort_by_key(|i| std::cmp::Reverse(depths[*i]));
    order
}

/// **Would a stand-in standing still swallow the whole crossing behind it?** The one
/// question that decides whether a still strip stand-in is sunk to the bottom of the
/// stack or keeps the depth the desktop gave it (`shell::curtain::retarget`).
///
/// Moving a column swaps it with its neighbour while the viewport follows it: the pilot
/// stands still on screen and the neighbour travels across it. Its own depth - the top,
/// it holds the foreground - is what the user wants to see, the strip passing underneath.
/// The exception is the column that fills the screen, which leaves nowhere for the
/// traveller to be seen at all; that one is sunk, which is the whole reason this rule
/// exists.
///
/// ponytail: a tenth of the work area stands for "the gaps and margins around a
/// full-width column, whatever they are set to". Sharpen it to the real layout area only
/// if a column at nine tenths of the screen is ever a case somebody meets.
pub fn hides_the_crossing(still_width: f64, work_width: f64) -> bool {
    still_width >= 0.9 * work_width
}

/// The **ordinary** band, top of the z-order first: every visible top-level window that
/// is not somebody's always-on-top **and not one of ours**. The topmost ones are skipped
/// for two reasons at once - they are above us by definition, and inserting after one of
/// them would make our window topmost too (documented), which is the one thing this file
/// may never do.
///
/// Our own are skipped because the band answers "where is this window in the stack" about
/// the *desktop*, and every window this program owns is a decoration of it: the focus ring
/// sits in the band at rest (`shell::curtain::show_ring`), and anchoring the floating layer
/// after it would push the layer under the very ring the ring is drawn beneath.
///
/// Public because the curtain reads the same list for the same fact - the real depth of
/// a window - rather than growing a second answer to it.
pub fn ordinary_band() -> Vec<HWND> {
    let mut out = Vec::with_capacity(128);
    let us = unsafe { GetCurrentProcessId() };
    let Ok(mut hwnd) = (unsafe { GetTopWindow(None) }) else {
        return out;
    };
    loop {
        let mut pid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        if pid != us
            && unsafe { IsWindowVisible(hwnd) }.as_bool()
            && unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST == 0
        {
            out.push(hwnd);
        }
        match unsafe { GetWindow(hwnd, GW_HWNDNEXT) } {
            Ok(next) => hwnd = next,
            Err(_) => return out,
        }
    }
}
