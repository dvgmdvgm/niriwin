//! **KeyTips in pixels** (`.scratch/keytips/spec.md` R6-R10): the UI Automation scan, the
//! badge layer and the click. Every decision - which keys, which labels, what a key means,
//! where a badge sits - is [`crate::model::keytip`]'s; this file reads Windows and writes
//! Windows.
//!
//! * **The scan runs on its own thread, in the multithreaded apartment** (R7). The UIA
//!   client is free-threaded, and a provider that takes seconds to answer (win-vind #289,
//!   Chrome) must not stall the pump. The result waits in a queue and rings the doorbell;
//!   the pump's deadline has usually retired a late one by then, and the mode drops it.
//! * **One cache request, filtered in the provider**: `FindAllBuildCache` over the
//!   descendants with `IsKeyboardFocusable AND IsEnabled AND NOT IsOffscreen`, caching only
//!   the bounding rectangle, in `AutomationElementMode_None` - nothing comes back that the
//!   click needs a live reference for, because the click goes through the pointer.
//! * **Badges are drawn on our own windows**, one click-through overlay per monitor that
//!   has any, never on the screen DC (win-vind #150's flicker). The picture is GDI over a
//!   colour key: the key colour is the hole, every plank is opaque.
//! * **The click is the person's click** (R9): one `SendInput` batch - move to the centre,
//!   press, release, move back - so the pointer is restored in the same ordered stream the
//!   click travels in, not by a `SetCursorPos` racing it.

use crate::shell::win::rect_of;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateSolidBrush, DeleteObject, FillRect, FrameRect, GetMonitorInfoW, GetTextExtentPoint32W,
    InvalidateRect, MonitorFromPoint, SelectObject, SetBkMode, SetTextColor, TextOutW, HDC,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, TRANSPARENT,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    AutomationElementMode_None, CUIAutomation, IUIAutomation, TreeScope_Descendants,
    UIA_BoundingRectanglePropertyId, UIA_IsEnabledPropertyId, UIA_IsKeyboardFocusablePropertyId,
    UIA_IsOffscreenPropertyId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, MOUSE_EVENT_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetCursorPos, GetSystemMetrics, GetWindowRect,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, HTTRANSPARENT, HWND_TOPMOST,
    LWA_COLORKEY, MA_NOACTIVATE, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SWP_NOACTIVATE, SW_SHOWNOACTIVATE, WM_MOUSEACTIVATE, WM_NCHITTEST, WM_PAINT,
};

use crate::model::config::{mix, Palette};
use crate::model::geom::Rect;
use crate::model::keytip;
use crate::shell::overlay;

const CLASS: PCWSTR = w!("NiriWinKeyTips");

/// The hole: every pixel of this colour is not drawn at all. A magenta no palette ships.
const KEY: u32 = 0x00FF_00FF;

/// Air around a badge's letters, in device pixels.
const PAD_X: i32 = 4;
const PAD_Y: i32 = 1;

/// What Q14 says when there is nothing to badge.
const NO_CONTROLS: &str = "No controls";

// -------------------------------------------------------------------------------- scan

/// One finished scan: its id, the targets' screen rectangles in physical pixels, and how
/// long UI Automation took.
pub struct Scan {
    pub id: u64,
    pub targets: Vec<Rect>,
    pub ms: u128,
}

static SCANS: Mutex<Vec<Scan>> = Mutex::new(Vec::new());

