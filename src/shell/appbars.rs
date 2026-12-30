//! **Every edge that is on is an application bar on its own side** (unified-shell ticket 12;
//! `side-appbars-live-check.md`: left, right and bottom behave as the top does, no side needs the
//! `SPI_SETWORKAREA` fallback). The thickness each side asks for is the layout function's
//! reservation ([`appbar_wants`]); [`Docks::apply`] is the whole of what is done about it, over a
//! [`Port`] so a test can stand in for the system.
//!
//! The top is one of them in every layout; in the Bar layout its answer is also where the band is
//! drawn ([`answered`]); a fullscreen program in front is the frame's `step_aside`, not
//! `ABN_FULLSCREENAPP` - the shell took our own monitor-sized topmost pair for one and the pair
//! bounced over and under the taskbar several times a second. Nothing is persisted: no `ABM_SETSTATE`, no `SPIF_UPDATEINIFILE`, no registry. The OS drops a
//! dead process's registrations at once, so a crash gives the work area back as it does today.
//!
//! The live check's three findings, as code: the display changing re-runs QUERYPOS/SETPOS (the
//! bar's rectangle is not moved by the OS), `TaskbarCreated` registers every side afresh (a new
//! Explorer forgets them), and a hidden taskbar's reservation stays the takeover's business.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    ABN_POSCHANGED, APPBARDATA,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, RegisterWindowMessageW, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
    HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SW_SHOWNA, WM_APP, WM_DISPLAYCHANGE,
};

use crate::model::config::Config;
use crate::model::ids::MonitorId;
use crate::model::shell_config::{ShellSettings, Side};
use crate::model::shell_layout::{appbar_wants, Rc, Want};
use crate::shell::monitors::MonitorInfo;
use crate::shell::overlay;

/// The appbar callback message. `WM_APP` is the keyboard thread's doorbell and `WM_APP + 1` is the
/// tray's, so this one sits next to them.
const WM_BAR: u32 = WM_APP + 2;

/// What the apply step asks of the system.
pub trait Port {
    /// A new registration for `side` of `monitor`; false when refused.
    fn open(&mut self, monitor: MonitorId, side: Side) -> bool;
    /// `ABM_QUERYPOS` then `ABM_SETPOS`; the answer is the rectangle the shell approved, whose
    /// thickness is `thickness` whatever it moved.
    fn dock(&mut self, monitor: MonitorId, side: Side, want: Rc, thickness: i32) -> Rc;
    fn close(&mut self, monitor: MonitorId, side: Side);
    /// Around every run of system calls: `true` before it, `false` after. The tray host is a
    /// `Shell_TrayWnd` above Explorer's and `SHAppBarMessage` goes to the first one in the
    /// z-order, with a shared-memory handle only its own owner can open; so for the length of
    /// the calls Explorer's tray is the one that answers.
    fn direct(&mut self, _on: bool) {}
}

/// The registrations held, each with what was asked and what the shell answered.
#[derive(Default)]
pub struct Docks {
    held: Vec<(Want, Rc)>,
}

impl Docks {
    /// Make the registrations match `wants`: a side that went is removed, a new one is registered,
    /// a changed one (or every one, when `force`) is docked again; the rest is left alone.
    /// Returns whether anything was asked of the system.
    pub fn apply(&mut self, port: &mut impl Port, wants: &[Want], force: bool) -> bool {
        let key = |w: &Want| (w.monitor, w.side);
        let asks = self.held.iter().any(|(h, _)| !wants.iter().any(|w| key(w) == key(h)))
            || wants.iter().any(|w| self.held.iter().find(|(h, _)| key(h) == key(w)).is_none_or(|(h, _)| h != w || force));
        if !asks {
            return false;
        }
        port.direct(true);
        let moved = self.apply_asked(port, wants, force);
        port.direct(false);
        moved
    }

    fn apply_asked(&mut self, port: &mut impl Port, wants: &[Want], force: bool) -> bool {
        let mut moved = false;
        let key = |w: &Want| (w.monitor, w.side);
        self.held.retain(|(h, _)| {
            let keep = wants.iter().any(|w| key(w) == key(h));
            if !keep {
                port.close(h.monitor, h.side);
                moved = true;
            }
            keep
        });
        for w in wants {
            match self.held.iter_mut().find(|(h, _)| key(h) == key(w)) {
                Some((h, answer)) => {
                    if h == w && !force {
                        continue;
                    }
                    *answer = port.dock(w.monitor, w.side, w.rect, w.thickness);
                    *h = *w;
                }
                None => {
                    if !port.open(w.monitor, w.side) {
                        continue;
                    }
                    let answer = port.dock(w.monitor, w.side, w.rect, w.thickness);
                    self.held.push((*w, answer));
                }
            }
            moved = true;
        }
        moved
    }

