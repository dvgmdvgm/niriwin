//! **The overlay surface, stated once**: a click-through, topmost, layered tool window,
//! its class, its doorbell and its paint prologue.
//!
//! Four surfaces are adapters of this module - the top bar, overview, the tab strip and
//! the curtain (with its insertion seam, its focus ring and overview's landing marker). Each
//! of them declares only what makes it *different*; everything they share is here.
//!
//! Four facts carry the family, and none of them is restated in an adapter:
//!
//! * **`WS_POPUP` and topmost, out of `Alt+Tab`, never the foreground.** `WS_POPUP` is
//!   what keeps browsers rendering underneath (issue 21): a popup-shaped window is not an
//!   occluder to the compositor's tracker at all. `WS_EX_TOOLWINDOW` keeps it out of the
//!   task switcher and `WS_EX_NOACTIVATE` keeps the input focus out of it - a surface that
//!   also answers `WM_MOUSEACTIVATE` with `MA_NOACTIVATE` never takes the foreground even
//!   by a click, and the real foreground moves once, when the model asks for it.
//! * **Click-through is a *pair*, not a flag.** Measured on the live desktop:
//!   `WindowFromPoint` over an opaque `WS_EX_TRANSPARENT` popup still lands on the popup,
//!   and only adding `WS_EX_LAYERED` makes the click fall through (ticket 34, defect 1).
//!   [`EX_CLICK_THROUGH`] is that pair; [`EX_CATCHING`] is its deliberate absence.
//! * **One doorbell.** Every window procedure and every hook callback in this program is
//!   forbidden to reach the model, so what it has to say waits in a queue and the pump is
//!   woken. The pump sleeps in `GetMessage`, so waking it is a `PostThreadMessage` to
//!   *the* thread - one identifier ([`note_main_thread`]) and one ring ([`wake`]), rather
//!   than a private copy per surface that could disagree about which thread pumps.
//! * **The class brush is the erase.** Windows fills a window from its class brush before
//!   every paint, so a surface whose picture is one colour needs no `WM_PAINT` at all -
//!   the brush *is* the drawing (the seam, the ring, the marker) - and one that paints
//!   gets its backdrop repaired for free when something uncovers it. A live palette edit
//!   is therefore a class-brush **write** ([`set_class_brush`]), paired with the read
//!   Windows already performs.
//!
//! **The configurator is not an adapter, and that is deliberate.** It is the one window of
//! this program that *takes* the foreground: it has a caption, a resizable frame, keyboard
//! focus and a cursor, and it carries none of the three extended styles above. Forcing it
//! through an interface built for windows that never take focus would make that interface
//! describe two different things, and the shared half would shrink to `CreateWindowExW`.
//! It registers its own class and keeps its own window procedure.
//!
//! There is no test seam here and none is expected: every line below is a Win32 call, and
//! a window cannot be created in a test. This module's verification is the live acceptance
//! checklist - the four overlays open, draw, wake the pump and click through.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontIndirectW, CreateSolidBrush, DeleteObject, EndPaint, FillRect,
    GetStockObject, InvalidateRect, DEFAULT_GUI_FONT, HDC, HGDIOBJ, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, GetClassLongPtrW, LoadCursorW, PostThreadMessageW, RegisterClassW,
    SetClassLongPtrW, SystemParametersInfoW, GCLP_HBRBACKGROUND, GCLP_HICON, GCLP_HICONSM,
    IDC_ARROW, NONCLIENTMETRICSW,
    SPI_GETNONCLIENTMETRICS, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOW_EX_STYLE, WNDCLASSW,
    WNDPROC, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

// -------------------------------------------------------------------------------------
// The shape
// -------------------------------------------------------------------------------------

/// On top, out of the task switcher, and never the foreground - and **catching the
/// mouse**. The bar and the tab strip stand on this; overview adds `WS_EX_LAYERED` to it
/// for its alpha ([`EX_TRANSLUCENT`]) without giving up the clicks.
pub const EX_CATCHING: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);

/// [`EX_CATCHING`] plus layered alpha. Layered alpha alone leaves hit-testing exactly
/// where it was - every pixel is still opaque enough to be hit - which is why overview can
/// be see-through and still catch the mouse over the empty part of a row.
pub const EX_TRANSLUCENT: WINDOW_EX_STYLE = WINDOW_EX_STYLE(EX_CATCHING.0 | WS_EX_LAYERED.0);

