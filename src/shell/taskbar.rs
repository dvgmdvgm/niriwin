//! Explorer's taskbar, hidden while the frame runs and given back on every way out
//! (research-windows-shell.md §2).
//!
//! Hidden with `SetWindowPos(HWND_BOTTOM, SWP_HIDEWINDOW)` and kept hidden by an
//! `EVENT_OBJECT_SHOW` hook plus a 1 s backstop; the work area set per monitor with
//! `SPI_SETWORKAREA` and `SPIF_SENDCHANGE` only. **Never `ABM_SETSTATE`, never
//! `SetTaskmanWindow`, never `SPIF_UPDATEINIFILE`**: each of those persists, and a crash
//! would leave the user's taskbar changed for good.
//!
//! [`restore`] needs no saved state - it is computed from what is on screen - so the
//! watchdog of a dead process runs exactly the same function.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONULL};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowExW, GetClassNameW,
    GetMessageW, GetShellWindow, SendMessageTimeoutW, SMTO_ABORTIFHUNG, GetWindowRect, GetWindowThreadProcessId, IsWindow, IsWindowVisible, KillTimer, MSGFLT_ALLOW,
    PostThreadMessageW, RegisterClassW, RegisterWindowMessageW, SendNotifyMessageW, SetTimer,
    SetWindowPos, SystemParametersInfoW, TranslateMessage, EVENT_OBJECT_SHOW, HWND_BOTTOM,
    HWND_BROADCAST, HWND_TOPMOST, MSG, OBJID_WINDOW, SPI_SETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SWP_ASYNCWINDOWPOS, SWP_HIDEWINDOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    WINDOW_EX_STYLE, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_DISPLAYCHANGE, WM_QUIT,
    WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::model::tray_wire::work_without;

static TAKEN: AtomicBool = AtomicBool::new(false);
/// (monitor, work) pairs the caller asked for.
static WORK: Mutex<Vec<(RECT, RECT)>> = Mutex::new(Vec::new());
/// The watcher thread: its id (for `WM_QUIT`) and handle.
static WATCHER: Mutex<Option<(u32, std::thread::JoinHandle<()>)>> = Mutex::new(None);

const TIMER_REHIDE: usize = 1;
/// The backstop of the hook, which hides a bar the moment it is shown.
const REHIDE_MS: u32 = 1000;
const TIMER_WORK: usize = 2;
/// Explorer resets the work area in bursts; one re-apply per burst, not a ping-pong.
const WORK_DEBOUNCE_MS: u32 = 250;

/// Explorer's `Shell_TrayWnd`, skipping ours (same class: our tray host).
pub fn explorer_tray() -> Option<HWND> {
    windows_of(w!("Shell_TrayWnd")).into_iter().next()
}

/// Explorer's main taskbar and every secondary one.
pub fn explorer_bars() -> Vec<HWND> {
    let mut v = windows_of(w!("Shell_TrayWnd"));
    v.truncate(1);
    v.extend(windows_of(w!("Shell_SecondaryTrayWnd")));
    v
}

/// Top-level windows of `class` that belong to another process.
fn windows_of(class: PCWSTR) -> Vec<HWND> {
    let me = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    let mut prev: Option<HWND> = None;
    while let Ok(h) = unsafe { FindWindowExW(None, prev, class, PCWSTR::null()) } {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        if pid != me {
            out.push(h);
        }
        prev = Some(h);
    }
    out
}

fn hide(h: HWND) {
    // Async: a hung Explorer must never stall the caller.
    let f = SWP_HIDEWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, f);
    }
}

fn show(h: HWND) {
    // HWND_TOPMOST: hiding to HWND_BOTTOM took the taskbar's topmost bit away.
    let f = SWP_SHOWWINDOW | SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, f);
    }
}

fn hide_all() {
    for h in explorer_bars() {
        hide(h);
    }
}

fn rehide_visible() {
    BARS.with_borrow_mut(|(bars, age)| {
        if *age == 0 || bars.is_empty() || !bars.iter().all(|h| unsafe { IsWindow(Some(*h)) }.as_bool()) {
            *bars = explorer_bars();
        }
        *age = (*age + 1) % FIND_EVERY;
        bars.iter().filter(|h| unsafe { IsWindowVisible(**h) }.as_bool()).for_each(|h| hide(*h));
    });
}

