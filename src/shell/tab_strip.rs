//! The tab strip in pixels: **one mouse-catching window per tabbed column**, standing above
//! it, showing that column's tabs as icons (ADR 0017).
//!
//! It draws `OverlayHint::TabStrip` and decides nothing. Where it stands, how many tabs
//! there are and which one is active all come off the hint; a click goes back across the
//! seam as a [`DomainEvent::Overlay`], to be resolved against the very rectangle the
//! hint carried, so the tab under the finger and the tab that gets the focus can never
//! disagree - and the slots the icons are drawn in are the model's own division
//! ([`tabbed::slot_edge`]) rather than a second one.
//!
//! It is also **the column's only handle on screen** (ticket 27). The same left button
//! carries both roles, told apart by a drag threshold and decided on the release - and
//! **none of that is here** (ticket 3): this file reports down, moved and up, holds no
//! press and asks the model nothing. Which column is being dragged, where the seam is,
//! what a release means and whether the press ever became a drag are all the model's.
//!
//! **Ticket `look/21`** ports the strip from a GDI class-brush popup to the new
//! renderer, by the bar's own example. Three facts carry the change:
//!
//! * **The window is composed, and its geometry belongs to the curtain's render thread**
//!   (`spec.md` §8, "one Direct2D device context for six surfaces"). This file still
//!   creates the window and still hears its mouse - Win32 hands both to the thread that
//!   made the window, and [`create`] is now called from `crate::shell::curtain`'s render
//!   thread rather than from the pump, so both continue to live where the window lives.
//!   What moved out is *placement*: `crate::shell::curtain` positions, shows, hides and
//!   paints the strip windows, one per published strip, through [`show`]'s call to
//!   [`crate::shell::curtain::strip_place`] and [`paint`]'s own signature.
//! * **It rides the same stand-in as the focus ring** (`spec.md` §8): while the curtain
//!   is up, `crate::shell::curtain::travel_strip` reads wherever the column's
//!   stand-in has got to this frame and stands the strip on top of it - no spring of its
//!   own, no tuning of its own, and the motion is free because the mechanism already
//!   exists. This file never learns the curtain is up at all.
//! * **While in flight it does not catch the mouse** (`spec.md` §9): the one overlay
//!   with a deliberate absence of the click-through pair grows one anyway, for exactly
//!   the length of a ride, through [`set_catching`]. A click during that ride passes
//!   through, and that's safe because the model was always resolving one against its
//!   own rectangle (`Layout::tab_click`) and never against these pixels.
//!
//! Four facts from the ticket this ports carry it still:
//!
//! * **An overlay of the family, and [`overlay::EX_CATCHING`] is its baseline**: it
//!   answers the mouse, so the pass-through pair is deliberately absent at rest, and its
//!   content is drawn by the render thread rather than a class brush.
//! * **It needs no modifier.** This is a tenant of the second overlay's family, and the
//!   mouse layer's rule is unchanged by it: `pointer::verdict` without `Mod` passes
//!   everything through untouched, and a click on **our own window** is ours by
//!   construction - the same argument overview and the bar stand on.
//! * **One window per column, because the strip is the column's.** Focus only picks the
//!   colour (the hint's `focused`); the curtain keeps a window for every published strip,
//!   keyed by monitor and the column's first window.
//! * **The window procedure reaches nothing.** Clicks wait in a queue for the pump,
//!   exactly as the overview overlay's and the two hooks' do.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, SetLayeredWindowAttributes, SetWindowLongPtrW, GetClassNameW, GetWindowLongPtrW, GWL_EXSTYLE, LWA_ALPHA, WS_EX_TOPMOST,
    MA_NOACTIVATE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WS_EX_NOREDIRECTIONBITMAP,
};

use crate::model::config::{mix, Palette};
use crate::model::events::{DomainEvent, OverlayEvent, OverlaySurface, PointerPhase};
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::OverlayHint;
use crate::model::tabbed;
use crate::shell::gpu::{Gpu, Surface};
use crate::shell::{icons, overlay, win};

const CLASS: PCWSTR = w!("NiriWinTabStrip");

/// How thick the active tab's underline is. The accent says "this is what is active
/// right now" (ticket 25) and this is the smallest mark that says it without the icons
/// having to change colour, which they cannot - an icon is somebody else's bitmap.
const UNDERLINE: i32 = 2;

/// Air above and below the icon inside the strip. At the default height of 24 this
/// leaves a 16 px icon, which is the size Windows draws small icons at.
const PADDING: i32 = 4;

