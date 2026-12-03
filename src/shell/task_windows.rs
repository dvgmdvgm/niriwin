//! **The windows Explorer's taskbar would list**, as reality has them: visible, top-level, not a tool
//! window (unless it asks to be an app window), unowned or app-window, not cloaked (so the ones on
//! another native desktop are out), with a title. Feeds the Tasks widget's fold
//! ([`crate::model::tasks::fold`]); Win32 only here, thin, checked by hand.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetAncestor, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongPtrW, IsWindowVisible, SetForegroundWindow, ShowWindow, GA_ROOT, GWL_EXSTYLE,
    GW_OWNER, SW_MINIMIZE, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::model::ids::{MonitorId, WindowId};
use crate::model::tasks::{Eligible, Request, Task, TaskWindow};

const EVERY: Duration = Duration::from_millis(300);

/// Set by the painter when a Tasks widget is placed; nothing is enumerated while none is.
static USED: AtomicBool = AtomicBool::new(false);
/// A list a test sets by hand: no window of the machine is read while it stands.
static FROZEN: Mutex<Option<Vec<Eligible>>> = Mutex::new(None);
static LAST: Mutex<Option<(Instant, Vec<Eligible>)>> = Mutex::new(None);

fn now() -> Vec<Eligible> {
    let mut out: Vec<Eligible> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut Vec<Eligible> as isize));
    }
    out
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
    if eligible_window(hwnd) {
        let title = crate::shell::win::title(hwnd);
        if !title.is_empty() {
            let out = &mut *(lparam.0 as *mut Vec<Eligible>);
            out.push(Eligible {
                id: crate::shell::win::window_id(hwnd),
                exe: crate::shell::win::exe_of(hwnd),
                title,
                minimized: crate::shell::win::is_minimized(hwnd),
                monitor: MonitorId(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST).0 as usize as u64),
            });
        }
    }
    true.into()
}

fn eligible_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || hwnd == GetShellWindow() || !crate::shell::win::is_a_stranger(hwnd) {
            return false;
        }
        if GetAncestor(hwnd, GA_ROOT) != hwnd || crate::shell::desktop::cloak(hwnd).unwrap_or(0) != 0 {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let (ex, tool, noact) = (ex as u32, WS_EX_TOOLWINDOW.0, WS_EX_NOACTIVATE.0);
        let app = ex & WS_EX_APPWINDOW.0 != 0;
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        (ex & (tool | noact) == 0 || app) && (!owned || app)
    }
}

/// The painter drew a bar with no Tasks widget: stop polling until one is placed again.
pub fn unused() {
    USED.store(false, Ordering::Relaxed);
}

/// Freeze the list for a test (`None` lets the machine's windows through again).
pub fn freeze(list: Option<Vec<Eligible>>) {
    *FROZEN.lock().unwrap_or_else(|e| e.into_inner()) = list;
}

/// The current list, at most 300 ms old.
pub fn eligible() -> Vec<Eligible> {
    USED.store(true, Ordering::Relaxed);
    if let Some(list) = &*FROZEN.lock().unwrap_or_else(|e| e.into_inner()) {
        return list.clone();
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    match &*last {
        Some((at, list)) if at.elapsed() < EVERY => list.clone(),
        _ => {
            let list = now();
            *last = Some((Instant::now(), list.clone()));
            list
        }
    }
}

/// Whether the list changed since the last look, while a Tasks widget is placed (the pump's poll).
pub fn changed() -> bool {
    if !USED.load(Ordering::Relaxed) || FROZEN.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return false;
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref().is_some_and(|(at, _)| at.elapsed() < EVERY) {
        return false;
    }
    let list = now();
    let same = last.as_ref().is_some_and(|(_, l)| *l == list);
    *last = Some((Instant::now(), list));
    !same
}

/// The windows of each group that has a panel, by its key: what the painter last laid out.
static GROUPS: Mutex<Vec<(u64, crate::model::bar::Exe, Vec<TaskWindow>)>> = Mutex::new(Vec::new());

/// The painter's tasks, so the open panel and a thumbnail's click know a group's windows.
pub fn publish(tasks: &[Task]) {
    let mut g = GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    for t in tasks {
        if let Some(k) = t.panel_key() {
            g.retain(|e| e.0 != k);
            g.push((k, t.exe.clone(), t.windows.clone()));
        }
    }
    let n = g.len().saturating_sub(256); // shortcut: oldest dropped past 256 groups, upgrade when a panel for a dropped group is ever asked for
    g.drain(..n);
}

/// The key of the most recently laid out group (the configurator's preview shows its panel).
pub fn a_group() -> Option<u64> {
    GROUPS.lock().unwrap_or_else(|e| e.into_inner()).last().map(|e| e.0)
}

pub fn group(key: u64) -> (crate::model::bar::Exe, Vec<TaskWindow>) {
    GROUPS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|e| e.0 == key).map(|e| (e.1.clone(), e.2.clone())).unwrap_or_default()
}

/// The requests that are reality's, not the model's.
pub fn run(r: Request) {
    unsafe {
        match r {
            Request::Minimize(w) => {
                let _ = ShowWindow(crate::shell::win::hwnd_of(w), SW_MINIMIZE);
            }
            Request::Front(w) => front(w),
            Request::Launch(exe) => {
                crate::shell::sources::open(exe);
            }
            Request::New(w, exe) => match packaged_app_id(w, exe) {
                Some(id) => crate::shell::apps::launch(&id),
                None => {
                    crate::shell::sources::open(exe);
                }
            },
            Request::Land(_) | Request::Restore(_) => {}
        }
    }
}

/// A packaged app's id (its AUMID, read off the window): its `.exe` cannot be started by path.
/// shortcut: a pin of a packaged app that is not running launches by path and fails quietly; a pin
/// would need to carry the app id too.
fn packaged_app_id(w: WindowId, exe: &str) -> Option<String> {
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
    if !exe.to_ascii_lowercase().contains("\\windowsapps\\") {
        return None;
    }
    // PKEY_AppUserModel_ID
    let key = PROPERTYKEY { fmtid: windows::core::GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid: 5 };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(crate::shell::win::hwnd_of(w)).ok()?;
        let v = store.GetValue(&key).ok()?;
        let p = PropVariantToStringAlloc(&v).ok()?;
        p.to_string().ok().filter(|s| !s.is_empty())
    }
}

fn front(w: WindowId) {
    let h = crate::shell::win::hwnd_of(w);
    unsafe {
        // The foreground window's task minimizes it, like a click on a managed one does.
        if GetForegroundWindow() == h && !crate::shell::win::is_minimized(h) {
            let _ = ShowWindow(h, SW_MINIMIZE);
            return;
        }
        if crate::shell::win::is_minimized(h) {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}

/// The window that holds the foreground, as a model id.
pub fn foreground() -> WindowId {
    crate::shell::win::window_id(unsafe { GetForegroundWindow() })
}
