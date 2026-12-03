//! **The corners the user actually sees, window by window.** Decided in two layers, the
//! first exact and the second only a correction:
//!
//! 1. **What DWM was told.** Every window's `DWMWA_WINDOW_CORNER_PREFERENCE` can be read
//!    back, and DWM's default for `DEFAULT` follows the style: a window with a frame
//!    (caption or sizing border) is rounded, a bare popup is not, a maximized one never is.
//!    Measured on Windows 11 with one window switched through the styles; layered windows
//!    round like any other. Windows 10 has no such attribute: the read fails, and square
//!    is the answer. This layer knows nothing of colours, so a dark program on a dark
//!    desktop is answered as surely as a bright one.
//! 2. **What the screen shows**, where DWM's word is not the whole story: a patch
//!    (Windhawk and the like) that makes DWM ignore what it was told, or a program that
//!    paints its own corners (a borderless WPF window drawn rounded). The composed pixel
//!    one in from the corner is compared with the window's own content beside it; only a
//!    clear answer counts, never one from a window still opening, and never one the ring
//!    itself is lying over (the caller reads only where the ring is not).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::model::config::CornerShape;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC, CLR_INVALID};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetWindowLongW, IsIconic, IsWindowVisible, IsZoomed, WindowFromPoint, GA_ROOT, GWL_EXSTYLE,
    GWL_STYLE, WS_CAPTION, WS_EX_NOREDIRECTIONBITMAP, WS_THICKFRAME,
};

/// Windows 11's own top-level radius, in DIP.
const ROUND: f32 = 8.0;
/// `DWMWCP_ROUNDSMALL`'s radius, in DIP.
const SMALL: f32 = 4.0;
/// A window this young may still be playing DWM's opening animation, which shows the
/// backdrop at every corner; its pixels are not read yet.
const OPENING: Duration = Duration::from_millis(600);

/// Whether DWM honours what it is told about corners: 0 unknown (assume yes), 1 yes,
/// 2 no - a patch squares every window. Learned from windows DWM was told to round.
static DWM_SQUARES: AtomicU8 = AtomicU8::new(0);

struct Window {
    first_seen: Instant,
    /// The screen's clear answer for this window, when it contradicted or confirmed DWM.
    seen: Option<bool>,
}

static WINDOWS: Mutex<Option<HashMap<isize, Window>>> = Mutex::new(None);

fn with<T>(hwnd: HWND, f: impl FnOnce(&mut Window) -> T) -> T {
    let mut all = WINDOWS.lock().unwrap();
    let w = all
        .get_or_insert_with(HashMap::new)
        .entry(hwnd.0 as isize)
        .or_insert_with(|| Window { first_seen: Instant::now(), seen: None });
    f(w)
}

/// What DWM was told, as a radius in DIP: layer 1 alone.
fn told(hwnd: HWND) -> f32 {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE};
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            return 0.0;
        }
        let mut pref = 0i32;
        let read = DwmGetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &mut pref as *mut _ as *mut _, 4);
        if read.is_err() {
            return 0.0;
        }
        let framed = GetWindowLongW(hwnd, GWL_STYLE) as u32 & (WS_CAPTION.0 | WS_THICKFRAME.0) != 0;
        match pref {
            1 => 0.0,
            2 => ROUND,
            3 => SMALL,
            _ if framed => ROUND,
            _ => 0.0,
        }
    }
}

/// The radius the ring should hug around this window, in DIP: the screen's own answer for
/// this window if it gave one, else what DWM was told - squared off when DWM is known to
/// square everything.
/// shortcut: a window the screen saw rounded against DWM's word gets 8 DIP; a custom
/// radius would need the arc measured along the top row.
pub fn radius_of(hwnd: HWND) -> f32 {
    let told = told(hwnd);
    match with(hwnd, |w| w.seen) {
        Some(false) => 0.0,
        Some(true) => if told > 0.0 { told } else { ROUND },
        None if DWM_SQUARES.load(Ordering::Relaxed) == 2 => 0.0,
        None => told,
    }
}

/// Read this window's corner on screen, the caller vouching that no ring of ours lies on
/// it. A clear answer is kept for this window and, from a window DWM was told to round,
/// also says whether DWM honours that at all. Returns the read (`None`: unclear, or the
/// window is still opening).
pub fn look(hwnd: HWND) -> Option<bool> {
    if with(hwnd, |w| w.first_seen.elapsed()) < OPENING {
        return None;
    }
    let round = probe(hwnd)?;
    with(hwnd, |w| w.seen = Some(round));
    vote(hwnd, round);
    Some(round)
}

/// One window's clear read, as a vote on whether DWM squares everything. Windows that
/// render with no redirection surface (Chromium's DirectComposition windows) are left out:
/// one was seen square while DWM had been told to round it, with no patch installed.
fn vote(hwnd: HWND, round: bool) {
    let direct = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
    if told(hwnd) > 0.0 && !direct {
        DWM_SQUARES.store(if round { 1 } else { 2 }, Ordering::Relaxed);
    }
}

/// At start-up, before any ring of ours exists: the first window DWM was told to round and
/// whose corner reads clearly says whether DWM honours that. Returns a line for the log.
pub fn sense() -> &'static str {
    unsafe extern "system" fn visit(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
        if told(hwnd) > 0.0 {
            if let Some(round) = probe(hwnd) {
                vote(hwnd, round);
            }
        }
        windows::core::BOOL::from(DWM_SQUARES.load(Ordering::Relaxed) == 0)
    }
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(0));
    }
    match DWM_SQUARES.load(Ordering::Relaxed) {
        1 => "DWM rounds as told (seen on screen)",
        2 => "DWM squares every window - a corner patch (seen on screen)",
        _ => "no window could tell; trusting what DWM is told",
    }
}