    /// Every registration given back. Returns whether there was one.
    pub fn reset(&mut self, port: &mut impl Port) -> bool {
        let any = !self.held.is_empty();
        if any {
            port.direct(true);
        }
        for (h, _) in self.held.drain(..) {
            port.close(h.monitor, h.side);
        }
        if any {
            port.direct(false);
        }
        any
    }

    /// Whether some work area (`(monitor, rcWork)`) reaches into a band reserved on that monitor:
    /// what a sleep, a wake or a restarted Explorer leaves behind without a message.
    pub fn stale(&self, work: &[(MonitorId, Rc)]) -> bool {
        work.iter().any(|&(m, w)| self.clear(m, w) != w)
    }

    /// `work` of `monitor` pulled clear of every band the shell answered there.
    pub fn clear(&self, monitor: MonitorId, work: Rc) -> Rc {
        clear_of(self.held.iter().filter(|(h, _)| h.monitor == monitor).map(|(h, a)| (h.side, *a)), work)
    }

    /// Where the shell put `side` of `monitor`'s bar.
    pub fn answered(&self, monitor: MonitorId, side: Side) -> Option<Rc> {
        self.held.iter().find(|(h, _)| h.monitor == monitor && h.side == side).map(|(_, a)| *a)
    }

    /// Every answer the shell gave, by monitor and side.
    fn answers(&self) -> Vec<(MonitorId, Side, Rc)> {
        self.held.iter().map(|(h, a)| (h.monitor, h.side, *a)).collect()
    }
}

fn clear_of(bands: impl Iterator<Item = (Side, Rc)>, work: Rc) -> Rc {
    let (mut l, mut t, mut r, mut b) = work;
    for (side, a) in bands {
        match side {
            Side::Top => t = t.max(a.3),
            Side::Bottom => b = b.min(a.1),
            Side::Left => l = l.max(a.2),
            Side::Right => r = r.min(a.0),
        }
    }
    (l, t, r, b)
}

// -------------------------------------------------------------------------------------
// The system
// -------------------------------------------------------------------------------------

static DOCKS: Mutex<Docks> = Mutex::new(Docks { held: Vec::new() });
/// What the shell answered, copied out of [`DOCKS`] after each pass. `DOCKS` is held across the
/// system calls, which wait on other threads (the tray host's, Explorer's); the render thread asks
/// [`answered`] while it holds the frame's lock the tray host wants, so it must never wait on `DOCKS`
/// (unified-shell ticket 26: the Bar layout with a tray widget hung at start).
static ANSWERS: Mutex<Vec<(MonitorId, Side, Rc)>> = Mutex::new(Vec::new());
/// The layout's settings and the scale its bands are drawn at.
static SETTINGS: Mutex<Option<(ShellSettings, f32)>> = Mutex::new(None);
/// One invisible window per registration: a window has one application bar.
static WINDOWS: Mutex<Vec<(MonitorId, Side, isize)>> = Mutex::new(Vec::new());
static STARTED: AtomicBool = AtomicBool::new(false);
/// The display changed or another bar moved: dock every side again on the next pass.
static REDOCK: AtomicBool = AtomicBool::new(false);
/// Explorer was rebuilt and forgot every registration.
static RESET: AtomicBool = AtomicBool::new(false);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// Explorer's tray the registrations were made with. `TaskbarCreated` is also broadcast by us (the
/// tray host's start, the taskbar's restore); only a new tray means the registrations are gone.
static EXPLORER: AtomicIsize = AtomicIsize::new(0);

const CLASS: PCWSTR = w!("NiriWinEdge");

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The config, applied: the layout's edges become registrations at once if the shell is running.
pub fn configure(cfg: &Config) {
    // Every layout is the resolved settings; the Frame's bands are drawn at `[frame] scale`.
    let s = cfg.worn();
    let new = Some((s.clone(), cfg.frame.scale as f32));
    let changed = std::mem::replace(&mut *lock(&SETTINGS), new.clone()) != new;
    if changed && STARTED.load(Ordering::Relaxed) {
        sync(&crate::shell::monitors::enumerate());
    }
}