/// The palette reaching these pixels: background, accent and the plank's hairline
/// (ticket look/21, `spec.md` §9). `0x00RRGGBB`, the new renderer's own order - there is
/// no Win32 brush left on this surface to keep a second, transposed copy for.
static BACKGROUND: AtomicU32 = AtomicU32::new(0x10_0E_0C);
static ACCENT: AtomicU32 = AtomicU32::new(0xE0_A0_20);
static STROKE: AtomicU32 = AtomicU32::new(mix(0x10_0E_0C, 0xC0_C0_C0, 0.10));

/// One strip's content: where each tab's icon goes, window-local and in tab order, the
/// active index, and the icons themselves. Geometry (the window's own rectangle) lives
/// in `crate::shell::curtain`; this is only ever what gets drawn inside it. Each strip
/// window carries its own.
#[derive(Clone, Default)]
pub(crate) struct Content {
    slots: Vec<RECT>,
    active: usize,
    icons: Vec<isize>,
    /// Per tab: the window is minimized and its icon is drawn dimmed (ADR 0014).
    minimized: Vec<bool>,
    /// The column holds the focus: the visible tab is marked in the accent, else the stroke.
    pub(crate) focused: bool,
    /// The visible tab's window: its stand-in is what this strip rides in flight.
    pub(crate) visible: Option<WindowId>,
}

/// One published strip, as the curtain's render thread takes it: whose column it is
/// (the model's identity, the column's first window) and where it stands.
pub(crate) struct StripSpec {
    pub column: WindowId,
    pub rect: (i32, i32, i32, i32),
    pub content: Content,
}

/// **Which strip windows are gone**: given the keys (monitor, column) held and the columns
/// `monitor` now publishes, the held ones of that monitor that are no longer published.
/// Another monitor's are not touched; a published column with no window is created by the
/// curtain on the spot.
pub fn strip_plan(held: &[(MonitorId, WindowId)], monitor: MonitorId, published: &[WindowId]) -> Vec<WindowId> {
    held.iter().filter(|(m, c)| *m == monitor && !published.contains(c)).map(|(_, c)| *c).collect()
}

static EVENTS: Mutex<Vec<(u32, f64, f64)>> = Mutex::new(Vec::new());

// -------------------------------------------------------------------------------------
// What the pump calls
// -------------------------------------------------------------------------------------

/// The palette's roles this surface wears. One setter per consumer, called from
/// `shell::config_io` at startup and again on every live edit of a colour (ticket 41).
pub fn set_colors(p: &Palette) {
    let stroke = p.stroke();
    let mut moved = BACKGROUND.swap(p.background, Ordering::Relaxed) != p.background;
    moved |= ACCENT.swap(p.accent, Ordering::Relaxed) != p.accent;
    moved |= STROKE.swap(stroke, Ordering::Relaxed) != stroke;
    if moved {
        crate::shell::curtain::strip_paint();
    }
}

/// One monitor's overlay list, as the model published it. The strip takes its own tenant
/// out and ignores the rest: the list is the whole picture, and every tenant of it reads
/// the same list rather than being handed a filtered copy of it.
///
/// Geometry crosses to `crate::shell::curtain` from here (ticket `look/21`) - a hint
/// present places the window there, `None` withdraws it, and either way the call is
/// harmless from a monitor that never had it (`crate::shell::curtain::strip_place` only
/// acts on the monitor that owns the window).
pub fn show(monitor: MonitorId, hints: &[OverlayHint]) {
    overlay::note_main_thread();
    let strips = hints
        .iter()
        .filter_map(|h| match h {
            OverlayHint::TabStrip { rect, tabs, active, minimized, focused, column } => {
                // Equal slots, the last one taking the rounding - **the model's own division**
                // (`tabbed::slot_edge`), which is what `Layout::tab_click` resolves a click
                // with. One function and not two, so the icon under the finger and the tab
                // that takes the focus cannot part company at a boundary (ticket 3).
                let n = tabs.len().max(1);
                let h = rect.h.max(1.0) as i32;
                let content = Content {
                    slots: (0..n)
                        .map(|i| RECT {
                            left: tabbed::slot_edge(rect.w, n, i) as i32,
                            top: 0,
                            right: tabbed::slot_edge(rect.w, n, i + 1) as i32,
                            bottom: h,
                        })
                        .collect(),
                    active: *active,
                    icons: tabs.iter().map(|id| overlay::icon_of(win::hwnd_of(*id))).collect(),
                    minimized: minimized.clone(),
                    focused: *focused,
                    visible: tabs.get(*active).copied(),
                };
                Some(StripSpec { column: *column, rect: (rect.x as i32, rect.y as i32, rect.w.max(1.0) as i32, h), content })
            }
            _ => None,
        })
        .collect();
    crate::shell::curtain::strip_place(monitor, strips);
}

