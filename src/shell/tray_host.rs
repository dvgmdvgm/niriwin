//! The tray host: our own invisible `Shell_TrayWnd`, kept above Explorer's so every
//! `Shell_NotifyIcon` in the system lands here as `WM_COPYDATA`
//! (research-windows-shell.md §1).
//!
//! * **Its own thread and message loop.** Apps send to it synchronously; a hung app, or a
//!   hung Explorer we forward to, can never stall the pump or the frame.
//! * **Everything is forwarded to Explorer.** Icons too (with `NIF_INFO` cleared - balloons
//!   are the frame's notifications), so Explorer's hidden tray stays current and giving
//!   the tray back needs nothing replayed. AppBar messages (`dwData == 0`) only ever go to
//!   Explorer: other appbars must keep working.
//! * **Icons are read the moment they arrive.** Apps destroy their `HICON` right after
//!   `Shell_NotifyIcon` returns, so the host keeps a `CopyIcon` and renders from that.
//! * **An Explorer restart is a new Explorer `Shell_TrayWnd`**, not just a
//!   `TaskbarCreated`: anyone may broadcast that, ourselves included.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use windows::core::{w, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThreadId, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CopyIcon, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyWindow, DispatchMessageW, DrawIconEx, FindWindowW,
    GetMessageW, GetWindowLongPtrW, GetWindowThreadProcessId, IsWindow, PostMessageW,
    PostThreadMessageW, RegisterClassW, RegisterWindowMessageW, SendMessageTimeoutW,
    SendNotifyMessageW, SetTimer, SetWindowLongPtrW, SetWindowPos, TranslateMessage, CS_DBLCLKS,
    DI_NORMAL, GWL_STYLE, HICON, HWND_BOTTOM, HWND_BROADCAST, HWND_TOPMOST, MSG, MSGFLT_ALLOW,
    SMTO_ABORTIFHUNG, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    WINDOWPOS, WINDOW_EX_STYLE, WM_COMMAND, WM_COPYDATA, WM_QUIT, WM_TIMER, WM_USER,
    WM_WINDOWPOSCHANGED, WNDCLASSW, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
};

use crate::model::tray_wire::{self, click_events, hover_events, Store};
pub use crate::model::tray_wire::{Balloon, Button as TrayButton};
use crate::shell::{taskbar, tasks};

/// One icon, ready to draw: premultiplied BGRA, top-down.
#[derive(Clone, Debug)]
pub struct TrayIcon {
    pub key: u64,
    pub tip: String,
    pub exe: String,
    /// The icon's own id within its program: its GUID in hex, or its uID when it has none.
    pub id: String,
    pub bgra: Option<(u32, u32, Arc<Vec<u8>>)>,
    /// The app hid it (`NIS_HIDDEN`).
    pub hidden: bool,
}

type Bgra = Option<(u32, u32, Arc<Vec<u8>>)>;

/// Our copy of the app's icon and its pixels at `px`.
struct Image {
    copy: isize,
    px: u32,
    bgra: Bgra,
}

#[derive(Default)]
struct State {
    store: Store,
    exes: HashMap<u64, String>,
    images: HashMap<u64, Image>,
    rects: HashMap<u64, RECT>,
    bar: Option<RECT>,
    balloons: Vec<Balloon>,
    /// (key, button, tick) of the last click, for the double-click.
    last_click: Option<(u64, TrayButton, u32)>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static THREAD: Mutex<Option<(u32, std::thread::JoinHandle<()>)>> = Mutex::new(None);
static WAKE: Mutex<Option<fn()>> = Mutex::new(None);
static GEN: AtomicU64 = AtomicU64::new(0);
static OURS: AtomicIsize = AtomicIsize::new(0);
/// Explorer's `Shell_TrayWnd` as last seen; a different one means Explorer restarted.
static EXPLORER: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);
/// 0: 32 px at the system DPI.
static ICON_PX: AtomicU32 = AtomicU32::new(0);

