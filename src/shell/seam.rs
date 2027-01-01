//! **The veil and the region of a window crossing an internal monitor seam**
//! (`.scratch/seam-edge/spec.md`). The model decides who crosses (`OverlayHint::SeamCut`) and
//! the arithmetic is `model::seam_veil`; this file only carries it out, on the pump thread.
//!
//! * The **veil** is a click-through overlay of the curtain's family over the window's
//!   overhang, drawn from live DWM thumbnails of the ordinary windows under it (bottom first,
//!   the desktop under all of them), at the bottom of the topmost band: above every ordinary
//!   window, below menus, tooltips, the taskbar and our own overlays.
//! * The **region** takes the overhang out of the window's hit-testing, so input falls
//!   through to whatever is really there.
//! * **Cover first, uncover last**: [`cover`] runs before the intents of a pass (so before the
//!   placement batch) and holds the wider of the old and new veil and region; [`settle`] runs
//!   after and measures the real window rectangle, then shrinks or drops.
//!
//! * [`refresh`] runs after every pump tick or event and keeps the picture and the depth true.
//!
//! shortcut: a new crossing's region is set after the batch (nothing to widen before it).

use std::cell::RefCell;
use std::collections::HashMap;

use windows::Win32::System::Threading::GetCurrentProcessId;

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmRegisterThumbnail, DwmUnregisterThumbnail, DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES,
    DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
};
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, SetWindowRgn, HGDIOBJ, HRGN};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, GetClassNameW, GetShellWindow, GetTopWindow, GetWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SetLayeredWindowAttributes, SetWindowPos,
    GWL_EXSTYLE, GW_HWNDNEXT, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_SHOWWINDOW, WS_EX_NOREDIRECTIONBITMAP,
};

use crate::model::attrs::WS_EX_TOPMOST;
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::{OverlayHint, PlacementIntent};
use crate::model::events::MonitorDesc;
use crate::model::rescue;
use crate::model::seam_veil::{cover_first, crop, floor, on_floor, region, sources, stays, veils};
use crate::shell::win::rect_of;
use crate::shell::{desktop, overlay, win};

struct Veil {
    hwnd: HWND,
    /// Where it stands now.
    extent: Rect,
    thumbs: Vec<isize>,
    /// The sources the picture was last built from; [`refresh`] repaints when they differ.
    seen: Vec<(isize, Rect)>,
}

struct Crossing {
    monitor: MonitorId,
    bounds: Rect,
    /// Which edges of `bounds` are seams (`[left, right]`), as the model last said.
    seams: [bool; 2],
    /// The pass named this window again; a crossing not named by the pass that speaks for its
    /// monitor has ended.
    named: bool,
    /// A veil exists only once its window opened, so a failed open is retried next pass.
    veils: [Option<Veil>; 2],
    /// Last region written, in window coordinates, so a still window is not re-cut.
    cut: Option<Rect>,
    /// The window's own region before ours (`Some(None)`: it had none), put back whenever our
    /// cut is removed. `None` until the first cut. A crash cannot restore it: rescue clears.
    own: Option<Option<HRGN>>,
}