/// Everything the strip's mouse has to say since the last call, as overlay events.
/// **Both roles live on the left button**, and which one a release is - a click on a tab
/// or a column dropped in a seam - is decided on the far side of the seam by the one
/// gesture machine there (ticket 3).
///
/// This file reports down, moved and up, and nothing else: it holds no press, keeps no
/// threshold and asks the model nothing.
pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    drain()
        .into_iter()
        .filter_map(|(msg, x, y)| {
            let phase = match msg {
                WM_LBUTTONDOWN => PointerPhase::Down,
                WM_MOUSEMOVE => PointerPhase::Moved,
                WM_LBUTTONUP => PointerPhase::Up,
                _ => return None,
            };
            Some(DomainEvent::Overlay {
                event: OverlayEvent {
                    surface: OverlaySurface::TabStrip,
                    phase,
                    at: (x, y),
                },
                at_ms,
            })
        })
        .collect()
}

/// What the strip caught since the last call, in screen coordinates.
fn drain() -> Vec<(u32, f64, f64)> {
    std::mem::take(&mut *lock(&EVENTS))
}

// -------------------------------------------------------------------------------------
// The window
// -------------------------------------------------------------------------------------

/// **One overlay window, opened once.** Called from `crate::shell::curtain`'s render
/// thread the first time a hint arrives (ticket `look/21`) - that thread owns the one
/// Direct2D device context there is, and Win32 hands a window's mouse to the thread that
/// created it, so creating it there keeps both halves on one thread rather than two.
/// Composed like the bar: `Brush::None`, no class brush, and `WS_EX_NOREDIRECTIONBITMAP`
/// because the render thread paints through a swap chain, not an HDC.
pub(crate) fn create() -> Option<HWND> {
    overlay::open(
        CLASS,
        w!("NiriWin tab strip"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CATCHING | WS_EX_NOREDIRECTIONBITMAP,
        (0, 0, 1, 1),
    )
}

/// Whether `h` is a tab strip's window.
pub(crate) fn is(h: HWND) -> bool {
    let mut buf = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    unsafe { CLASS.as_wide() == &buf[..n] }
}

/// **The click-through pair, grown and dropped on demand** (`spec.md` §9, ticket
/// `look/21`): `catching = true` is [`overlay::EX_CATCHING`], the strip's baseline and
/// the one overlay family member that starts without the pass-through pair; `false`
/// grows it for exactly the length of a ride, so a click during a curtain episode passes
/// through instead of landing on a target sliding out from under the finger.
///
/// The layered alpha is re-asserted on every switch to click-through: a style toggle
/// does not remember what `SetLayeredWindowAttributes` said the last time the style
/// carried `WS_EX_LAYERED`, and skipping it would show one fully transparent frame.
pub(crate) fn set_catching(hwnd: HWND, catching: bool) {
    let ex = if catching {
        (overlay::EX_CATCHING | WS_EX_NOREDIRECTIONBITMAP).0
    } else {
        (overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP).0
    };
    unsafe {
        // Whether it is always on top is its place in the stack, and that is `SetWindowPos`'s alone.
        let top = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, (ex & !WS_EX_TOPMOST.0 | top) as isize);
        if !catching {
            let _ = SetLayeredWindowAttributes(
                hwnd,
                COLORREF(0),
                overlay::CLICK_THROUGH_ALPHA,
                LWA_ALPHA,
            );
        }
    }
}

/// The strip's layered alpha while it rides click-through: a fresh strip fading in.
pub(crate) fn set_alpha(hwnd: HWND, alpha: u8) {
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // Clicking a tab must not move the foreground by itself: the model answers the
        // click with a `Focus` intent, and that is the one thing that may.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
            if msg == WM_LBUTTONDOWN {
                // Capture, so a drag that leaves the strip - which is every drag, the
                // strip being 24 px tall - still reports where the user let go, on
                // this monitor or the next one.
                SetCapture(hwnd);
            } else if msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
            record(hwnd, msg, l);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, w, l)
}

/// One mouse message, in screen coordinates, queued for the pump. The window procedure
/// may no more reach the model than a hook's callback may. Moves are coalesced: the
/// seam is drawn from the newest position and the older ones say nothing.
fn record(hwnd: HWND, msg: u32, l: LPARAM) {
    let mut p = POINT {
        x: (l.0 & 0xFFFF) as u16 as i16 as i32,
        y: ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32,
    };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    let mut q = lock(&EVENTS);
    if msg == WM_MOUSEMOVE && q.last().map(|e| e.0) == Some(WM_MOUSEMOVE) {
        q.pop();
    }
    q.push((msg, p.x as f64, p.y as f64));
    drop(q);
    overlay::wake();
}