/// [`EX_CATCHING`] plus the pass-through *pair*. The curtain, the insertion seam, the
/// focus ring and overview's landing marker: four windows that must not eat the very gesture
/// they are drawn for.
pub const EX_CLICK_THROUGH: WINDOW_EX_STYLE =
    WINDOW_EX_STYLE(EX_CATCHING.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0);

/// **The third member of the pass-through pair, and it is not a material.** A window
/// carrying [`EX_CLICK_THROUGH`] must also be *told* an alpha, or the layered style does
/// nothing and the click stops at the popup - so this number is the price of passing the
/// mouse, not a statement about how see-through a surface is. Alpha belongs to the fill
/// (§9): a plank is opaque and a veil is not because of what was painted, and this
/// multiplies with either invisibly.
///
/// 254 rather than 255 because that is the alpha issue `21` measured against the
/// `WS_EX_NOREDIRECTIONBITMAP` plus DirectComposition stack, and the difference cannot be
/// seen. It must be set before the window is ever shown, or the first frame is a fully
/// transparent one.
pub const CLICK_THROUGH_ALPHA: u8 = 254;

/// What erases a window before every paint.
pub enum Brush {
    /// None: the surface owns every pixel it shows, and an uncovered part of it stays
    /// whatever was underneath until the next paint.
    None,
    /// A fixed colour as a `COLORREF`. A live edit of it goes through
    /// [`set_class_brush`], because the class took a *copy* when it was registered.
    Solid(u32),
    /// The accent, kept in step with every other accent-wearing class by
    /// [`set_accent`] - so the seam, the ring and the landing marker can never become
    /// three different ambers.
    Accent,
}

// -------------------------------------------------------------------------------------
// Opening one
// -------------------------------------------------------------------------------------

/// Class names already registered, by the address of their `w!()` literal. Each class
/// name in this program is one `const` used at one call site, so pointer identity is
/// name identity here.
///
/// A set rather than a `Once` per surface: `RegisterClassW` on an existing class fails
/// and leaks the brush that was made for it, and the bar registers on every re-dock.
static REGISTERED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// **One overlay window, opened.** Registers the class the first time the name is seen,
/// then creates a `WS_POPUP` of it at the given place.
///
/// Returns `None` when either half fails, which is the caller's cue to give up on that
/// surface rather than to retry: a class that will not register will not register later.
pub fn open(
    class: PCWSTR,
    title: PCWSTR,
    wnd_proc: WNDPROC,
    brush: Brush,
    ex: WINDOW_EX_STYLE,
    at: (i32, i32, i32, i32),
) -> Option<HWND> {
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.ok()?.into();
    let accent_class = matches!(brush, Brush::Accent);
    register(class, wnd_proc, brush, instance);
    let window = unsafe {
        CreateWindowExW(
            ex,
            class,
            title,
            WS_POPUP,
            at.0,
            at.1,
            at.2,
            at.3,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .ok()?;
    if accent_class {
        remember_accent(class, window);
    }
    Some(window)
}

fn register(class: PCWSTR, wnd_proc: WNDPROC, brush: Brush, instance: HINSTANCE) {
    let mut done = lock(&REGISTERED);
    if done.contains(&(class.0 as usize)) {
        return;
    }
    done.push(class.0 as usize);
    unsafe {
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: wnd_proc,
            hInstance: instance,
            lpszClassName: class,
            // A null class cursor never resets the pointer on entry, so it kept whatever
            // shape it had - often the launch-time "app starting" spinner.
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hbrBackground: match brush {
                Brush::None => Default::default(),
                Brush::Solid(colour) => CreateSolidBrush(COLORREF(colour)),
                Brush::Accent => CreateSolidBrush(COLORREF(accent())),
            },
            ..Default::default()
        });
    }
}

// -------------------------------------------------------------------------------------
// The doorbell
// -------------------------------------------------------------------------------------

/// The thread that pumps. Zero until [`note_main_thread`], which is what a hook callback
/// firing before the pump exists reads.
static MAIN_TID: AtomicU32 = AtomicU32::new(0);

/// **Take the doorbell's address.** Called from the thread that pumps, before any window
/// procedure or hook callback of ours can run - which in this program means from
/// `pump::run` and from the two `start` functions that are called on the same thread
/// before it.
pub fn note_main_thread() {
    MAIN_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
}