const TIMER_RAISE: usize = 1;
/// How often our place above Explorer's tray is looked at: [`ALERT_MS`] for [`ALERT_FOR_MS`] after something
/// that makes Explorer come forward ([`alert`]), [`CALM_MS`] otherwise. No event tells of it: a hidden window
/// that is raised raises none (measured).
const CALM_MS: u32 = 1000;
const ALERT_MS: u32 = 100;
const ALERT_FOR_MS: u64 = 2000;
/// Until when the look is [`ALERT_MS`] (`GetTickCount64`).
static ALERT_UNTIL: AtomicU64 = AtomicU64::new(0);

/// **A window was activated, opened, closed or flashed**: Explorer's taskbar comes forward on such things.
/// On the tray thread.
pub(crate) fn alert() {
    let ours = HWND(OURS.load(Ordering::SeqCst) as *mut _);
    if ours.is_invalid() {
        return;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
    let calm = ALERT_UNTIL.swap(now + ALERT_FOR_MS, Ordering::Relaxed) <= now;
    if calm {
        unsafe { SetTimer(Some(ours), TIMER_RAISE, ALERT_MS, None) };
    }
}

/// Whether the alert is over by `now`: the look goes back to [`CALM_MS`].
fn calms(until: u64, now: u64) -> bool {
    until != 0 && now >= until
}
/// Forwarded with `PostMessage` by ManagedShell; a send would block on it.
const WM_USER_372: u32 = WM_USER + 372;

fn state() -> MutexGuard<'static, Option<State>> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn changed() {
    GEN.fetch_add(1, Ordering::SeqCst);
    // Copied out first: `wake` reaches the frame's own locks, and no lock of ours may be
    // held across it.
    let wake = *WAKE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(wake) = wake {
        wake();
    }
}

/// A 32-bit handle off the wire, sign-extended as Win32 does (§1.4).
fn handle(v: u32) -> *mut core::ffi::c_void {
    v as i32 as isize as *mut _
}