/// **The roots of a scan** (R6, Q2): the foreground window, then every visible, uncloaked,
/// unminimized top-level window of the same process that is one of its pop-ups - owned by
/// it, or a captionless `WS_POPUP` (a menu, a drop-down). The program's *other* main
/// windows are not pop-ups, so a second Explorer parked on another workspace stays out.
/// Each with the rectangle its controls must lie inside.
pub fn roots(foreground: HWND) -> Vec<(isize, Rect)> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        GWL_STYLE, GW_OWNER, WS_CAPTION, WS_POPUP,
    };
    let pid = |h: HWND| {
        let mut p = 0u32;
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        p
    };
    let ours = pid(foreground);
    let mut out = vec![(foreground.0 as isize, window_rect(foreground))];
    for h in crate::shell::win::top_level_windows() {
        if h == foreground || pid(h) != ours {
            continue;
        }
        let shown = unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() };
        let mut cloaked = 0u32;
        let _ = unsafe {
            DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4)
        };
        let style = unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32;
        let owned = unsafe { GetWindow(h, GW_OWNER) }.ok() == Some(foreground);
        let menu_like = style & WS_POPUP.0 != 0 && style & WS_CAPTION.0 != WS_CAPTION.0;
        if shown && cloaked == 0 && (owned || menu_like) {
            out.push((h.0 as isize, window_rect(h)));
        }
    }
    out
}

fn window_rect(h: HWND) -> Rect {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    rect_of(r)
}

/// **Start scan `id` off the pump thread.** The answer arrives through [`drain`] and the
/// doorbell, however late; dropping a late one is the mode's job.
///
/// ponytail: one thread per chord, never joined. A provider that hangs for good keeps its
/// thread for good, and pressing the chord at it again adds another; one standing scan
/// thread with a queue goes in if a log ever shows a scan that never answered.
pub fn scan(id: u64, roots: Vec<(isize, Rect)>) {
    std::thread::spawn(move || {
        let began = Instant::now();
        let targets = uia_targets(&roots).unwrap_or_default();
        let ms = began.elapsed().as_millis();
        lock(&SCANS).push(Scan { id, targets, ms });
        overlay::wake();
    });
}

/// Every scan that finished since the last call.
pub fn drain() -> Vec<Scan> {
    std::mem::take(&mut *lock(&SCANS))
}

fn uia_targets(roots: &[(isize, Rect)]) -> windows::core::Result<Vec<Rect>> {
    unsafe {
        // A fresh thread, so the apartment is ours to choose.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED).ok();
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let cache = uia.CreateCacheRequest()?;
        cache.AddProperty(UIA_BoundingRectanglePropertyId)?;
        cache.SetAutomationElementMode(AutomationElementMode_None)?;
        let (yes, no) = (VARIANT::from(true), VARIANT::from(false));
        let focusable = uia.CreatePropertyCondition(UIA_IsKeyboardFocusablePropertyId, &yes)?;
        let enabled = uia.CreatePropertyCondition(UIA_IsEnabledPropertyId, &yes)?;
        let onscreen = uia.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &no)?;
        let condition = uia.CreateAndCondition(&uia.CreateAndCondition(&focusable, &enabled)?, &onscreen)?;

        let mut out: Vec<Rect> = Vec::new();
        for (hwnd, window) in roots {
            let Ok(root) = uia.ElementFromHandle(HWND(*hwnd as *mut _)) else {
                continue;
            };
            let Ok(found) = root.FindAllBuildCache(TreeScope_Descendants, &condition, &cache) else {
                continue;
            };
            for i in 0..found.Length().unwrap_or(0) {
                let Ok(r) = found.GetElement(i).and_then(|e| e.CachedBoundingRectangle()) else {
                    continue;
                };
                let r = rect_of(r);
                // A centre on no monitor is a click that cannot land - a column scrolled
                // half off the glass reports its far half as on screen often enough.
                let centre = POINT { x: (r.x + r.w / 2.0) as i32, y: (r.y + r.h / 2.0) as i32 };
                if keytip::earns_keytip(r, *window)
                    && !MonitorFromPoint(centre, MONITOR_DEFAULTTONULL).is_invalid()
                    && !out.contains(&r)
                {
                    out.push(r);
                }
            }
        }
        Ok(out)
    }
}

