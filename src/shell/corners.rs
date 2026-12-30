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
//!    clear answer counts, never one from a window still opening or off the screen, and never
//!    one the ring itself is lying over (the caller reads only where the ring is not). A window
//!    DWM was told to round is square only if DWM squares them all, and that takes proof: a
//!    dark window on a dark wallpaper reads the same round or square.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::model::config::CornerShape;
use windows::Win32::Foundation::{HWND, LPARAM, POINT};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetPixel, MonitorFromPoint, ReleaseDC, SelectObject, CLR_INVALID,
    MONITOR_DEFAULTTONULL, SRCCOPY,
};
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
    /// Seen rounded though DWM was not told to round it: it paints its own corners.
    paints_round: bool,
}

static WINDOWS: Mutex<Option<HashMap<isize, Window>>> = Mutex::new(None);

fn with<T>(hwnd: HWND, f: impl FnOnce(&mut Window) -> T) -> T {
    let mut all = WINDOWS.lock().unwrap();
    let w = all
        .get_or_insert_with(HashMap::new)
        .entry(hwnd.0 as isize)
        .or_insert_with(|| Window { first_seen: Instant::now(), paints_round: false });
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

/// The radius the ring should hug around this window, in DIP: what DWM was told, squared off
/// when DWM is known to square everything, or a program's own rounding seen on screen.
/// shortcut: a window the screen saw rounded against DWM's word gets 8 DIP; a custom
/// radius would need the arc measured along the top row.
pub fn radius_of(hwnd: HWND) -> f32 {
    match told(hwnd) {
        told if told > 0.0 => if DWM_SQUARES.load(Ordering::Relaxed) == 2 { 0.0 } else { told },
        _ if with(hwnd, |w| w.paints_round) => ROUND,
        _ => 0.0,
    }
}

/// The focus ring went from one window to another.
struct Moved {
    left: Option<isize>,
    /// Where it arrived, if it is square there.
    square: Option<isize>,
}

/// A picture of ours lies over the windows (the curtain, a carried one): nothing on screen is theirs.
static COVERED: AtomicBool = AtomicBool::new(false);
/// The window a round ring stands on, or 0: the ring fills the very pixel a read is about.
static ROUND_RING: AtomicIsize = AtomicIsize::new(0);
/// A read changed some window's radius: the ring is drawn anew.
static CHANGED: AtomicBool = AtomicBool::new(false);

/// How often, and how many times, a window is read: until it answers, and under a square ring until
/// two reads agree. Long enough to outlast an opening animation.
const AGAIN: Duration = Duration::from_millis(100);
const READS: usize = 10;

pub fn set_covered(on: bool) {
    COVERED.store(on, Ordering::Relaxed);
}

/// Where the ring is drawn round now; `None` for a ring that `was` there and is not, or is square.
pub fn set_round_ring(at: Option<HWND>, was: Option<HWND>) {
    let _ = match (at, was) {
        (Some(h), _) => Ok(ROUND_RING.swap(h.0 as isize, Ordering::Relaxed)),
        (None, Some(h)) => ROUND_RING.compare_exchange(h.0 as isize, 0, Ordering::Relaxed, Ordering::Relaxed),
        (None, None) => Ok(0),
    };
}

/// Whether some window's radius has changed since the last call.
pub fn take_changed() -> bool {
    CHANGED.swap(false, Ordering::Relaxed)
}

/// **The ring moved, and the screen is read on a thread of its own.** One pixel of the screen
/// makes DWM hand a composed frame back from the card, 5-20 ms for the three, and the renderer
/// stood still for it at every focus change. The window
/// just left is read, bare again, for the next time the ring comes to it; the one arrived at
/// only under a square ring, which paints nothing inside the frame.
pub fn ring_moved(left: Option<HWND>, square: Option<HWND>) {
    static READER: OnceLock<Mutex<Sender<Moved>>> = OnceLock::new();
    let tx = READER.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("corners".into()).spawn(move || reader(rx));
        Mutex::new(tx)
    });
    let raw = |h: HWND| h.0 as isize;
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(Moved { left: left.map(raw), square: square.map(raw) });
}