pub fn running() -> bool {
    THREAD.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn generation() -> u64 {
    GEN.load(Ordering::SeqCst)
}

/// Start hosting. `wake` is called (from the tray thread or the caller of a mutation)
/// whenever [`generation`] moves; it must not block.
pub fn start(wake: fn()) {
    let mut thread = THREAD.lock().unwrap_or_else(|e| e.into_inner());
    if thread.is_some() {
        return;
    }
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
    *state() = Some(State::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let join = std::thread::Builder::new()
        .name("tray-host".into())
        .spawn(move || host(tx, wake))
        .expect("spawn the tray host");
    if let Ok(tid) = rx.recv() {
        *thread = Some((tid, join));
    }
}

/// Stop hosting: our window goes, Explorer's tray is the target again, and apps are told
/// to re-add their icons there.
pub fn stop() {
    let Some((tid, join)) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() else {
        return;
    };
    unsafe {
        let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
    }
    let _ = join.join();
    if let Some(s) = state().take() {
        for img in s.images.values() {
            unsafe {
                let _ = DestroyIcon(HICON(img.copy as *mut _));
            }
        }
    }
    changed();
}

/// The icon size wanted, in physical pixels (32 at the monitor's scale).
pub fn set_icon_px(px: u32) {
    ICON_PX.store(px, Ordering::SeqCst);
    changed();
}

fn icon_px() -> u32 {
    match ICON_PX.load(Ordering::SeqCst) {
        0 => (32 * unsafe { GetDpiForSystem() }).div_ceil(96).max(16),
        px => px,
    }
}

pub fn icons() -> Vec<TrayIcon> {
    let px = icon_px();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return Vec::new() };
    let State { store, exes, images, .. } = s;
    store
        .icons
        .iter()
        .map(|i| {
            let bgra = images.get_mut(&i.key).and_then(|img| {
                if img.px != px {
                    img.bgra = cropped(HICON(img.copy as *mut _), px);
                    img.px = px;
                }
                img.bgra.clone()
            });
            TrayIcon {
                key: i.key,
                tip: i.tip.clone(),
                exe: exes.get(&i.key).cloned().unwrap_or_default(),
                id: if i.guid.iter().any(|&b| b != 0) {
                    i.guid.iter().map(|b| format!("{b:02x}")).collect()
                } else {
                    i.uid.to_string()
                },
                bgra,
                hidden: i.hidden,
            }
        })
        .collect()
}

pub fn take_balloons() -> Vec<Balloon> {
    state().as_mut().map(|s| std::mem::take(&mut s.balloons)).unwrap_or_default()
}

/// Where the frame draws the icon, in physical screen pixels (`Shell_NotifyIconGetRect`).
pub fn set_icon_rect(key: u64, rect: RECT) {
    if let Some(s) = state().as_mut() {
        s.rects.insert(key, rect);
    }
}

/// The bar's rect: the answer for icons without a rect of their own, and where our
/// invisible `Shell_TrayWnd` sits for apps that ask `GetWindowRect` of it.
pub fn set_bar_rect(rect: RECT) {
    if let Some(s) = state().as_mut() {
        s.bar = Some(rect);
    }
    let ours = HWND(OURS.load(Ordering::SeqCst) as *mut _);
    if !ours.is_invalid() {
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        unsafe {
            let _ = SetWindowPos(ours, Some(HWND_TOPMOST), rect.left, rect.top, w, h, SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
    }
}

/// The icon's window, callback, id and version, if it is still alive.
pub(crate) fn target(key: u64) -> Option<(HWND, u32, u32, u32)> {
    let guard = state();
    let i = guard.as_ref()?.store.icons.iter().find(|i| i.key == key)?;
    let hwnd = HWND(handle(i.hwnd));
    (i.callback != 0 && unsafe { IsWindow(Some(hwnd)) }.as_bool()).then_some((hwnd, i.callback, i.uid, i.version))
}

pub(crate) fn send(hwnd: HWND, callback: u32, events: Vec<(usize, isize)>) {
    for (w, l) in events {
        unsafe {
            let _ = SendNotifyMessageW(hwnd, callback, WPARAM(w), LPARAM(l));
        }
    }
}

/// A click on the icon, as Explorer would deliver it; the owner may take the foreground.
pub fn click(key: u64, button: TrayButton, screen_x: i32, screen_y: i32) {
    let Some((hwnd, callback, uid, version)) = target(key) else { return };
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    let double = {
        let mut guard = state();
        let Some(s) = guard.as_mut() else { return };
        let double = matches!(s.last_click, Some((k, b, t)) if k == key && b == button
            && now.wrapping_sub(t) <= unsafe { GetDoubleClickTime() });
        s.last_click = (!double).then_some((key, button, now));
        double
    };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
    }
    send(hwnd, callback, click_events(version, uid, button, double, screen_x, screen_y));
}

pub fn hover(key: u64, entering: bool, screen_x: i32, screen_y: i32) {
    let Some((hwnd, callback, uid, version)) = target(key) else { return };
    send(hwnd, callback, hover_events(version, uid, entering, screen_x, screen_y));
}

// ------------------------------------------------------------------------- the thread

fn host(tx: std::sync::mpsc::Sender<u32>, wake: fn()) {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            style: CS_DBLCLKS,
            lpfnWndProc: Some(tray_proc),
            hInstance: instance.into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        });
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(notify_proc),
            hInstance: instance.into(),
            lpszClassName: w!("TrayNotifyWnd"),
            ..Default::default()
        });
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::SeqCst);
        // Real top-level, never shown: FindWindow and broadcasts skip message-only windows.
        let tray = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            w!("Shell_TrayWnd"),
            w!(""),
            WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        );
        let Ok(tray) = tray else {
            let _ = tx.send(GetCurrentThreadId());
            return;
        };
        let notify = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("TrayNotifyWnd"),
            w!(""),
            WS_CHILD | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            0,
            0,
            0,
            0,
            Some(tray),
            None,
            Some(instance.into()),
            None,
        );
        OURS.store(tray.0 as isize, Ordering::SeqCst);
        let _ = ChangeWindowMessageFilterEx(tray, WM_COPYDATA, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(tray, TASKBAR_CREATED.load(Ordering::SeqCst), MSGFLT_ALLOW, None);
        if let Some(r) = state().as_ref().and_then(|s| s.bar) {
            let _ = SetWindowPos(tray, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE);
        }
        raise(tray);
        // Everything starts at once here, Explorer included.
        ALERT_UNTIL.store(0, Ordering::Relaxed);
        alert();
        tasks::install(tray, wake);
        broadcast();
        let _ = tx.send(GetCurrentThreadId());

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        tasks::uninstall();
        OURS.store(0, Ordering::SeqCst);
        if let Ok(n) = notify {
            let _ = DestroyWindow(n);
        }
        let _ = DestroyWindow(tray);
        // Explorer's tray is the target again; it lost its topmost bit to HWND_BOTTOM.
        if let Some(ex) = taskbar::explorer_tray() {
            let _ = SetWindowPos(ex, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS);
        }
        broadcast();
    }
}