fn tup(r: RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

fn monitor_info(r: &RECT) -> Option<MONITORINFO> {
    let m = unsafe { MonitorFromRect(r, MONITOR_DEFAULTTONULL) };
    let mut mi = MONITORINFO { cbSize: core::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    (!m.is_invalid() && unsafe { GetMonitorInfoW(m, &mut mi) }.as_bool()).then_some(mi)
}

/// `SPI_SETWORKAREA` sets the work area of the monitor containing the rect: one call per
/// monitor, and only where it differs.
pub(crate) fn set_work(work: RECT) {
    let mut w = work;
    unsafe {
        // **Set, and tell no one.** `SPIF_SENDCHANGE` broadcasts `WM_SETTINGCHANGE` with a
        // *sent* message and waits on every top-level window's thread; inside the manager
        // that includes threads of our own that do not pump (a COM worker), and the pump
        // thread hung there for good (live check, 2026-11-18). A posted broadcast instead
        // made Explorer recompute the work area around its hidden taskbar on every one -
        // a reset a second, and the manager re-laying the strip a second. Unannounced, the
        // area stands; the manager reads it on its own resync, and windows maximised from
        // now on use it.
        let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut w as *mut RECT as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        // The desktop alone is told, or its icons stay under the bands (live check, 2026-12-04:
        // only a *sent* message to Progman re-lays them; a posted one, or one to its DefView,
        // does nothing). One window of another process, abandoned if hung: no wait on our own.
        let mut r = 0usize;
        let _ = SendMessageTimeoutW(GetShellWindow(), WM_SETTINGCHANGE, WPARAM(SPI_SETWORKAREA.0 as usize), LPARAM(0), SMTO_ABORTIFHUNG, 1000, Some(&mut r));
    }
}

fn apply_work() {
    let work = WORK.lock().unwrap_or_else(|e| e.into_inner()).clone();
    for (mon, w) in work {
        // A stale pair (the monitors moved since the caller asked) is skipped, never
        // applied to whichever monitor its rect now lands on.
        let Some(mi) = monitor_info(&mon) else { continue };
        if mi.rcMonitor != mon || mi.rcWork == w {
            continue;
        }
        set_work(w);
    }
}

/// Hide every Explorer taskbar and set each monitor's work area to the rect given.
pub fn take_over(work: &[(RECT, RECT)]) {
    *WORK.lock().unwrap_or_else(|e| e.into_inner()) = work.to_vec();
    TAKEN.store(true, Ordering::SeqCst);
    hide_all();
    apply_work();
    let mut watcher = WATCHER.lock().unwrap_or_else(|e| e.into_inner());
    if watcher.is_none() {
        let (tx, rx) = std::sync::mpsc::channel();
        let join = std::thread::Builder::new()
            .name("taskbar".into())
            .spawn(move || watch(tx))
            .expect("spawn the taskbar watcher");
        if let Ok(tid) = rx.recv() {
            *watcher = Some((tid, join));
        }
    }
}

/// New work areas while taken (the bar or the monitors changed).
pub fn update_work(work: &[(RECT, RECT)]) {
    *WORK.lock().unwrap_or_else(|e| e.into_inner()) = work.to_vec();
    if taken() {
        apply_work();
    }
}

/// Each `(monitor, work)` pair kept clear of Explorer's visible bar on that monitor too:
/// with `hide-taskbar = false` the taskbar stays on screen beside the frame's bands.
pub fn clear_of_bars(work: &[(RECT, RECT)]) -> Vec<(RECT, RECT)> {
    let bars: Vec<(i32, i32, i32, i32)> = explorer_bars()
        .into_iter()
        .filter(|h| unsafe { IsWindowVisible(*h) }.as_bool())
        .map(|h| {
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(h, &mut r);
            }
            tup(r)
        })
        .collect();
    work.iter()
        .map(|&(mon, w)| {
            let (mut l, mut t, mut r, mut b) = tup(w);
            for &bar in &bars {
                let (bl, bt, br, bb) = work_without(tup(mon), bar);
                (l, t, r, b) = (l.max(bl), t.max(bt), r.min(br), b.min(bb));
            }
            (mon, RECT { left: l, top: t, right: r, bottom: b })
        })
        .collect()
}

pub fn taken() -> bool {
    TAKEN.load(Ordering::SeqCst)
}

/// Explorer's taskbars back, each monitor's work area back (monitor minus Explorer's bar
/// on it), `TaskbandHWND` back, and `TaskbarCreated` so apps re-add their icons. Computed,
/// not remembered: the watchdog runs it for a process that is already gone.
pub fn restore() {
    if let Some((tid, join)) = WATCHER.lock().unwrap_or_else(|e| e.into_inner()).take() {
        unsafe {
            let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        let _ = join.join();
    }
    TAKEN.store(false, Ordering::SeqCst);
    WORK.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let bars: Vec<(HWND, RECT)> = explorer_bars()
        .into_iter()
        .map(|h| {
            let mut r = RECT::default();
            unsafe {
                let _ = GetWindowRect(h, &mut r);
            }
            (h, r)
        })
        .collect();
    for &(h, _) in &bars {
        show(h);
    }
    for m in crate::shell::monitors::enumerate() {
        let mut work = tup(m.bounds);
        for &(_, r) in &bars {
            work = work_without(work, tup(r));
        }
        // Our own bands stay reserved (a layout switch keeps them; on exit they are already gone).
        let (left, top, right, bottom) = crate::shell::appbars::clear(m.id, work);
        let w = RECT { left, top, right, bottom };
        if monitor_info(&m.bounds).is_some_and(|mi| mi.rcWork != w) {
            set_work(w);
        }
    }
    crate::shell::tasks::restore_taskband();
    unsafe {
        let msg = RegisterWindowMessageW(w!("TaskbarCreated"));
        let _ = SendNotifyMessageW(HWND_BROADCAST, msg, WPARAM(0), LPARAM(0));
    }
}

/// [`restore`] when something says a run left the taskbar taken: ours in this process,
/// or a hidden Explorer bar left by a run that died. A healthy desktop is left alone - a
/// recomputed work area would drop other appbars' reservations. Returns whether it ran.
pub fn restore_if_left() -> bool {
    let left = taken()
        || explorer_bars().into_iter().any(|h| !unsafe { IsWindowVisible(h) }.as_bool())
        || crate::shell::tasks::taskband_missing();
    if left {
        restore();
    }
    left
}

// ------------------------------------------------------------------------- the watcher

struct Hook(HWINEVENTHOOK);

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

thread_local! {
    static SHOW_HOOK: std::cell::RefCell<Option<Hook>> = const { std::cell::RefCell::new(None) };
    /// Explorer's bars as last looked for, and how many ticks ago.
    static BARS: std::cell::RefCell<(Vec<HWND>, u32)> = const { std::cell::RefCell::new((Vec::new(), 0)) };
}

/// Hear of windows shown by Explorer and by no one else: heard from every process, this thread was
/// woken for each tooltip on the desktop. No Explorer yet (0): all of them, until it says it is here.
fn hook_explorer() {
    let mut pid = 0;
    if let Some(h) = explorer_tray() {
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    }
    let hook = unsafe {
        SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, None, Some(on_show), pid, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)
    };
    SHOW_HOOK.set((!hook.is_invalid()).then_some(Hook(hook)));
}

/// How many ticks of the timer Explorer's bars are looked for once: finding them walks every window.
const FIND_EVERY: u32 = 2;

static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn watch(tx: std::sync::mpsc::Sender<u32>) {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("NiriWinTaskbarWatch");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(watch_proc),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        // Top-level and never shown: a message-only window hears no broadcasts.
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            class,
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok();
        hook_explorer();
        if let Some(h) = hwnd {
            // Elevated, we would not be told of an Explorer that came back, and would go on listening to the dead one.
            let _ = ChangeWindowMessageFilterEx(h, TASKBAR_CREATED.load(Ordering::Relaxed), MSGFLT_ALLOW, None);
            SetTimer(Some(h), TIMER_REHIDE, REHIDE_MS, None);
        }
        let _ = tx.send(windows::Win32::System::Threading::GetCurrentThreadId());
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(SHOW_HOOK.take());
        if let Some(h) = hwnd {
            let _ = DestroyWindow(h);
        }
    }
}

