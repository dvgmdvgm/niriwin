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
    EnumWindows, GetAncestor, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongPtrW, IsWindowVisible, ShowWindow, GA_ROOT, GWL_EXSTYLE,
    GW_OWNER, SW_MINIMIZE, SW_RESTORE, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use crate::model::ids::{MonitorId, WindowId};
use crate::model::tasks::{Eligible, OnGroup, Preview, Request, Settings, Task, TaskWindow, Tool};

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
static GROUPS: Mutex<Vec<(u64, crate::model::bar::Exe, Vec<TaskWindow>, Shown)>> = Mutex::new(Vec::new());

/// What the panel of a task has on it: its windows' pictures, and the tools of its program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub pictures: bool,
    pub volume: bool,
    pub habits: Vec<Tool>,
}

// shortcut: of two Tasks widgets with the same program and tools of their own the last painted says what the
// panel has; upgrade when the panel's key carries its widget.
pub fn shown(key: u64) -> Shown {
    GROUPS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|e| e.0 == key).map(|e| e.3.clone()).unwrap_or_default()
}

/// The painter's tasks, so the open panel and a thumbnail's click know a group's windows.
pub fn publish(tasks: &[Task], s: &Settings) {
    let mut g = GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    for t in tasks {
        if let Some(k) = t.panel_key(crate::model::tasks::Preview::All) {
            g.retain(|e| e.0 != k);
            let shown = Shown {
                // A click that asks for the windows to choose from has them.
                pictures: s.preview != Preview::Tools || s.on_group == OnGroup::Panel && t.windows.len() > 1,
                volume: t.exe.is_some() && s.tools(true).any(|t| t == Tool::Volume),
                habits: s.tools(true).filter(|x| t.exe.is_some() && x.habit().is_some()).collect(),
            };
            g.push((k, t.exe.clone(), t.windows.clone(), shown));
        }
    }
    let n = g.len().saturating_sub(256); // shortcut: oldest dropped past 256 groups, upgrade when a panel for a dropped group is ever asked for
    g.drain(..n);
}

/// The key of the most recently laid out group (the configurator's preview shows its panel).
pub fn a_group() -> Option<u64> {
    GROUPS.lock().unwrap_or_else(|e| e.into_inner()).last().map(|e| e.0)
}

/// The group that was laid out under `key`, its windows as they are now: one that closed since is not among
/// them, though the group itself goes by another key by then.
pub fn group(key: u64) -> (crate::model::bar::Exe, Vec<TaskWindow>) {
    let (exe, mut windows) = GROUPS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|e| e.0 == key).map(|e| (e.1.clone(), e.2.clone())).unwrap_or_default();
    let now = eligible();
    windows.retain_mut(|w| match now.iter().find(|e| e.id == w.id) {
        Some(e) => {
            (w.title, w.minimized) = (e.title.clone(), e.minimized);
            true
        }
        None => false,
    });
    (exe, windows)
}

/// The requests that are reality's, not the model's.
pub fn run(r: Request) {
    unsafe {
        match r {
            Request::Minimize(w) => {
                let _ = ShowWindow(crate::shell::win::hwnd_of(w), SW_MINIMIZE);
            }
            Request::Launch(_) | Request::New(..) if frozen() => {}
            Request::Front(w) => front(w),
            Request::Launch(exe) => {
                crate::shell::widgets::preset::starting(exe, 0);
                crate::shell::sources::open(exe);
            }
            Request::New(w, exe) => {
                crate::shell::widgets::preset::starting(exe, eligible().iter().filter(|e| e.exe.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(exe))).count());
                match packaged_app_id(w, exe) {
                    Some(id) => crate::shell::apps::launch(&id),
                    None => {
                        crate::shell::sources::open(exe);
                    }
                }
            }
            // The model's, and the frame's own.
            Request::Land(_) | Request::Restore(_) | Request::Close(_) | Request::Louder(..) | Request::Hushed(_) => {}
        }
    }
}

/// A list set by hand stands: nothing of the machine is started or ended for it.
fn frozen() -> bool {
    FROZEN.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The program once more, with an administrator's rights (Windows asks).
pub fn elevated(exe: &str) {
    shell_run(windows::core::w!("runas"), exe, None);
}

/// The program's folder, the program chosen in it.
pub fn folder(exe: &str) {
    shell_run(windows::core::w!("open"), "explorer.exe", Some(format!("/select,\"{exe}\"")));
}

fn shell_run(verb: windows::core::PCWSTR, file: &str, args: Option<String>) {
    use windows::core::{HSTRING, PCWSTR};
    let (file, args) = (HSTRING::from(file), args.map(HSTRING::from));
    // It waits for the answer to the elevation prompt: never on the pump.
    let verb = verb.0 as usize;
    let _ = std::thread::Builder::new().name("task-verb".into()).spawn(move || {
        crate::shell::sources::thread_init();
        let args = args.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr()));
        unsafe { windows::Win32::UI::Shell::ShellExecuteW(None, PCWSTR(verb as *const u16), PCWSTR(file.as_ptr()), args, None, windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL) };
    });
}

/// The program of `w` ended, as Task Manager's «End task» does.
pub fn end(w: WindowId) {
    let mut pid = 0u32;
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(crate::shell::win::hwnd_of(w), Some(&mut pid)) };
    // The window of a Store app belongs to the frame they all share: it is closed, not ended.
    match crate::shell::sources::exe_of_pid(pid) {
        Some(exe) if crate::model::procs::vital(&crate::model::automation::name_of(&exe)) => {
            crate::shell::place::close(w);
        }
        _ => end_process(pid),
    }
}

pub(crate) fn end_process(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    // 0 is no process, 4 the system itself.
    if pid <= 4 || pid == std::process::id() || frozen() {
        return;
    }
    unsafe {
        match OpenProcess(PROCESS_TERMINATE, false, pid) {
            Ok(p) => {
                let _ = TerminateProcess(p, 1);
                let _ = CloseHandle(p);
            }
            Err(e) => crate::shell::frame::tell("close", "The program was not ended", &e.message()),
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
    }
    // Windows refuses a plain `SetForegroundWindow` while another program holds the foreground.
    let _ = crate::shell::place::foreground(h);
}

/// The window that holds the foreground, as a model id.
pub fn foreground() -> WindowId {
    crate::shell::win::window_id(unsafe { GetForegroundWindow() })
}