/// Ours on top, Explorer's at the bottom: `FindWindow` returns the first in z-order.
fn raise(ours: HWND) {
    let f = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
    unsafe {
        if let Some(ex) = taskbar::explorer_tray() {
            EXPLORER.store(ex.0 as isize, Ordering::SeqCst);
            let _ = SetWindowPos(ex, Some(HWND_BOTTOM), 0, 0, 0, 0, f | SWP_ASYNCWINDOWPOS);
        }
        let _ = SetWindowPos(ours, Some(HWND_TOPMOST), 0, 0, 0, 0, f);
    }
}

/// Whether a caller has Explorer's tray answering for the moment (see [`direct`]).
static DIRECT: AtomicBool = AtomicBool::new(false);

/// **Explorer's tray answers, for the length of a run of `SHAppBarMessage`s.** The call goes to
/// the first `Shell_TrayWnd` in the z-order and carries a shared-memory handle made for *that*
/// window's process; forwarded by us, Explorer cannot open it and registers nothing (unified-shell
/// ticket 25). `true` puts Explorer's tray first, `false` takes our place back. No host, no-op.
pub fn direct(on: bool) {
    let ours = OURS.load(Ordering::SeqCst);
    if ours == 0 {
        return;
    }
    DIRECT.store(on, Ordering::SeqCst);
    if !on {
        raise(HWND(ours as *mut _));
    } else if let Some(ex) = taskbar::explorer_tray() {
        unsafe {
            let _ = SetWindowPos(ex, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    }
}

/// Every app re-sends `NIM_ADD` to whichever tray is on top - ours, now.
fn broadcast() {
    unsafe {
        let _ = SendNotifyMessageW(HWND_BROADCAST, TASKBAR_CREATED.load(Ordering::SeqCst), WPARAM(0), LPARAM(0));
    }
}

fn forward(msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let Some(ex) = taskbar::explorer_tray() else { return LRESULT(0) };
    if msg == WM_USER_372 {
        unsafe {
            let _ = PostMessageW(Some(ex), msg, w, l);
        }
        return LRESULT(0);
    }
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(ex, msg, w, l, SMTO_ABORTIFHUNG, 4000, Some(&mut result));
    }
    LRESULT(result as isize)
}

unsafe extern "system" fn notify_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

unsafe extern "system" fn tray_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let created = TASKBAR_CREATED.load(Ordering::SeqCst);
    match msg {
        WM_COPYDATA => copydata(w, l),
        WM_TIMER if w.0 == TIMER_RAISE => {
            if !DIRECT.load(Ordering::SeqCst) && FindWindowW(w!("Shell_TrayWnd"), w!("")).map(|h| h != hwnd).unwrap_or(true) {
                raise(hwnd);
            }
            drop_dead();
            let now = windows::Win32::System::SystemInformation::GetTickCount64();
            if calms(ALERT_UNTIL.load(Ordering::Relaxed), now) {
                ALERT_UNTIL.store(0, Ordering::Relaxed);
                SetTimer(Some(hwnd), TIMER_RAISE, CALM_MS, None);
            }
            LRESULT(0)
        }
        // Third-party "show the taskbar" calls land on us; we stay invisible.
        WM_WINDOWPOSCHANGED => {
            let pos = &*(l.0 as *const WINDOWPOS);
            if pos.flags.contains(SWP_SHOWWINDOW) {
                let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
                SetWindowLongPtrW(hwnd, GWL_STYLE, style & !(WS_VISIBLE.0 as isize));
            }
            DefWindowProcW(hwnd, msg, w, l)
        }
        m if m == created && created != 0 => {
            // A new Explorer tray is an Explorer restart: apps just re-added to it while
            // it may have been on top, so take the top back and ask them again.
            let ex = taskbar::explorer_tray().map(|h| h.0 as isize).unwrap_or(0);
            if ex != 0 && ex != EXPLORER.load(Ordering::SeqCst) {
                raise(hwnd);
                broadcast();
            }
            LRESULT(0)
        }
        WM_COMMAND => forward(msg, w, l),
        m if (WM_USER..0xC000).contains(&m) => forward(msg, w, l),
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn copydata(w: WPARAM, l: LPARAM) -> LRESULT {
    let cds = l.0 as *const COPYDATASTRUCT;
    if cds.is_null() {
        return LRESULT(0);
    }
    let cds = &*cds;
    let bytes: &[u8] = if cds.lpData.is_null() || cds.cbData == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize)
    };
    match cds.dwData {
        1 => match tray_wire::parse_notify(bytes) {
            Some(d) => {
                let accepted = apply(&d);
                // With nobody here to show a balloon it is Explorer's to show.
                // One that is held quiet shows none at all.
                let quiet = || crate::shell::automation::holds(&exe_of(HWND(handle(d.hwnd))), crate::model::automation::Habit::Quiet);
                let mut copy = if crate::shell::frame::notifs::taken() || quiet() { tray_wire::without_info(bytes) } else { bytes.to_vec() };
                let fwd = COPYDATASTRUCT { dwData: 1, cbData: copy.len() as u32, lpData: copy.as_mut_ptr() as *mut _ };
                forward(WM_COPYDATA, w, LPARAM(&fwd as *const _ as isize));
                LRESULT(accepted as isize)
            }
            None => forward(WM_COPYDATA, w, l),
        },
        3 => {
            let Some(id) = tray_wire::parse_identifier(bytes) else { return LRESULT(0) };
            let guard = state();
            let Some(s) = guard.as_ref() else { return LRESULT(0) };
            let rect = s
                .store
                .find(id.hwnd, id.uid, &id.guid)
                .and_then(|i| s.rects.get(&i.key).copied())
                .or(s.bar);
            match rect.and_then(|r| tray_wire::rect_reply(id.message, r.left, r.top, r.right, r.bottom)) {
                Some(v) => LRESULT(v),
                None => LRESULT(0),
            }
        }
        _ => forward(WM_COPYDATA, w, l),
    }
}