unsafe extern "system" fn watch_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let created = TASKBAR_CREATED.load(Ordering::Relaxed);
    match msg {
        WM_TIMER if w.0 == TIMER_REHIDE => rehide_visible(),
        WM_TIMER if w.0 == TIMER_WORK => {
            let _ = KillTimer(Some(hwnd), TIMER_WORK);
            apply_work();
        }
        WM_SETTINGCHANGE if w.0 == SPI_SETWORKAREA.0 as usize => {
            SetTimer(Some(hwnd), TIMER_WORK, WORK_DEBOUNCE_MS, None);
        }
        WM_DISPLAYCHANGE => {
            SetTimer(Some(hwnd), TIMER_WORK, WORK_DEBOUNCE_MS, None);
        }
        // Explorer restarted (or someone broadcast it): its new bars are visible again.
        m if m == created && created != 0 => {
            hide_all();
            hook_explorer();
            BARS.set((Vec::new(), 0));
            SetTimer(Some(hwnd), TIMER_WORK, WORK_DEBOUNCE_MS, None);
        }
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    LRESULT(0)
}

unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, hwnd: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    if id_object != OBJID_WINDOW.0 || id_child != 0 || !TAKEN.load(Ordering::Relaxed) {
        return;
    }
    let mut buf = [0u16; 32];
    let n = GetClassNameW(hwnd, &mut buf) as usize;
    let class = String::from_utf16_lossy(&buf[..n]);
    if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
        hide(hwnd);
    }
}

