//! What the taskbar knows about windows that the frame needs too: which ones are flashing
//! (the shell hook) and their `ITaskbarList3` progress (the `TaskbandHWND` trick) -
//! research-windows-shell.md §3.1, §3.4.
//!
//! The hook window lives on the tray host's thread ([`install`] is called there). Apps'
//! `ITaskbarList` finds the topmost `Shell_TrayWnd` - ours - reads its `TaskbandHWND`
//! property and sends to that window; we read the progress messages and forward every one
//! of them to Explorer's own task band, so Explorer stays exactly as informed as before
//! and nothing needs undoing on the way out. Explorer's own property is never removed.

use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

use windows::core::w;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DeregisterShellHookWindow,
    DestroyWindow, FindWindowExW, GetForegroundWindow, GetPropW, RegisterClassW,
    RegisterShellHookWindow, RegisterWindowMessageW, RemovePropW, SendMessageTimeoutW, SetPropW,
    MSGFLT_ALLOW, SMTO_ABORTIFHUNG, WINDOW_EX_STYLE, WM_USER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

const TASKBAND: windows::core::PCWSTR = w!("TaskbandHWND");

const HSHELL_WINDOWCREATED: usize = 1;
const HSHELL_WINDOWDESTROYED: usize = 2;
const HSHELL_WINDOWACTIVATED: usize = 4;
const HSHELL_REDRAW: usize = 6;
const HSHELL_ENDTASK: usize = 10;
const HSHELL_WINDOWREPLACED: usize = 13;
const HSHELL_RUDEAPPACTIVATED: usize = 0x8004;
const HSHELL_FLASH: usize = 0x8006;

/// The `ITaskbarList` range Explorer's task band takes; `+64` value, `+65` state.
const FIRST: u32 = WM_USER + 50;
const LAST: u32 = WM_USER + 87;
const PROGRESS_VALUE: u32 = WM_USER + 64;
const PROGRESS_STATE: u32 = WM_USER + 65;
/// `SetOverlayIcon`: `wParam` the window, `lParam` its `HICON` (0 takes it away).
const OVERLAY_ICON: u32 = WM_USER + 79;
/// `TBPF_NORMAL`: a value set before any state means a normal bar.
const TBPF_NORMAL: u8 = 2;

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static TRAY: AtomicIsize = AtomicIsize::new(0);
static SHELLHOOK: AtomicU32 = AtomicU32::new(0);
/// The window that flashed last.
static LAST_FLASH: AtomicIsize = AtomicIsize::new(0);
static GEN: AtomicU64 = AtomicU64::new(0);
static WAKE: Mutex<Option<fn()>> = Mutex::new(None);
static FLASHING: Mutex<Vec<isize>> = Mutex::new(Vec::new());
/// (window, state, 0..1)
static PROGRESS: Mutex<Vec<(isize, u8, f32)>> = Mutex::new(Vec::new());
/// (window, its overlay icon as premultiplied BGRA, square)
pub type Overlay =(isize, u32, std::sync::Arc<Vec<u8>>);
static OVERLAYS: Mutex<Vec<Overlay>> = Mutex::new(Vec::new());

/// The badge the program set over its taskbar button (`ITaskbarList3::SetOverlayIcon`).
pub fn overlay(hwnd: isize) -> Option<(u32, std::sync::Arc<Vec<u8>>)> {
    OVERLAYS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|o| o.0 == hwnd).map(|o| (o.1, o.2.clone()))
}

pub fn flashing(hwnd: isize) -> bool {
    FLASHING.lock().unwrap_or_else(|e| e.into_inner()).contains(&hwnd)
}

/// `(TBPF_* state, 0..1)` while the window shows progress.
pub fn progress(hwnd: isize) -> Option<(u8, f32)> {
    PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.0 == hwnd).map(|p| (p.1, p.2))
}