/// One pass over `monitors`. Returns whether a registration was asked for, so the caller reads
/// the work areas again.
pub fn sync(monitors: &[MonitorInfo]) -> bool {
    STARTED.store(true, Ordering::Relaxed);
    let wants = match lock(&SETTINGS).as_ref() {
        Some((s, ui)) => {
            let at: Vec<_> = monitors.iter().map(|m| (m.id, (m.bounds.left, m.bounds.top, m.bounds.right, m.bounds.bottom), m.dpi)).collect();
            appbar_wants(&at, s, *ui)
        }
        None => Vec::new(),
    };
    let mut docks = lock(&DOCKS);
    let mut moved = false;
    if RESET.swap(false, Ordering::Relaxed) {
        moved = docks.reset(&mut Win);
        *lock(&ANSWERS) = docks.answers();
    }
    let work: Vec<_> = monitors.iter().map(|m| (m.id, (m.work_area.left, m.work_area.top, m.work_area.right, m.work_area.bottom))).collect();
    let stale = docks.stale(&work);
    let force = REDOCK.swap(false, Ordering::Relaxed) | stale;
    let mut moved = docks.apply(&mut Win, &wants, force) | moved;
    if stale {
        // `ABM_SETPOS` is synchronous, so a work area still in a band now is one the shell will not
        // move: it skips a reservation identical to its last answer after someone else set rcWork,
        // and a stuck main taskbar skips its monitor for good (live check, 2026-11-27). Without this
        // every pass redocked and repainted the band while windows sat under it.
        for m in crate::shell::monitors::enumerate() {
            let w = (m.work_area.left, m.work_area.top, m.work_area.right, m.work_area.bottom);
            let (left, top, right, bottom) = docks.clear(m.id, w);
            if (left, top, right, bottom) != w {
                crate::shell::taskbar::set_work(RECT { left, top, right, bottom });
                moved = true;
            }
        }
    }
    *lock(&ANSWERS) = docks.answers();
    drop(docks);
    // The Bar layout's band stands where the shell answered: draw it there.
    if moved {
        crate::shell::bar::repaint_all();
    }
    moved
}

/// Where the shell put `side` of `monitor`'s bar (`ABM_QUERYPOS`'s answer), if it is registered.
pub fn answered(monitor: MonitorId, side: Side) -> Option<Rc> {
    lock(&ANSWERS).iter().find(|(m, s, _)| *m == monitor && *s == side).map(|a| a.2)
}

/// `work` of `monitor` pulled clear of the bands registered there now.
pub fn clear(monitor: MonitorId, work: Rc) -> Rc {
    clear_of(lock(&ANSWERS).iter().filter(|a| a.0 == monitor).map(|a| (a.1, a.2)), work)
}

/// `work` (x, y, w, h) and the bands of ours that stand against it, one whole; another program's bar or
/// the taskbar beside them is no part of it.
pub fn with_bands(monitor: MonitorId, work: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let bands: Vec<(Side, Rc)> = lock(&ANSWERS).iter().filter(|a| a.0 == monitor).map(|a| (a.1, a.2)).collect();
    grown(&bands, work)
}