/// **Ring it.** The pump is asleep in `GetMessage` until something wakes it, and a window
/// procedure or hook callback may say nothing to the model itself - it queues what it saw
/// and rings.
///
/// Silent before [`note_main_thread`]: there is no thread to wake yet, and nothing has
/// been queued that the pump's first pass will not find anyway.
pub fn wake() {
    let tid = MAIN_TID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, crate::shell::observe::WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

// -------------------------------------------------------------------------------------
// The paint prologue
// -------------------------------------------------------------------------------------

/// **`BeginPaint`, the backdrop, the surface's own drawing, `EndPaint`.** Only the
/// invalidated rectangle is filled, which is what makes the clock's once-a-minute repaint
/// cost a strip and not a bar.
pub fn paint(window: HWND, backdrop: u32, draw: impl FnOnce(HDC)) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let hdc = BeginPaint(window, &mut ps);
        let brush = CreateSolidBrush(COLORREF(backdrop));
        FillRect(hdc, &ps.rcPaint, brush);
        let _ = DeleteObject(brush.into());
        draw(hdc);
        let _ = EndPaint(window, &ps);
    }
}

/// **A class's brush, replaced.** The new one is installed first and the old one destroyed
/// after: a class brush deleted while it is still the class's is a handle Windows erases
/// with afterwards.
///
/// `GCLP_HBRBACKGROUND` is a **class** long, so any live window of the class is a handle
/// onto every window of it. The erase is *asked for* and never drawn - the repaint happens
/// on whichever thread owns the window, from the new brush.
pub fn set_class_brush(window: HWND, colour: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(colour));
        let old = SetClassLongPtrW(window, GCLP_HBRBACKGROUND, brush.0 as isize);
        if old != 0 {
            let _ = DeleteObject(HGDIOBJ(old as *mut core::ffi::c_void));
        }
        let _ = InvalidateRect(Some(window), None, true);
    }
}

// -------------------------------------------------------------------------------------
// The accent
// -------------------------------------------------------------------------------------

/// **The accent**, as a `COLORREF` - `0x00BBGGRR`, which is not how a person writes a
/// colour and is exactly why the conversion has one place ([`bgr`]). Every at-rest tenant
/// of the overlay family wears it: the ring, the insertion seam and overview's landing marker
/// are the same statement - *this is what is active right now* - said about three
/// different things.
///
/// The default is [`crate::model::config::Palette`]'s, transcribed once. Config is read
/// after the renderer starts but before any overlay window exists, so the first class
/// brush is already made from whatever the user asked for.
static ACCENT: AtomicU32 = AtomicU32::new(0x0020_A0E0);

/// One live window per accent-wearing class, by class name. One is enough - the brush is
/// a class long - and re-opening a class's window replaces the entry rather than adding
/// to it, so a monitor coming and going cannot grow this list.
static ACCENT_WINDOWS: Mutex<Vec<(usize, isize)>> = Mutex::new(Vec::new());

pub fn accent() -> u32 {
    ACCENT.load(Ordering::Relaxed)
}

/// **The focus ring's colour on a floating window**, in the accent's byte order. Worn by
/// the ring alone, which draws itself - so there is no class brush to keep in step, and
/// the render loop notices a change by comparing it.
static FLOATING_RING: AtomicU32 = AtomicU32::new(0x00E0_A040);

pub fn floating_ring() -> u32 {
    FLOATING_RING.load(Ordering::Relaxed)
}

pub fn set_floating_ring(rgb: u32) {
    FLOATING_RING.store(bgr(rgb), Ordering::Relaxed);
}

/// The ring's colour on a sticky float, kept exactly like [`floating_ring`].
static STICKY_RING: AtomicU32 = AtomicU32::new(0x00E0_60C0);

pub fn sticky_ring() -> u32 {
    STICKY_RING.load(Ordering::Relaxed)
}

pub fn set_sticky_ring(rgb: u32) {
    STICKY_RING.store(bgr(rgb), Ordering::Relaxed);
}

/// **The palette reaching the pixels** - at startup, and again on every live edit of the
/// accent in the configurator (ticket 41). Silent before the first accent-wearing window
/// exists: there is no class to write to yet, and [`open`] will read the fresh value when
/// there is.
pub fn set_accent(rgb: u32) {
    let colour = bgr(rgb);
    if ACCENT.swap(colour, Ordering::Relaxed) == colour {
        return;
    }
    let windows: Vec<isize> = lock(&ACCENT_WINDOWS).iter().map(|(_, h)| *h).collect();
    for h in windows {
        set_class_brush(HWND(h as *mut core::ffi::c_void), colour);
    }
}

fn remember_accent(class: PCWSTR, window: HWND) {
    let (key, h) = (class.0 as usize, window.0 as isize);
    let mut wearers = lock(&ACCENT_WINDOWS);
    match wearers.iter_mut().find(|(c, _)| *c == key) {
        Some(slot) => slot.1 = h,
        None => wearers.push((key, h)),
    }
}