/// **Ring the doorbell `ms` from now** - the scan's deadline and the notice's second
/// (R7, R10). A sleeping thread rather than a fourth timer in `observe`: the pump compares
/// its own clock when woken, so a ring that comes for nothing costs one comparison.
///
/// One sleeper at a time (audit F-OVR-5): a ring already due no later than this one covers
/// it - the pump re-arms on that wake - so a wake loop no longer spawns a thread per wake.
pub fn ring_in(ms: u64) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PENDING: AtomicU64 = AtomicU64::new(0);
    static BASE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let now = BASE.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64;
    let due = now + ms;
    let pending = PENDING.load(Ordering::Relaxed);
    if pending > now && pending <= due {
        return;
    }
    PENDING.store(due, Ordering::Relaxed);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(ms));
        let _ = PENDING.compare_exchange(due, 0, Ordering::Relaxed, Ordering::Relaxed);
        overlay::wake();
    });
}

// ------------------------------------------------------------------------------- click

/// **The click** (R9): to the centre, press, release, and back to where the pointer was,
/// as one ordered batch. `MOUSEEVENTF_VIRTUALDESK`, or the coordinates collapse onto the
/// primary monitor the moment a second one is attached (`docs/agents/environment.md`).
pub fn click(target: Rect, right: bool) {
    let mut back = POINT::default();
    let _ = unsafe { GetCursorPos(&mut back) };
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        )
    };
    // The inverse of Windows' own `pixel = dx * size / 65536`, rounded up so the pointer
    // lands on the pixel asked for and not one short of it.
    let norm = |p: i32, origin: i32, size: i32| (((p - origin) as i64 * 65536 + size as i64 - 1) / size as i64) as i32;
    let at = |x: i32, y: i32| (norm(x, vx, vw), norm(y, vy, vh));
    let mouse = |(dx, dy): (i32, i32), flags: MOUSE_EVENT_FLAGS| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    let travel = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    let centre = at((target.x + target.w / 2.0) as i32, (target.y + target.h / 2.0) as i32);
    let (down, up) = match right {
        true => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
        false => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
    };
    let inputs = [
        mouse(centre, travel),
        mouse(centre, down | travel),
        mouse(centre, up | travel),
        mouse(at(back.x, back.y), travel),
    ];
    unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
}

// ---------------------------------------------------------------------------- picture

/// One plank: the rectangle it is anchored to (a control's, or the window's for the
/// notice), its text, and how many leading letters are typed and drawn dimmed.
#[derive(Clone)]
pub struct Badge {
    pub at: Rect,
    pub text: String,
    pub typed: usize,
    /// The notice sits at the centre of `at`; a KeyTip at its top-left corner.
    pub centred: bool,
}

struct Picture {
    badges: Vec<Badge>,
    background: u32,
    foreground: u32,
    stroke: u32,
}

static PICTURE: Mutex<Picture> = Mutex::new(Picture {
    badges: Vec::new(),
    background: 0,
    foreground: 0,
    stroke: 0,
});

/// The layers standing now: window and its monitor's rectangle. Pump thread only - the
/// windows were made there and their messages are dispatched there.
static LAYERS: Mutex<Vec<(isize, Rect)>> = Mutex::new(Vec::new());

/// **Draw these badges**, from the pump, every time the prefix moves and never otherwise
/// (the "zero repaints at rest" invariant). A layer opens on each monitor that holds a
/// badge and closes on each that no longer does.
pub fn show(badges: Vec<Badge>, palette: &Palette) {
    let monitors: Vec<Rect> = {
        let mut m: Vec<Rect> = Vec::new();
        for b in &badges {
            let r = monitor_of(&b.at);
            if !m.contains(&r) {
                m.push(r);
            }
        }
        m
    };
    {
        let mut p = lock(&PICTURE);
        p.badges = badges;
        p.background = palette.background;
        p.foreground = palette.foreground;
        p.stroke = palette.stroke();
    }
    // Taken out and put back rather than held: a window procedure of this very class
    // locks the list, and Win32 may call one from inside any of the calls below.
    let mut layers = std::mem::take(&mut *lock(&LAYERS));
    layers.retain(|(h, mon)| {
        let keep = monitors.contains(mon);
        if !keep {
            let _ = unsafe { DestroyWindow(HWND(*h as *mut _)) };
        }
        keep
    });
    for mon in monitors {
        if let Some((h, _)) = layers.iter().find(|(_, m)| *m == mon) {
            let _ = unsafe { InvalidateRect(Some(HWND(*h as *mut _)), None, true) };
            continue;
        }
        let at = (mon.x as i32, mon.y as i32, mon.w as i32, mon.h as i32);
        let Some(h) = overlay::open(CLASS, w!("NiriWin KeyTips"), Some(wnd_proc), overlay::Brush::Solid(KEY), overlay::EX_CLICK_THROUGH, at)
        else {
            continue;
        };
        unsafe {
            let _ = SetLayeredWindowAttributes(h, COLORREF(KEY), 0, LWA_COLORKEY);
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), at.0, at.1, at.2, at.3, SWP_NOACTIVATE);
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        layers.push((h.0 as isize, mon));
    }
    *lock(&LAYERS) = layers;
}