// -------------------------------------------------------------------------------------
// The picture
// -------------------------------------------------------------------------------------

/// **The strip's whole picture**: the plank, its hairline, one icon per tab and an
/// accent underline under the active one. No titles and no segments - a title does not
/// fit a narrow column and flickers with the browser's churn.
///
/// Called from `crate::shell::curtain`'s render thread and nowhere else - the one
/// thread that owns the program's Direct2D device context (`spec.md` §1) - whenever
/// [`show`] or [`set_colors`] changed something to draw. Never once per frame: a bare
/// move is `crate::shell::curtain`'s own `SetWindowPos`, and the composed surface keeps
/// showing the same buffer through it (ticket `look/21`).
///
/// `w`/`h` are already this monitor's device pixels - the model's own conversion
/// (`Layout::strip_band`) - so the frame is told `dpi = 96` to draw them 1:1, the same
/// fiction `crate::shell::bar::paint` draws under and for the same reason. `dpi` is used
/// for the one thing here that is a genuine DIP constant of the language: the plank's 8
/// DIP top corners (`spec.md` §9).
pub(crate) fn paint(gpu: &Gpu, surface: &Surface, w: i32, h: i32, dpi: u32, s: &Content) {
    if h <= 0 {
        return;
    }
    let radius = 8.0 * (dpi as f32 / 96.0);
    let _ = gpu.draw(surface, 96, |kit| {
        let d = crate::shell::dress::now();
        let u = dpi as f32 / 96.0;
        if d.on() {
            crate::shell::dress::strip(kit, &d, w as f32, h as f32, u);
        } else {
            // The plank (`spec.md` §9): opaque, rounded on its top corners only - it stands
            // on a column rather than hovering over it - with a hairline along the bottom
            // edge and no shadow, the rule that holds for every surface outside the
            // configurator. Foreign icons drawn on it keep their contrast for free: opacity
            // is what a translucent strip would have cost them.
            kit.fill_top_round_rect(
                0.0,
                0.0,
                w as f32,
                h as f32,
                radius,
                BACKGROUND.load(Ordering::Relaxed),
                1.0,
            );
            kit.fill_rect(0.0, (h - 1) as f32, w as f32, 1.0, STROKE.load(Ordering::Relaxed), 1.0);
        }

        for (i, slot) in s.slots.iter().enumerate() {
            if d.on() {
                if i == s.active {
                    let at = crate::model::frame::Box2::new(slot.left as f32, slot.top as f32, slot.right as f32, slot.bottom as f32);
                    crate::shell::dress::tab(kit, &d, at, s.focused, u);
                }
            } else if i == s.active {
                kit.fill_rect(
                    slot.left as f32,
                    (slot.bottom - UNDERLINE) as f32,
                    (slot.right - slot.left) as f32,
                    UNDERLINE as f32,
                    if s.focused { ACCENT.load(Ordering::Relaxed) } else { STROKE.load(Ordering::Relaxed) },
                    1.0,
                );
            }
            // A dressed strip has air all round and no line at the foot.
            let (pad, line) = if d.on() { (PADDING + 1, 0) } else { (PADDING, UNDERLINE) };
            let size = (slot.bottom - slot.top - 2 * pad).min(slot.right - slot.left - 2 * pad);
            if size <= 0 {
                continue;
            }
            let icon = s.icons.get(i).copied().unwrap_or(0);
            let Some((iw, ih, bgra)) = icons::icon_from_handle(icon) else {
                continue;
            };
            let x = slot.left + (slot.right - slot.left - size) / 2;
            let y = slot.top + (slot.bottom - slot.top - size) / 2 - line;
            // ponytail: keyed by class-icon handle rather than by executable path (the
            // bar's own key), so `Kit`'s never-evicted upload cache grows one entry per
            // distinct handle seen on the strip rather than one per program. Upgrade
            // with an LRU on `Kit::icon` itself, if a very long session ever shows it.
            kit.icon(x as f32, y as f32, size as f32, &format!("tabstrip{icon:x}"), iw, ih, &bgra);
            // A minimized window's tab (ADR 0014): its icon under a veil of the plank's own
            // colour, so it reads as "not on the desktop" in any palette.
            // shortcut: the look is undrawn (ADR 0014, Open); replace with a canvas's look if the owner draws one.
            if s.minimized.get(i).copied().unwrap_or(false) {
                kit.fill_rect(x as f32, y as f32, size as f32, size as f32, BACKGROUND.load(Ordering::Relaxed), 0.6);
            }
        }
    });
}

/// A poisoned lock here would mean a panic while the strip was half-built. There is
/// nothing to recover and nothing to lose: take it anyway.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