/// `0xRRGGBB` as the user wrote it, in the byte order Win32 wants. Transposing these by
/// hand is how the seam was azure instead of amber for two tickets.
pub fn bgr(rgb: u32) -> u32 {
    ((rgb & 0xFF) << 16) | (rgb & 0xFF00) | ((rgb >> 16) & 0xFF)
}

// -------------------------------------------------------------------------------------
// What the surfaces draw with
// -------------------------------------------------------------------------------------

/// **The system UI font**, not the stock GUI one. `DEFAULT_GUI_FONT` is a 1995 artefact -
/// it hands back MS Sans Serif or its clone at a fixed size, ignores the display's DPI
/// and ignores the user's text-size setting, so a label drawn with it reads as a
/// different program's. `SPI_GETNONCLIENTMETRICS` gives what the shell itself draws menus
/// and message boxes with.
///
/// Made once and kept for the life of the process: it is selected on every paint, and a
/// font created per paint is a handle leak with a frame budget attached. The stock font
/// stays the fallback, because a program that cannot read the metrics still has to draw.
pub fn ui_font() -> HGDIOBJ {
    static FONT: std::sync::OnceLock<isize> = std::sync::OnceLock::new();
    let handle = *FONT.get_or_init(|| unsafe {
        let mut m = NONCLIENTMETRICSW {
            cbSize: std::mem::size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        let ok = SystemParametersInfoW(
            SPI_GETNONCLIENTMETRICS,
            m.cbSize,
            Some(&mut m as *mut _ as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok();
        match ok.then(|| CreateFontIndirectW(&m.lfMessageFont)) {
            Some(f) if !f.is_invalid() => f.0 as isize,
            _ => 0,
        }
    });
    match handle {
        0 => unsafe { GetStockObject(DEFAULT_GUI_FONT) },
        h => HGDIOBJ(h as *mut core::ffi::c_void),
    }
}

/// **The shell's one conversion site**: a distance the config file spells in logical
/// pixels, in the device pixels of one monitor. `dpi` is that monitor's effective DPI,
/// 96 being 100 %.
///
/// Two distances come through here - the focus ring's thickness and the top bar's
/// height - and they are the two the model deliberately hands over unconverted: neither
/// is a length anything in the layout is measured against, and a bar's height is not
/// even a number the model sees. Everything else that meets a screen was already turned
/// into device pixels by the model, against the same monitor's scale.
pub fn device(logical: f64, dpi: u32) -> f64 {
    logical * dpi as f64 / 96.0
}

/// A window's own icon, read the one way that cannot block: the class icon is a property
/// of our own address space's copy of the class, not a message to a thread that may be
/// hung. `WM_GETICON` would be the richer answer and is deliberately not asked.
pub fn icon_of(window: HWND) -> isize {
    for index in [GCLP_HICON, GCLP_HICONSM] {
        let h = unsafe { GetClassLongPtrW(window, index) };
        if h != 0 {
            return h as isize;
        }
    }
    0
}

/// A poisoned lock here would mean a panic while a surface was half-built. There is
/// nothing to recover and nothing to lose: take it anyway.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one line here that is arithmetic rather than a Win32 call, and the one that
    /// has been wrong before: `0xRRGGBB` in, `0x00BBGGRR` out.
    #[test]
    fn bgr_transposes_red_and_blue() {
        assert_eq!(bgr(0xE0A020), 0x0020_A0E0);
        assert_eq!(bgr(0x000000), 0x0000_0000);
        assert_eq!(bgr(0xFFFFFF), 0x00FF_FFFF);
        assert_eq!(bgr(bgr(0x123456)), 0x123456);
    }

    /// `EX_CATCHING` is the absence of the pass-through pair, and the two layered shapes
    /// differ from it by exactly what their names say.
    #[test]
    fn the_three_shapes_differ_only_where_they_say() {
        assert_eq!(EX_CATCHING.0 & WS_EX_TRANSPARENT.0, 0);
        assert_eq!(EX_CATCHING.0 & WS_EX_LAYERED.0, 0);
        assert_eq!(EX_TRANSLUCENT.0, EX_CATCHING.0 | WS_EX_LAYERED.0);
        assert_eq!(
            EX_CLICK_THROUGH.0,
            EX_TRANSLUCENT.0 | WS_EX_TRANSPARENT.0
        );
    }
}