/// The window's flash and progress as the model's pure types know them (`TBPF_*`: 1 indeterminate,
/// 2 normal, 4 error, 8 paused).
pub fn live(hwnd: isize) -> crate::model::tasks::Live {
    use crate::model::tasks::Prog;
    let progress = progress(hwnd).and_then(|(s, v)| {
        let p = match s {
            1 => Prog::Indeterminate,
            2 => Prog::Normal,
            4 => Prog::Error,
            8 => Prog::Paused,
            _ => return None,
        };
        Some((p, v))
    });
    crate::model::tasks::Live { progress, flash: flashing(hwnd) }
}

/// Set the three tables by hand for a test (empty ones put the machine's back to nothing).
pub fn freeze(flash: Vec<isize>, progress: Vec<(isize, u8, f32)>, overlays: Vec<Overlay>) {
    *FLASHING.lock().unwrap_or_else(|e| e.into_inner()) = flash;
    *PROGRESS.lock().unwrap_or_else(|e| e.into_inner()) = progress;
    *OVERLAYS.lock().unwrap_or_else(|e| e.into_inner()) = overlays;
}

pub fn generation() -> u64 {
    GEN.load(Ordering::SeqCst)
}

fn changed() {
    GEN.fetch_add(1, Ordering::SeqCst);
    if let Some(wake) = *WAKE.lock().unwrap_or_else(|e| e.into_inner()) {
        wake();
    }
}

/// On the tray thread: the hook window, registered for shell hooks, named as our tray's
/// task band.
pub fn install(tray: HWND, wake: fn()) {
    *WAKE.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake);
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("NiriWinTaskHook");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc_),
            hInstance: instance.into(),
            lpszClassName: class,
            ..Default::default()
        });
        SHELLHOOK.store(RegisterWindowMessageW(w!("SHELLHOOK")), Ordering::Relaxed);
        let Ok(hwnd) = CreateWindowExW(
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
        ) else {
            return;
        };
        WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
        TRAY.store(tray.0 as isize, Ordering::SeqCst);
        // An elevated NiriWin would otherwise hear nothing from medium-integrity apps.
        for m in (FIRST..=LAST).chain([SHELLHOOK.load(Ordering::Relaxed)]) {
            let _ = ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, None);
        }
        let _ = RegisterShellHookWindow(hwnd);
        let _ = SetPropW(tray, TASKBAND, Some(HANDLE(hwnd.0)));
    }
}

/// On the tray thread, before its windows go.
pub fn uninstall() {
    let hwnd = HWND(WINDOW.swap(0, Ordering::SeqCst) as *mut _);
    let tray = HWND(TRAY.swap(0, Ordering::SeqCst) as *mut _);
    unsafe {
        if !tray.is_invalid() {
            let _ = RemovePropW(tray, TASKBAND);
        }
        if !hwnd.is_invalid() {
            let _ = DeregisterShellHookWindow(hwnd);
            let _ = DestroyWindow(hwnd);
        }
    }
    FLASHING.lock().unwrap_or_else(|e| e.into_inner()).clear();
    PROGRESS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    OVERLAYS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    changed();
}

/// Explorer's task band: `Shell_TrayWnd > ReBarWindow32 > MSTaskSwWClass`.
fn explorer_taskband() -> Option<HWND> {
    let tray = crate::shell::taskbar::explorer_tray()?;
    unsafe {
        let rebar = FindWindowExW(Some(tray), None, w!("ReBarWindow32"), None).ok()?;
        FindWindowExW(Some(rebar), None, w!("MSTaskSwWClass"), None).ok()
    }
}

/// Explorer's tray has lost its `TaskbandHWND` (a run of ours, or another shell, took it).
pub fn taskband_missing() -> bool {
    match crate::shell::taskbar::explorer_tray() {
        Some(t) => explorer_taskband().is_some() && unsafe { GetPropW(t, TASKBAND) }.is_invalid(),
        None => false,
    }
}

/// Explorer's `TaskbandHWND` back on its own task band, if it went missing.
pub fn restore_taskband() {
    if !taskband_missing() {
        return;
    }
    if let (Some(t), Some(band)) = (crate::shell::taskbar::explorer_tray(), explorer_taskband()) {
        unsafe {
            let _ = SetPropW(t, TASKBAND, Some(HANDLE(band.0)));
        }
    }
}

unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let hook = SHELLHOOK.load(Ordering::Relaxed);
    if msg == hook && hook != 0 {
        let target = l.0;
        // One that is held quiet does not ask for anything.
        if w.0 == HSHELL_FLASH && crate::shell::win::exe_of(HWND(target as *mut _)).is_some_and(|e| crate::shell::automation::holds(&e, crate::model::automation::Habit::Quiet)) {
            return LRESULT(0);
        }
        // What Explorer's taskbar comes forward on. A window goes on flashing for hours: its first one counts.
        if match w.0 {
            HSHELL_FLASH => LAST_FLASH.swap(target, Ordering::Relaxed) != target,
            HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED | HSHELL_ENDTASK | HSHELL_WINDOWREPLACED => true,
            _ => false,
        } {
            crate::shell::tray_host::alert();
        }
        let mut dirty = false;
        {
            let mut f = FLASHING.lock().unwrap_or_else(|e| e.into_inner());
            match w.0 {
                HSHELL_FLASH => {
                    if GetForegroundWindow().0 as isize != target && !f.contains(&target) {
                        f.push(target);
                        dirty = true;
                    }
                }
                HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED | HSHELL_REDRAW | HSHELL_WINDOWDESTROYED
                | HSHELL_ENDTASK | HSHELL_WINDOWREPLACED => {
                    let n = f.len();
                    f.retain(|&h| h != target);
                    dirty = f.len() != n;
                }
                _ => {}
            }
        }
        if matches!(w.0, HSHELL_WINDOWDESTROYED | HSHELL_ENDTASK | HSHELL_WINDOWREPLACED) {
            let mut p = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
            let n = p.len();
            p.retain(|e| e.0 != target);
            dirty |= p.len() != n;
            let mut o = OVERLAYS.lock().unwrap_or_else(|e| e.into_inner());
            let n = o.len();
            o.retain(|e| e.0 != target);
            dirty |= o.len() != n;
        }
        if dirty {
            changed();
        }
        return LRESULT(0);
    }
    if (FIRST..=LAST).contains(&msg) {
        if msg == OVERLAY_ICON {
            // Rendered now, while the program's handle is surely alive; the pixels are ours.
            let target = w.0 as isize;
            let picture = if l.0 == 0 { None } else { crate::shell::tray_host::render(windows::Win32::UI::WindowsAndMessaging::HICON(l.0 as *mut _), 32) };
            let mut o = OVERLAYS.lock().unwrap_or_else(|e| e.into_inner());
            o.retain(|e| e.0 != target);
            if let Some((side, _, px)) = picture {
                o.push((target, side, px));
            }
            drop(o);
            changed();
        } else if msg == PROGRESS_VALUE || msg == PROGRESS_STATE {
            let target = w.0 as isize;
            let mut p = PROGRESS.lock().unwrap_or_else(|e| e.into_inner());
            let i = p.iter().position(|e| e.0 == target);
            if msg == PROGRESS_VALUE {
                let v = (l.0 as f32 / 65534.0).clamp(0.0, 1.0);
                match i {
                    Some(i) => p[i].2 = v,
                    None => p.push((target, TBPF_NORMAL, v)),
                }
            } else {
                let state = l.0 as u8;
                match (i, state) {
                    (Some(i), 0) => {
                        p.remove(i);
                    }
                    (Some(i), s) => p[i].1 = s,
                    (None, 0) => {}
                    (None, s) => p.push((target, s, 0.0)),
                }
            }
            drop(p);
            changed();
        }
        // Explorer keeps its own state, as if we were not here.
        let mut result = 0usize;
        if let Some(band) = explorer_taskband() {
            SendMessageTimeoutW(band, msg, w, l, SMTO_ABORTIFHUNG, 4000, Some(&mut result));
        }
        return LRESULT(result as isize);
    }
    DefWindowProcW(hwnd, msg, w, l)
}