fn reader(rx: Receiver<Moved>) {
    crate::shell::quiet_thread();
    let mut next = rx.recv().ok();
    while let Some(Moved { mut left, mut square }) = next.take() {
        let mut last = None;
        for _ in 0..READS {
            // shortcut: a window as wide as the screen has scrolled away by the time it is left, and under
            // a round ring it cannot be read; it wears what DWM was told until it is left in plain sight.
            left = left.filter(|h| read(HWND(*h as *mut _), false).is_none());
            square = square.filter(|h| {
                let now = read(HWND(*h as *mut _), true);
                now.is_none() || now != std::mem::replace(&mut last, now)
            });
            if left.is_none() && square.is_none() {
                break;
            }
            match rx.recv_timeout(AGAIN) {
                Ok(m) => {
                    next = Some(m);
                    break;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        if next.is_none() {
            next = rx.recv().ok();
        }
    }
}

/// One read, dropped if anything of ours came over the corner while it was taken. `ringed`: a square
/// ring of ours stands around the window.
fn read(hwnd: HWND, ringed: bool) -> Option<Corner> {
    let bare = || !COVERED.load(Ordering::Relaxed) && ROUND_RING.load(Ordering::Relaxed) != hwnd.0 as isize;
    if !bare() {
        return None;
    }
    // What was just taken off the window is off the screen only with the next composition.
    let _ = unsafe { DwmFlush() };
    if !bare() {
        return None;
    }
    let before = radius_of(hwnd);
    let corner = look(hwnd, ringed, bare)?;
    if radius_of(hwnd) != before {
        CHANGED.store(true, Ordering::Relaxed);
        crate::shell::curtain::nudge();
    }
    Some(corner)
}

/// Read this window's corner on screen, `bare` saying whether nothing of ours lies on
/// it. From a window DWM was told to round it says whether DWM honours that at all; from any
/// other, whether the program paints its own. Returns the read (`None`: unclear, or the
/// window is still opening).
fn look(hwnd: HWND, ringed: bool, bare: impl Fn() -> bool) -> Option<Corner> {
    if with(hwnd, |w| w.first_seen.elapsed()) < OPENING {
        return None;
    }
    let corner = probe(hwnd, ringed).filter(|_| bare())?;
    let paints_round = corner == Corner::Round && told(hwnd) == 0.0;
    with(hwnd, |w| w.paints_round = paints_round);
    vote(hwnd, corner);
    Some(corner)
}

/// One window's clear read, as a vote on whether DWM squares everything. Windows that
/// render with no redirection surface (Chromium's DirectComposition windows) are left out:
/// one was seen square while DWM had been told to round it, with no patch installed.
fn vote(hwnd: HWND, corner: Corner) {
    let direct = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
    if told(hwnd) > 0.0 && !direct {
        match corner {
            Corner::Round => DWM_SQUARES.store(1, Ordering::Relaxed),
            Corner::Square => DWM_SQUARES.store(2, Ordering::Relaxed),
            Corner::Blends => {}
        }
    }
}

/// At start-up, before any ring of ours exists: the first window DWM was told to round and
/// whose corner reads clearly says whether DWM honours that. Returns a line for the log.
pub fn sense() -> &'static str {
    unsafe extern "system" fn visit(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
        if told(hwnd) > 0.0 {
            if let Some(corner) = probe(hwnd, false) {
                vote(hwnd, corner);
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

/// What a corner on screen turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Corner {
    Round,
    Square,
    /// Like the window's own edge, but what lies behind may be like it too: square, or not to be told.
    Blends,
}

/// One window's verdict, or `None` when it cannot give one: hidden, maximized, too small, off
/// the screen, covered at the corner, or a corner that is neither its edges nor clearly apart. Captionless
/// windows are asked too: a borderless program's corners are whatever it paints.
fn probe(hwnd: HWND, ringed: bool) -> Option<Corner> {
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
    // Off every monitor a copy succeeds and is black, which looks like one flat square window.
    let shown = |x, y| unsafe { !MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONULL).is_invalid() };
    let at = |x, y| unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    // The corner's neighbourhood must be this window's, not one lying over it.
    let ours = |x, y| shown(x, y) && at(x, y) == hwnd;
    if !ours(x, y) || !ours(x + ALONG, y) || !ours(x, y + ALONG) {
        return None;
    }
    // Just above the corner, where what lies behind the window shows: only if that goes on under
    // the corner (a neighbour ending there does not), and no ring of ours is painted on it.
    const ABOVE: i32 = 2;
    const BEHIND: [i32; 3] = [0, 4, 8];
    let behind = |x, y| {
        shown(x, y)
            && crate::shell::win::frame_bounds(at(x, y)).is_some_and(|b| b.left <= r.left && b.top <= r.top && b.right > r.left && b.bottom > r.top)
    };
    let open = !ringed && BEHIND.iter().all(|dx| behind(x + dx, y - ABOVE));
    unsafe {
        // One copy of the corner, not a read of the screen a pixel: each is a frame handed back.
        let side = ALONG + 1;
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, side, side + ABOVE);
        let old = SelectObject(dc, bitmap.into());
        let copied = BitBlt(dc, 0, 0, side, side + ABOVE, Some(screen), x, y - ABOVE, SRCCOPY).is_ok();
        let px = |x, y| if copied { GetPixel(dc, x, y + ABOVE).0 } else { CLR_INVALID };
        // One pixel in, on all three: the outermost row and column are Windows 11's 1 px
        // border, which is translucent - the backdrop shows through it, so it reads too
        // much like the backdrop in the corner to tell them apart. One pixel in is the
        // window's own content; the rounded-away corner at (1, 1) is still the backdrop.
        let (corner, top, left) = (px(1, 1), px(ALONG, 1), px(1, ALONG));
        let above = open.then(|| BEHIND.map(|dx| px(dx, -ABOVE)));
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        if [corner, top, left].contains(&CLR_INVALID) {
            return None;
        }
        shape(corner, top, left, above)
    }
}

/// Whose the corner pixel is: clearly neither its top's nor its left's (rounded away: what lies
/// behind shows) is `Round`. The window's own content is `Square` only when what lies behind,
/// read just `above`, is clearly something else, so that a cut would have shown it; else it
/// `Blends`. `None` in between. Colours are `COLORREF`s; only their channels matter.
fn shape(corner: u32, top: u32, left: u32, above: Option<[u32; 3]>) -> Option<Corner> {
    let diff = |a: u32, b: u32| (0..3).map(|i| ((a >> (8 * i)) & 0xFF).abs_diff((b >> (8 * i)) & 0xFF)).max().unwrap();
    let (near, far) = (|a, b| diff(a, b) <= 12, |a, b| diff(a, b) > 40);
    let apart = |c: u32| far(c, top) && far(c, left);
    match () {
        _ if near(corner, top) || near(corner, left) => {
            Some(if above.is_some_and(|a| a.into_iter().all(apart)) { Corner::Square } else { Corner::Blends })
        }
        _ if apart(corner) => Some(Corner::Round),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::shape;
    use super::Corner::*;

    #[test]
    fn the_corner_pixel_says_whose_it_is() {
        let (border, wallpaper, ring) = (0x303030, 0xC08040, 0x5A90E2);
        let on = |c| Some([c; 3]);
        assert_eq!(shape(wallpaper, border, border, on(wallpaper)), Some(Round), "behind shows through: rounded");
        assert_eq!(shape(ring, border, border, None), Some(Round), "our round ring fills the cut: still rounded");
        assert_eq!(shape(border, border, border, on(wallpaper)), Some(Square), "the edge reaches the corner: square");
        assert_eq!(shape(border, 0xF0F0F0, border, on(wallpaper)), Some(Square), "a title bar unlike its side: the side decides");
        assert_eq!(shape(0x505050, border, border, on(wallpaper)), None, "neither: something else is there");
        // Read off a real Notepad on Windows 11: one pixel in tells, the translucent border cannot.
        assert_eq!(shape(0x44401B, 0xF9F7E8, 0xFFFFFF, on(0x44401B)), Some(Round), "Notepad one pixel in: rounded");
        assert_eq!(shape(0x46421C, 0x5E5B41, 0x5B5842, on(0x46421C)), None, "Notepad on its border: unsure");
    }

    /// One `Square` squares the ring of every window there is, so it is never said on a guess.
    #[test]
    fn a_corner_that_could_be_the_backdrop_is_not_called_square() {
        let dark = 0x1F1F1F;
        assert_eq!(shape(0x1C170F, dark, dark, Some([0x1C170F; 3])), None, "a dark window on a dark wallpaper");
        assert_eq!(shape(0x191A19, dark, dark, Some([0x191A19; 3])), Some(Blends), "a backdrop like the edge");
        assert_eq!(shape(0, 0, 0, Some([0; 3])), Some(Blends), "off the screen, copied as black all over");
        assert_eq!(shape(dark, dark, dark, None), Some(Blends), "what lies behind is hidden, or a ring is on it");
        assert_eq!(shape(dark, dark, dark, Some([0xC08040, 0xC08040, dark])), Some(Blends), "a patchy backdrop");
    }
}