/// One `Shell_NotifyIcon` into the store; returns what the app is answered.
fn apply(d: &tray_wire::NotifyData) -> bool {
    let px = icon_px();
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return false };
    let a = s.store.apply(d);
    let Some(key) = a.key else { return a.accepted };
    if a.removed {
        forget(s, key);
    } else {
        s.exes.entry(key).or_insert_with(|| exe_of(HWND(handle(d.hwnd))));
        if a.icon {
            let copy = unsafe { CopyIcon(HICON(handle(d.hicon))) }.map(|h| h.0 as isize).unwrap_or(0);
            let bgra = if copy != 0 { cropped(HICON(copy as *mut _), px) } else { None };
            // The same picture sent again stays the same one: what it is drawn from is told by its address.
            let bgra = same_or(s.images.get(&key).and_then(|old| old.bgra.as_ref()), bgra);
            if let Some(old) = s.images.insert(key, Image { copy, px, bgra }) {
                unsafe {
                    let _ = DestroyIcon(HICON(old.copy as *mut _));
                }
            }
        }
    }
    if let Some(b) = a.balloon {
        s.balloons.push(b);
    }
    drop(guard);
    if a.changed || a.removed {
        changed();
    }
    a.accepted
}

/// `old` when `new` is the same picture. A program that sends its icon every second (one did) had every
/// band of every monitor painted again with each reading.
fn same_or(old: Option<&(u32, u32, Arc<Vec<u8>>)>, new: Bgra) -> Bgra {
    match (old, &new) {
        (Some(o), Some(n)) if o == n => Some(o.clone()),
        _ => new,
    }
}