/// The windows whose corner preference we have written: `round` is left alone on any
/// other, so a program that chose its own corners keeps them.
static TOUCHED: Mutex<Option<HashSet<isize>>> = Mutex::new(None);
static UNSUPPORTED: AtomicBool = AtomicBool::new(false);

/// Hand one window's resolved shape to DWM's per-window corner preference
/// (`DWMWA_WINDOW_CORNER_PREFERENCE`). Returns a log line the first time Windows turns
/// the attribute down (Windows 10 has none) and never writes again after that.
pub fn apply(hwnd: HWND, shape: CornerShape) -> Option<&'static str> {
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND, DWMWCP_ROUND, DWMWCP_ROUNDSMALL,
    };
    if UNSUPPORTED.load(Ordering::Relaxed) {
        return None;
    }
    let mut touched = TOUCHED.lock().unwrap();
    let touched = touched.get_or_insert_with(HashSet::new);
    if shape == CornerShape::Round && !touched.contains(&(hwnd.0 as isize)) {
        return None;
    }
    let pref = match shape {
        CornerShape::Round => DWMWCP_ROUND,
        CornerShape::Square => DWMWCP_DONOTROUND,
        CornerShape::Small => DWMWCP_ROUNDSMALL,
    };
    let done = unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, 4)
    };
    match done {
        Ok(()) => {
            touched.insert(hwnd.0 as isize);
            None
        }
        // E_INVALIDARG: the attribute does not exist here. Anything else (a window of a
        // higher integrity level, a dead handle) is that window's alone.
        Err(e) if e.code().0 == 0x8007_0057_u32 as i32 => {
            UNSUPPORTED.store(true, Ordering::Relaxed);
            Some("window corners: this Windows has no per-window corner preference; the shape setting does nothing")
        }
        Err(_) => None,
    }
}

/// One window's verdict, or `None` when it cannot give one: hidden, maximized, too small,
/// covered at the corner, or a corner that is neither its edges nor clearly apart. Captionless
/// windows are asked too: a borderless program's corners are whatever it paints.
fn probe(hwnd: HWND) -> Option<bool> {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            return None;
        }
    }
    let r = crate::shell::win::frame_bounds(hwnd)?;
    if r.right - r.left < 64 || r.bottom - r.top < 64 {
        return None;
    }
    let (x, y) = (r.left, r.top);
    // Far enough along the edges to be past any arc DWM draws (8 DIP, 16 px at 200%).
    const ALONG: i32 = 32;
    // The corner's neighbourhood must be this window's, not one lying over it.
    let ours = |x, y| unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == hwnd };
    if !ours(x, y) || !ours(x + ALONG, y) || !ours(x, y + ALONG) {
        return None;
    }
    unsafe {
        let dc = GetDC(None);
        let px = |x, y| GetPixel(dc, x, y).0;
        // One pixel in, on all three: the outermost row and column are Windows 11's 1 px
        // border, which is translucent - the backdrop shows through it, so it reads too
        // much like the backdrop in the corner to tell them apart. One pixel in is the
        // window's own content; the rounded-away corner at (1, 1) is still the backdrop.
        let (corner, top, left) = (px(x + 1, y + 1), px(x + ALONG, y + 1), px(x + 1, y + ALONG));
        ReleaseDC(None, dc);
        if [corner, top, left].contains(&CLR_INVALID) {
            return None;
        }
        shape(corner, top, left)
    }
}

/// `Some(false)` when the corner pixel is the window's own content along its top or left (square),
/// `Some(true)` when it is clearly neither (rounded away: what lies behind shows), `None`
/// in between. Nothing outside the frame is read: our own ring lies there. A rounded window
/// whose backdrop matches its edge reads square - and a square ring then looks the same.
/// Colours are `COLORREF`s; only their channels matter.
fn shape(corner: u32, top: u32, left: u32) -> Option<bool> {
    let diff = |a: u32, b: u32| (0..3).map(|i| ((a >> (8 * i)) & 0xFF).abs_diff((b >> (8 * i)) & 0xFF)).max().unwrap();
    let (near, far) = (|a, b| diff(a, b) <= 12, |a, b| diff(a, b) > 40);
    match () {
        _ if near(corner, top) || near(corner, left) => Some(false),
        _ if far(corner, top) && far(corner, left) => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::shape;

    #[test]
    fn the_corner_pixel_says_whose_it_is() {
        let (border, wallpaper, ring) = (0x303030, 0xC08040, 0x5A90E2);
        assert_eq!(shape(wallpaper, border, border), Some(true), "behind shows through: rounded");
        assert_eq!(shape(ring, border, border), Some(true), "our round ring fills the cut: still rounded");
        assert_eq!(shape(border, border, border), Some(false), "the edge reaches the corner: square");
        assert_eq!(shape(border, 0xF0F0F0, border), Some(false), "a title bar unlike its side: the side decides");
        assert_eq!(shape(0x343434, 0x303030, 0x303030), Some(false), "a backdrop like the edge reads square");
        assert_eq!(shape(0x505050, border, border), None, "neither: something else is there");
        // Read off a real Notepad on Windows 11: one pixel in tells, the translucent border cannot.
        assert_eq!(shape(0x44401B, 0xF9F7E8, 0xFFFFFF), Some(true), "Notepad one pixel in: rounded");
        assert_eq!(shape(0x46421C, 0x5E5B41, 0x5B5842), None, "Notepad on its border: unsure");
    }
}