// ---- The taskbar rule outside the Frame layout (unified-shell ticket 13) ----

use crate::model::shell_config::{ShellSettings, Side};

/// The layout to keep the work area of while the rule hides the taskbar; `None`: it is shown.
static FOLLOW: Mutex<Option<(ShellSettings, f32)>> = Mutex::new(None);

/// The side of the monitor Explorer's taskbar is on (bottom when there is none to read).
pub fn side() -> Side {
    let Some(bar) = explorer_bars().first().map(|h| {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(*h, &mut r);
        }
        tup(r)
    }) else {
        return Side::Bottom;
    };
    let mon = crate::shell::monitors::enumerate().into_iter().map(|m| tup(m.bounds)).find(|m| bar.0 >= m.0 && bar.1 >= m.1 && bar.0 < m.2 && bar.1 < m.3);
    mon.map_or(Side::Bottom, |m| crate::model::shell_layout::taskbar_side(bar, m))
}

/// **The config's taskbar rule for every layout**: the taskbar is hidden or given back as
/// `Config::taskbar_hidden` says. The tray host is a service of `frame::configure`
/// ([`crate::model::services`]).
pub fn follow(cfg: &crate::model::config::Config) {
    if cfg.taskbar_hidden(side()) {
        *FOLLOW.lock().unwrap_or_else(|e| e.into_inner()) = Some((cfg.worn(), cfg.frame.scale as f32));
        follow_work(&crate::shell::monitors::enumerate());
    } else {
        *FOLLOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if taken() {
            restore();
        }
    }
}

/// While the rule hides the taskbar: each monitor's work area is its rectangle less the layout's
/// reservations. Returns whether a work area moved, so the caller reads the monitors again.
pub fn follow_work(monitors: &[crate::shell::monitors::MonitorInfo]) -> bool {
    let Some((s, ui_scale)) = FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return false };
    let want: Vec<(RECT, RECT)> = monitors
        .iter()
        .map(|m| {
            let b = m.bounds;
            let mon = crate::model::shell_layout::Monitor { ui_scale, ..crate::model::shell_layout::Monitor::new((b.right - b.left) as f32, (b.bottom - b.top) as f32, m.dpi as f32 / 96.0) };
            let r = crate::model::shell_layout::layout(&s, &mon).reserve.map(|v| v.round() as i32);
            (b, RECT { left: b.left + r[1], top: b.top + r[0], right: b.right - r[2], bottom: b.bottom - r[3] })
        })
        .collect();
    let moved = monitors.iter().zip(&want).any(|(m, (_, w))| m.work_area != *w);
    if taken() {
        update_work(&want);
    } else {
        take_over(&want);
    }
    moved
}