/// The "No controls" plank, centred on the target window (R10).
pub fn notice(window: Rect, palette: &Palette) {
    let text = NO_CONTROLS.to_string();
    show(vec![Badge { at: window, text, typed: 0, centred: true }], palette);
}

/// Every layer gone.
pub fn hide() {
    lock(&PICTURE).badges.clear();
    let layers = std::mem::take(&mut *lock(&LAYERS));
    for (h, _) in layers {
        let _ = unsafe { DestroyWindow(HWND(h as *mut _)) };
    }
}

/// The monitor a badge belongs to: the one under its anchor's centre.
fn monitor_of(r: &Rect) -> Rect {
    let centre = POINT { x: (r.x + r.w / 2.0) as i32, y: (r.y + r.h / 2.0) as i32 };
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST), &mut info);
    }
    rect_of(info.rcMonitor)
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let mon = lock(&LAYERS)
                .iter()
                .find(|(h, _)| *h == hwnd.0 as isize)
                .map(|(_, m)| *m);
            overlay::paint(hwnd, KEY, |hdc| {
                if let Some(mon) = mon {
                    draw(hdc, mon);
                }
            });
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

/// Every badge on this monitor, as planks: opaque background, a hairline, the letters.
fn draw(hdc: HDC, mon: Rect) {
    let p = lock(&PICTURE);
    unsafe {
        SelectObject(hdc, overlay::ui_font());
        SetBkMode(hdc, TRANSPARENT);
        let fill = CreateSolidBrush(COLORREF(overlay::bgr(p.background)));
        let line = CreateSolidBrush(COLORREF(overlay::bgr(p.stroke)));
        let dim = overlay::bgr(mix(p.background, p.foreground, 0.45));
        let ink = overlay::bgr(p.foreground);
        for b in p.badges.iter().filter(|b| monitor_of(&b.at) == mon) {
            let text: Vec<u16> = b.text.to_uppercase().encode_utf16().collect();
            let mut size = Default::default();
            let _ = GetTextExtentPoint32W(hdc, &text, &mut size);
            let (w, h) = (size.cx + 2 * PAD_X, size.cy + 2 * PAD_Y);
            let anchor = match b.centred {
                true => Rect::new(b.at.x + (b.at.w - w as f64) / 2.0, b.at.y + (b.at.h - h as f64) / 2.0, 0.0, 0.0),
                false => b.at,
            };
            let (x, y) = keytip::badge_at(anchor, (w as f64, h as f64), mon);
            let (x, y) = ((x - mon.x) as i32, (y - mon.y) as i32);
            let plank = RECT { left: x, top: y, right: x + w, bottom: y + h };
            FillRect(hdc, &plank, fill);
            FrameRect(hdc, &plank, line);
            let typed = b.typed.min(text.len());
            SetTextColor(hdc, COLORREF(dim));
            let _ = TextOutW(hdc, x + PAD_X, y + PAD_Y, &text[..typed]);
            let mut lead = Default::default();
            let _ = GetTextExtentPoint32W(hdc, &text[..typed], &mut lead);
            SetTextColor(hdc, COLORREF(ink));
            let _ = TextOutW(hdc, x + PAD_X + lead.cx, y + PAD_Y, &text[typed..]);
        }
        let _ = DeleteObject(fill.into());
        let _ = DeleteObject(line.into());
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