thread_local! {
    static STATE: RefCell<HashMap<WindowId, Crossing>> = RefCell::new(HashMap::new());
    /// The windows (id, process) last written to the record in `.\data\`.
    static RECORDED: RefCell<Vec<(u64, u32)>> = const { RefCell::new(Vec::new()) };
    /// The pass moved windows: a veil painted before the batch shows the old places of its sources.
    static MOVED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Every crossing window (handle, its own monitor), as `sources` reads it; retaken by each
    /// entry point before it paints.
    static CROSSING: RefCell<Vec<(isize, Rect)>> = const { RefCell::new(Vec::new()) };
    /// Every veil that is up.
    static VEILS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

/// Retake [`CROSSING`] from the crossings on record plus `extra` (a pass's new ones).
fn note_crossing(state: &HashMap<WindowId, Crossing>, extra: impl Iterator<Item = (WindowId, Rect)>) {
    let all = state.iter().map(|(id, c)| (*id, c.bounds)).chain(extra);
    CROSSING.set(all.map(|(id, b)| (win::hwnd_of(id).0 as isize, b)).collect());
}

fn extent(c: &Crossing) -> [Option<Rect>; 2] {
    [0, 1].map(|i| c.veils[i].as_ref().map(|v| v.extent))
}

/// Before the pass's intents are applied: raise or widen every veil and region the pass asks
/// for, and mark the crossings it no longer names. Nothing is lowered here.
pub fn cover(intents: &[PlacementIntent], topology: &[MonitorDesc]) {
    MOVED.set(intents.iter().any(|i| matches!(i, PlacementIntent::Batch(_))));
    STATE.with_borrow_mut(|state| {
        // A crossing of a monitor that is no longer on the desk is over: no pass will ever
        // name it again, so `settle` takes its veil and its cut down now (audit F-MON-4).
        for c in state.values_mut().filter(|c| !topology.iter().any(|m| m.id == c.monitor)) {
            c.named = false;
        }
        let pass = intents.iter().flat_map(|i| match i {
            PlacementIntent::Overlay { monitor, hints } => {
                let bounds = topology.iter().find(|m| m.id == *monitor).map(|m| m.bounds);
                hints
                    .iter()
                    .filter_map(|h| match (h, bounds) {
                        (OverlayHint::SeamCut { id, .. }, Some(b)) => Some((*id, b)),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            }
            _ => Vec::new(),
        });
        note_crossing(state, pass);
        for intent in intents {
            let PlacementIntent::Overlay { monitor, hints } = intent else { continue };
            let Some(bounds) = topology.iter().find(|m| m.id == *monitor).map(|m| m.bounds) else { continue };
            for c in state.values_mut().filter(|c| c.monitor == *monitor) {
                c.named = false;
            }
            for h in hints {
                let OverlayHint::SeamCut { id, whole, seams, .. } = h else { continue };
                let c = state.entry(*id).or_insert_with(|| Crossing {
                    monitor: *monitor,
                    bounds,
                    seams: *seams,
                    named: true,
                    veils: [None, None],
                    cut: None,
                    own: None,
                });
                c.named = true;
                c.monitor = *monitor;
                c.bounds = bounds;
                c.seams = *seams;
                let held = cover_first(extent(c), veils(*whole, bounds, *seams));
                put_up(*id, c, held);
                // Widen the cut the same way: the wider of the old and the new, narrowed in settle.
                if let Some(old) = c.cut {
                    write_region(win::hwnd_of(*id), c, old.union(region(*whole, bounds, *seams)));
                }
            }
        }
    });
}

/// After the pass's intents are applied: the veil and the region are re-measured on the
/// window's real rectangle (a window that refused its width is covered by what it really is),
/// and a crossing that ended or died loses both.
pub fn settle() {
    let moved = MOVED.replace(false);
    STATE.with_borrow_mut(|state| {
        note_crossing(state, std::iter::empty());
        state.retain(|id, c| {
            let hwnd = win::hwnd_of(*id);
            let exists = unsafe { IsWindow(Some(hwnd)) }.as_bool();
            let alive = exists && !unsafe { IsIconic(hwnd) }.as_bool();
            // The frame, the space the model and the veil speak; the region's x-range is the
            // same screen span whichever rectangle it is cut from.
            let frame = if c.named && alive { win::frame_bounds(hwnd).map(rect_of) } else { None };
            let Some(f) = frame else {
                put_up(*id, c, [None, None]);
                clear_region(hwnd, exists, c);
                return false;
            };
            put_up(*id, c, veils(f, c.bounds, c.seams));
            // Two windows crossing one seam are each other's sources (the double cross).
            if moved {
                for v in c.veils.iter_mut().flatten() {
                    repaint(v, v.extent, hwnd);
                }
            }
            set_region(hwnd, c);
            true
        });
        let mut ids: Vec<(u64, u32)> = state
            .iter()
            .filter(|(_, c)| c.cut.is_some())
            .map(|(id, _)| (id.0, pid_of(win::hwnd_of(*id))))
            .collect();
        ids.sort_unstable();
        RECORDED.with_borrow_mut(|last| {
            if *last != ids {
                write_record(&ids);
                *last = ids;
            }
        });
    });
}

/// The clean exit, in process: every window we cut gets its **own** region back (and the ones
/// that died have ours freed), every veil goes, and the record is erased. Runs before
/// [`uncut_recorded`], which can only strip regions and would take a shaped window's shape.
pub fn release_all() {
    STATE.with_borrow_mut(|state| {
        for (id, mut c) in state.drain() {
            let hwnd = win::hwnd_of(id);
            let exists = unsafe { IsWindow(Some(hwnd)) }.as_bool();
            put_up(id, &mut c, [None, None]);
            clear_region(hwnd, exists, &mut c);
        }
    });
    RECORDED.with_borrow_mut(Vec::clear);
    write_record(&[]);
}

/// Which windows carry our region, where the watchdog and the clean exit can read it.
fn write_record(windows: &[(u64, u32)]) {
    let path = crate::shell::log::data_dir().join(rescue::CUT_RECORD);
    if windows.is_empty() {
        let _ = std::fs::remove_file(path);
    } else {
        let windows: Vec<(WindowId, u32)> = windows.iter().map(|(i, pid)| (WindowId(*i), *pid)).collect();
        let _ = std::fs::write(path, rescue::render_cut_record(&windows));
    }
}

/// Out of process (watchdog, startup; the clean exit after [`release_all`]): drop the region of
/// every recorded window that still exists as the same process's window, then erase the
/// record. Returns how many were put back.
pub fn uncut_recorded() -> usize {
    let path = crate::shell::log::data_dir().join(rescue::CUT_RECORD);
    let Ok(text) = std::fs::read_to_string(&path) else { return 0 };
    let ids = rescue::uncut_plan(&text, |id, pid| {
        let hwnd = win::hwnd_of(id);
        unsafe { IsWindow(Some(hwnd)) }.as_bool() && pid_of(hwnd) == pid
    });
    for id in &ids {
        // A hung window would hold the exit forever: its cut is left for the next start.
        if win::answers(win::hwnd_of(*id)) {
            unsafe { SetWindowRgn(win::hwnd_of(*id), None, true) };
        }
    }
    let _ = std::fs::remove_file(path);
    ids.len()
}

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn window_rect(hwnd: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut r) }.ok().map(|_| rect_of(r))
}

fn put_up(id: WindowId, c: &mut Crossing, want: [Option<Rect>; 2]) {
    let me = win::hwnd_of(id);
    for i in 0..2 {
        let Some(r) = want[i] else {
            if let Some(v) = c.veils[i].take() {
                drop_veil(v);
            }
            continue;
        };
        let mut v = match c.veils[i].take() {
            Some(v) if stays(v.extent, r) => {
                c.veils[i] = Some(v);
                continue;
            }
            Some(v) => v,
            None => {
                let hwnd = open_veil(r);
                if hwnd.is_invalid() {
                    continue;
                }
                Veil { hwnd, extent: r, thumbs: Vec::new(), seen: Vec::new() }
            }
        };
        // Shown by the same call: a hidden window placed first and shown after goes to the top
        // of the band (measured), over the bars, for the tick until `refresh` puts it back.
        unsafe {
            let _ = SetWindowPos(
                v.hwnd,
                bottom_of_topmost(v.hwnd),
                r.x as i32,
                r.y as i32,
                r.w as i32,
                r.h as i32,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        if above(me, v.hwnd) {
            under(me, v.hwnd);
        }
        repaint(&mut v, r, me);
        v.extent = r;
        c.veils[i] = Some(v);
    }
}

fn open_veil(at: Rect) -> HWND {
    const CLASS: PCWSTR = w!("NiriWinSeamVeil");
    let Some(hwnd) = overlay::open(
        CLASS,
        w!("NiriWin seam veil"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        (at.x as i32, at.y as i32, at.w as i32, at.h as i32),
    ) else {
        return HWND::default();
    };
    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), overlay::CLICK_THROUGH_ALPHA, LWA_ALPHA);
    }
    VEILS.with_borrow_mut(|v| v.push(hwnd.0 as isize));
    hwnd
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn drop_veil(v: Veil) {
    VEILS.with_borrow_mut(|all| all.retain(|h| *h != v.hwnd.0 as isize));
    for t in v.thumbs {
        unsafe {
            let _ = DwmUnregisterThumbnail(t);
        }
    }
    unsafe {
        let _ = DestroyWindow(v.hwnd);
    }
}

/// Where to insert the veil so it is the lowest of the topmost band: directly after the last
/// visible topmost window that is not itself. Hidden windows are skipped: one without the
/// topmost bit sits right under the top of the band (measured), and stopping there put the
/// veil above the bars and the taskbar.
fn bottom_of_topmost(me: HWND) -> Option<HWND> {
    let last = floor(&topmost_band(), &aside(me));
    Some(last.map_or(HWND_TOPMOST, |h| HWND(h as *mut core::ffi::c_void)))
}

/// The visible windows down to the first ordinary one, that one included.
fn topmost_band() -> Vec<(isize, bool)> {
    let mut out = Vec::new();
    let mut cur = unsafe { GetTopWindow(None) }.ok();
    while let Some(h) = cur {
        if unsafe { IsWindowVisible(h) }.as_bool() {
            let topmost = unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST != 0;
            out.push((h.0 as isize, topmost));
            if !topmost {
                break;
            }
        }
        cur = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok();
    }
    out
}

/// The windows a veil's depth is not measured by ([`floor`]).
fn aside(me: HWND) -> Vec<isize> {
    let mut out = vec![me.0 as isize];
    CROSSING.with_borrow(|c| out.extend(c.iter().map(|c| c.0)));
    VEILS.with_borrow(|v| out.extend(v));
    out
}

/// Rebuild the veil's picture: the desktop, then every ordinary window under it bottom first
/// (DWM composes in registration order), each cropped to the veil in its own coordinates.
fn repaint(v: &mut Veil, rect: Rect, crossing: HWND) {
    // The old picture goes only once the new one is up: unregistered first, a composed frame
    // between the two showed the veil empty and the window under it through it.
    let old = std::mem::take(&mut v.thumbs);
    let desk = unsafe { GetShellWindow() };
    let found = current_sources(rect, crossing, desk);
    let mut sources = vec![(desk, window_rect(desk).unwrap_or(rect))];
    sources.extend(found.iter().map(|(h, r)| (HWND(*h as *mut core::ffi::c_void), *r)));
    v.seen = found;
    for (s, r) in sources {
        let Some((dest, from)) = crop(rect, r) else { continue };
        let Ok(t) = (unsafe { DwmRegisterThumbnail(v.hwnd, s) }) else { continue };
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: to_rect(dest),
            rcSource: to_rect(from),
            opacity: 255,
            fVisible: BOOL::from(true),
            fSourceClientAreaOnly: BOOL::from(false),
        };
        if unsafe { DwmUpdateThumbnailProperties(t, &props) }.is_err() {
            unsafe {
                let _ = DwmUnregisterThumbnail(t);
            }
            continue;
        }
        v.thumbs.push(t);
    }
    for t in old {
        unsafe {
            let _ = DwmUnregisterThumbnail(t);
        }
    }
}

/// What the veil over `rect` is drawn from right now: the z-order walk (ordinary windows,
/// unmanaged dialogs and popups included), reduced by the model.
fn current_sources(rect: Rect, crossing: HWND, desk: HWND) -> Vec<(isize, Rect)> {
    let snapshot: Vec<(isize, Rect, Rect, bool)> = band_with_ring()
        .into_iter()
        .filter_map(|h| {
            let r = window_rect(h)?;
            let f = win::frame_bounds(h).map(rect_of).unwrap_or(r);
            Some((h.0 as isize, r, f, h != desk && shown(h)))
        })
        .collect();
    CROSSING.with_borrow(|all| sources(&snapshot, rect, crossing.0 as isize, all))
}

/// The ordinary band with our focus ring and tab strips kept at their depth: at rest they sit in the band
/// right under their windows (`shell::curtain::show_ring`, `rest_strip`), so they are under the veil and have
/// to be among its sources, or the veil eats them.
fn band_with_ring() -> Vec<HWND> {
    let us = unsafe { GetCurrentProcessId() };
    let mut out = Vec::with_capacity(128);
    let mut cur = unsafe { GetTopWindow(None) }.ok();
    while let Some(h) = cur {
        if unsafe { IsWindowVisible(h) }.as_bool()
            && unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST == 0
            && (pid_of(h) != us || is_ring(h) || crate::shell::tab_strip::is(h))
        {
            out.push(h);
        }
        cur = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok();
    }
    out
}

fn is_ring(h: HWND) -> bool {
    let mut buf = [0u16; 32];
    let n = unsafe { GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n]) == "NiriWinRing"
}