fn forget(s: &mut State, key: u64) {
    s.exes.remove(&key);
    s.rects.remove(&key);
    if let Some(img) = s.images.remove(&key) {
        unsafe {
            let _ = DestroyIcon(HICON(img.copy as *mut _));
        }
    }
}

fn drop_dead() {
    let mut guard = state();
    let Some(s) = guard.as_mut() else { return };
    let gone = s.store.retain(|h| unsafe { IsWindow(Some(HWND(handle(h)))) }.as_bool());
    for &key in &gone {
        forget(s, key);
    }
    drop(guard);
    if !gone.is_empty() {
        changed();
    }
}

fn exe_of(hwnd: HWND) -> String {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_FORMAT(0), PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        if ok.is_err() {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..len as usize])
    }
}

/// A tray icon's picture cut to its drawn part, so every icon fills the bar's box alike.
fn cropped(icon: HICON, px: u32) -> Bgra {
    let (w, h, p) = render(icon, px)?;
    let (side, out) = crate::model::tray_place::crop_square(w, h, &p);
    Some((side, side, Arc::new(out)))
}

/// The icon drawn at `px` on black and on white: the difference is the alpha, the black
/// one is already the premultiplied colour. One road for alpha and for masked icons.
pub(crate) fn render(icon: HICON, px: u32) -> Bgra {
    let n = (px * px) as usize;
    unsafe {
        let dc = CreateCompatibleDC(None);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: core::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: px as i32,
                biHeight: -(px as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = core::ptr::null_mut();
        let out = (|| {
            let bmp = CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            let old = SelectObject(dc, bmp.into());
            let pixels = std::slice::from_raw_parts_mut(bits as *mut u8, n * 4);
            let mut pass = |fill: u8| {
                pixels.fill(fill);
                let ok = DrawIconEx(dc, 0, 0, icon, px as i32, px as i32, 0, None, DI_NORMAL).is_ok();
                let _ = GdiFlush();
                ok.then(|| pixels.to_vec())
            };
            let black = pass(0);
            let white = pass(0xFF);
            SelectObject(dc, old);
            let _ = DeleteObject(bmp.into());
            let (black, white) = (black?, white?);
            let mut bgra = black;
            for (p, wp) in bgra.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
                p[3] = 255 - wp[1].saturating_sub(p[1]);
            }
            Some((px, px, Arc::new(bgra)))
        })();
        let _ = DeleteDC(dc);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_picture_sent_again_is_the_same_one() {
        let pic = |v: u8| Some((2u32, 2u32, Arc::new(vec![v; 16])));
        let first = pic(7);
        let at = |b: &Bgra| b.as_ref().map(|b| Arc::as_ptr(&b.2));
        assert_eq!(at(&same_or(first.as_ref(), pic(7))), at(&first), "nothing to draw again");
        assert_ne!(at(&same_or(first.as_ref(), pic(8))), at(&first), "another picture is another");
        assert!(same_or(first.as_ref(), None).is_none() && same_or(None, pic(7)).is_some());
    }

    #[test]
    fn an_alert_ends_once() {
        assert!(!calms(5_000, 4_999) && calms(5_000, 5_000));
        assert!(!calms(0, 9_000), "calm already: the timer is not set again at every look");
    }
}