fn grown(bands: &[(Side, Rc)], (x, y, w, h): (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (mut l, mut t, mut r, mut b) = (x, y, x + w, y + h);
    for &(side, a) in bands {
        match side {
            Side::Top if a.3 == y => t = a.1,
            Side::Bottom if a.1 == y + h => b = a.3,
            Side::Left if a.2 == x => l = a.0,
            Side::Right if a.0 == x + w => r = a.2,
            _ => {}
        }
    }
    (l, t, r - l, b - t)
}

/// Every registration given back (exit): the work area returns.
pub fn deregister() -> bool {
    deregister_via(&mut Win)
}

/// [`deregister`] over a [`Port`].
pub fn deregister_via(port: &mut impl Port) -> bool {
    let mut docks = lock(&DOCKS);
    let any = docks.reset(port);
    *lock(&ANSWERS) = docks.answers();
    any
}

/// One apply pass over `wants` on the shared registrations, over a [`Port`].
pub fn apply_via(port: &mut impl Port, wants: &[Want]) -> bool {
    let mut docks = lock(&DOCKS);
    let moved = docks.apply(port, wants, false);
    *lock(&ANSWERS) = docks.answers();
    moved
}

struct Win;

fn data(window: HWND, side: Side) -> APPBARDATA {
    let mut d = APPBARDATA { cbSize: core::mem::size_of::<APPBARDATA>() as u32, hWnd: window, uCallbackMessage: WM_BAR, ..Default::default() };
    d.uEdge = match side {
        Side::Top => ABE_TOP,
        Side::Left => ABE_LEFT,
        Side::Right => ABE_RIGHT,
        Side::Bottom => ABE_BOTTOM,
    };
    d
}

fn window_of(monitor: MonitorId, side: Side) -> Option<HWND> {
    lock(&WINDOWS).iter().find(|(m, s, _)| *m == monitor && *s == side).map(|w| HWND(w.2 as *mut core::ffi::c_void))
}

impl Port for Win {
    fn open(&mut self, monitor: MonitorId, side: Side) -> bool {
        TASKBAR_CREATED.store(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) }, Ordering::Relaxed);
        EXPLORER.store(explorer(), Ordering::Relaxed);
        let Some(window) = overlay::open(CLASS, w!("NiriWin edge"), Some(wnd_proc), overlay::Brush::None, overlay::EX_CLICK_THROUGH, (0, 0, 1, 1)) else {
            return false;
        };
        unsafe {
            // Layered and click-through, and never painted: the window is only what the
            // registration hangs on.
            let _ = SetLayeredWindowAttributes(window, Default::default(), 0, LWA_ALPHA);
        }
        let mut d = data(window, side);
        if unsafe { SHAppBarMessage(ABM_NEW, &mut d) } == 0 {
            unsafe {
                let _ = DestroyWindow(window);
            }
            return false;
        }
        lock(&WINDOWS).push((monitor, side, window.0 as isize));
        true
    }

    fn dock(&mut self, monitor: MonitorId, side: Side, want: Rc, thickness: i32) -> Rc {
        let Some(window) = window_of(monitor, side) else { return want };
        let mut d = data(window, side);
        d.rc = RECT { left: want.0, top: want.1, right: want.2, bottom: want.3 };
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            // The thickness is ours; the shell only moves the edge.
            match side {
                Side::Top => d.rc.bottom = d.rc.top + thickness,
                Side::Bottom => d.rc.top = d.rc.bottom - thickness,
                Side::Left => d.rc.right = d.rc.left + thickness,
                Side::Right => d.rc.left = d.rc.right - thickness,
            }
            SHAppBarMessage(ABM_SETPOS, &mut d);
            let _ = SetWindowPos(window, Some(HWND_TOPMOST), d.rc.left, d.rc.top, d.rc.right - d.rc.left, d.rc.bottom - d.rc.top, SWP_NOACTIVATE);
            let _ = ShowWindow(window, SW_SHOWNA);
        }
        (d.rc.left, d.rc.top, d.rc.right, d.rc.bottom)
    }

    fn direct(&mut self, on: bool) {
        crate::shell::tray_host::direct(on);
    }

    fn close(&mut self, monitor: MonitorId, side: Side) {
        let Some(window) = window_of(monitor, side) else { return };
        lock(&WINDOWS).retain(|(m, s, _)| !(*m == monitor && *s == side));
        let mut d = data(window, side);
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut d);
            let _ = DestroyWindow(window);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let created = TASKBAR_CREATED.load(Ordering::Relaxed);
    if msg == WM_BAR && w.0 as u32 == ABN_POSCHANGED || msg == WM_DISPLAYCHANGE {
        REDOCK.store(true, Ordering::Relaxed);
    } else if created != 0 && msg == created {
        if explorer() != EXPLORER.load(Ordering::Relaxed) {
            RESET.store(true, Ordering::Relaxed);
        }
    } else {
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    LRESULT(0)
}

fn explorer() -> isize {
    crate::shell::taskbar::explorer_tray().map_or(0, |h| h.0 as isize)
}

#[cfg(test)]
mod tests {
    use super::{grown, Side};

    #[test]
    fn a_work_area_is_grown_by_our_bands_and_by_nobody_elses() {
        let work = (4, 38, 2552, 1322);
        let bands = [(Side::Top, (0, 0, 2560, 38)), (Side::Left, (0, 0, 4, 1440)), (Side::Right, (2556, 0, 2560, 1440)), (Side::Bottom, (0, 1360, 2560, 1398))];
        // The taskbar under the bottom band stays out.
        assert_eq!(grown(&bands, work), (0, 0, 2560, 1398));
        assert_eq!(grown(&[], work), work);
        assert_eq!(grown(&[(Side::Bottom, (0, 1402, 2560, 1440))], work), work, "a band that does not touch it");
    }
}