/// Called after every pump tick or event: a veil whose sources changed (a window shown,
/// hidden, destroyed, moved, resized or reordered under it, a workspace switch, the crossing
/// window's own move) is repainted, and a crossing window that has got above its veil (an
/// always-on-top window raising itself) is put back under it. Free when nothing crosses.
pub fn refresh() {
    STATE.with_borrow_mut(|state| {
        if state.is_empty() {
            return;
        }
        note_crossing(state, std::iter::empty());
        let desk = unsafe { GetShellWindow() };
        for (id, c) in state.iter_mut() {
            let me = win::hwnd_of(*id);
            for v in c.veils.iter_mut().flatten() {
                if !lowest_topmost(v.hwnd) {
                    unsafe {
                        let _ = SetWindowPos(v.hwnd, bottom_of_topmost(v.hwnd), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                    }
                }
                if current_sources(v.extent, me, desk) != v.seen {
                    repaint(v, v.extent, me);
                }
                if above(me, v.hwnd) {
                    under(me, v.hwnd);
                }
            }
        }
    });
}

/// No visible topmost window is below `veil` but the ones it lies over ([`floor`]). Something at the start of a curtain episode
/// leaves the veil at the top of the band, over the bars and the taskbar (z-order dump), so
/// [`refresh`] checks and puts it back.
fn lowest_topmost(veil: HWND) -> bool {
    on_floor(&topmost_band(), veil.0 as isize, &aside(veil))
}

/// `a` is above `b` in the topmost band's walk. Only a topmost window can be above the veil.
fn above(a: HWND, b: HWND) -> bool {
    if unsafe { GetWindowLongPtrW(a, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST == 0 {
        return false;
    }
    let mut cur = unsafe { GetTopWindow(None) }.ok();
    while let Some(h) = cur {
        if h == b {
            return false;
        }
        if h == a {
            return true;
        }
        cur = unsafe { GetWindow(h, GW_HWNDNEXT) }.ok();
    }
    false
}

/// Put `window` directly below `veil`; an always-on-top window stays always-on-top.
fn under(window: HWND, veil: HWND) {
    unsafe {
        let _ = SetWindowPos(window, Some(veil), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// Not minimized and not cloaked (another native desktop, a suspended UWP shell).
fn shown(h: HWND) -> bool {
    desktop::cloak(h) == Some(0) && !unsafe { IsIconic(h) }.as_bool()
}

fn set_region(hwnd: HWND, c: &mut Crossing) {
    let Some(wr) = window_rect(hwnd) else { return };
    let r = region(wr, c.bounds, c.seams);
    if c.cut != Some(r) {
        write_region(hwnd, c, r);
    }
}

fn write_region(hwnd: HWND, c: &mut Crossing, r: Rect) {
    // `SetWindowRgn` waits on the window's thread: a hung window is cut on a later pass.
    if c.cut == Some(r) || !win::answers(hwnd) {
        return;
    }
    if c.own.is_none() {
        let tmp = unsafe { CreateRectRgn(0, 0, 0, 0) };
        c.own = Some(if unsafe { GetWindowRgn(hwnd, tmp) }.0 == 0 {
            let _ = unsafe { DeleteObject(HGDIOBJ(tmp.0)) };
            None
        } else {
            Some(tmp)
        });
    }
    // The system owns the region from here on.
    let rgn = unsafe { CreateRectRgn(r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32) };
    unsafe { SetWindowRgn(hwnd, Some(rgn), true) };
    c.cut = Some(r);
}

fn clear_region(hwnd: HWND, alive: bool, c: &mut Crossing) {
    let Some(own) = c.own.take() else { return };
    match (alive, own) {
        (true, own) if win::answers(hwnd) => unsafe { SetWindowRgn(hwnd, own, true) },
        (true, Some(own)) => {
            let _ = unsafe { DeleteObject(HGDIOBJ(own.0)) };
            0
        }
        (true, None) => 0,
        (false, Some(own)) => {
            let _ = unsafe { DeleteObject(HGDIOBJ(own.0)) };
            0
        }
        (false, None) => 0,
    };
}

fn to_rect(r: Rect) -> RECT {
    RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 }
}
