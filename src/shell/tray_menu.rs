//! **A tray icon's own context menu, inside the frame's popout**: the program is asked for its
//! menu as a right click asks it, the native menu window (`#32768`) is caught as it opens,
//! moved off screen, read through `MN_GETHMENU` and closed. A chosen entry opens the menu the
//! same way again and selects that entry, so programs that read the choice back
//! (`TPM_RETURNCMD`) and programs that wait for `WM_COMMAND` both act on it.
//!
//! Programs whose menu is not a native one (Qt, some WinUI) show none: their popout keeps
//! the title, and a right click on the icon still opens their own menu.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMenuItemCount, GetMenuItemInfoW, GetWindowThreadProcessId, IsWindow, PeekMessageW, PostMessageW,
    SendMessageTimeoutW, SetWindowPos, TranslateMessage, EVENT_SYSTEM_MENUPOPUPSTART, HMENU, HWND_BOTTOM, MENUITEMINFOW,
    MFS_CHECKED, MFS_DISABLED, MFT_OWNERDRAW, MFT_SEPARATOR, MIIM_FTYPE, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MSG,
    PM_REMOVE, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN,
};

use crate::model::tray_wire::{click_events, Button};

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    pub enabled: bool,
    pub checked: bool,
    pub submenu: bool,
    pub separator: bool,
}

/// Each icon's menu as last read.
static MENUS: Mutex<Option<HashMap<u64, Vec<Item>>>> = Mutex::new(None);
/// The icon whose menu a worker is busy with: one at a time, a program has one menu open.
static BUSY: Mutex<Option<u64>> = Mutex::new(None);
/// Icons whose menu is not a native one (Qt draws its own): never asked again. The ask is a
/// right click, and theirs would pop up for real - or, caught and moved off screen, swallow
/// the person's own right click that follows.
static FOREIGN: Mutex<Option<std::collections::HashSet<u64>>> = Mutex::new(None);

fn foreign(key: u64) -> bool {
    lock(&FOREIGN).as_ref().is_some_and(|f| f.contains(&key))
}

const MN_GETHMENU: u32 = 0x01E1;
const MN_SELECTITEM: u32 = 0x01E5;
const VK_ESCAPE: usize = 0x1B;
const VK_RETURN: usize = 0x0D;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The menu of `key` as last read; empty before the first read or for a non-native menu.
pub fn items(key: u64) -> Vec<Item> {
    lock(&MENUS).as_ref().and_then(|m| m.get(&key).cloned()).unwrap_or_default()
}

/// Read `key`'s menu again (the popout is opening): in the background, the frame repainted
/// when it is in.
pub fn read(key: u64) {
    spawn(key, move |menu| {
        let list = read_items(menu);
        lock(&MENUS).get_or_insert_with(HashMap::new).insert(key, list);
        crate::shell::frame::repaint_all();
        false
    });
}

/// Choose entry `index` of `key`'s menu (as [`items`] listed it).
pub fn invoke(key: u64, index: usize) {
    let want = items(key).get(index).map(|i| i.text.clone());
    spawn(key, move |menu| {
        // The menu may have changed since it was shown: the entry is found by its words.
        let now = read_items(menu);
        let at = want.and_then(|w| now.iter().position(|i| i.text == w && i.enabled && !i.separator)).unwrap_or(index);
        let _ = unsafe { SendMessageTimeoutW(menu.0, MN_SELECTITEM, WPARAM(at), LPARAM(0), SMTO_ABORTIFHUNG, 300, None) };
        let _ = unsafe { PostMessageW(Some(menu.0), WM_KEYDOWN, WPARAM(VK_RETURN), LPARAM(0)) };
        true
    });
}

/// A native menu window and the menu it shows.
#[derive(Clone, Copy)]
struct Menu(HWND, HMENU);

thread_local! {
    static CAUGHT: Cell<Option<HWND>> = const { Cell::new(None) };
}

unsafe extern "system" fn on_menu(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    // Off screen at once: the program asked to show it, the person did not.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_BOTTOM), -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER);
    }
    CAUGHT.with(|c| c.set(Some(hwnd)));
}

/// On a worker: right-click `key`, catch its menu, run `f`; `f` returns whether it chose an
/// entry (else the menu is closed with Escape).
fn spawn(key: u64, f: impl FnOnce(Menu) -> bool + Send + 'static) {
    if foreign(key) {
        return;
    }
    {
        let mut busy = lock(&BUSY);
        if busy.is_some() {
            return;
        }
        *busy = Some(key);
    }
    let _ = std::thread::Builder::new().name("tray-menu".into()).spawn(move || {
        catch(key, f);
        *lock(&BUSY) = None;
    });
}

fn catch(key: u64, f: impl FnOnce(Menu) -> bool) {
    let Some((hwnd, callback, uid, version)) = crate::shell::tray_host::target(key) else { return };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    CAUGHT.with(|c| c.set(None));
    let hook = unsafe { SetWinEventHook(EVENT_SYSTEM_MENUPOPUPSTART, EVENT_SYSTEM_MENUPOPUPSTART, None, Some(on_menu), pid, 0, WINEVENT_OUTOFCONTEXT) };
    if hook.is_invalid() {
        return;
    }
    // shortcut: a program placing its menu at the cursor rather than at these coordinates
    // shows it there for the instant before the hook moves it.
    crate::shell::tray_host::send(hwnd, callback, click_events(version, uid, Button::Right, false, -32000, -32000));
    let until = Instant::now() + Duration::from_millis(1500);
    let window = loop {
        pump();
        if let Some(w) = CAUGHT.with(|c| c.get()) {
            break Some(w);
        }
        if Instant::now() > until {
            break None;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    unsafe {
        let _ = UnhookWinEvent(hook);
    }
    let native = window.is_some_and(|w| {
        let mut buf = [0u16; 16];
        let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(w, &mut buf) };
        String::from_utf16_lossy(&buf[..n.max(0) as usize]) == "#32768"
    });
    if !native {
        // Not a menu we can read: put away whatever the ask opened, and never ask it again.
        lock(&FOREIGN).get_or_insert_with(Default::default).insert(key);
        // Escape, not WM_CLOSE: the window the event named is not known to be only a popup.
        if let Some(w) = window {
            let _ = unsafe { PostMessageW(Some(w), WM_KEYDOWN, WPARAM(VK_ESCAPE), LPARAM(0)) };
        }
        return;
    }
    let Some(window) = window else { return };
    let mut h = 0usize;
    let _ = unsafe {
        SendMessageTimeoutW(window, MN_GETHMENU, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 300, Some(&mut h))
    };
    let chose = h != 0 && f(Menu(window, HMENU(h as *mut _)));
    if !chose {
        // Escape until it is gone (one press closes one level).
        for _ in 0..4 {
            if !unsafe { IsWindow(Some(window)) }.as_bool() {
                break;
            }
            let _ = unsafe { PostMessageW(Some(window), WM_KEYDOWN, WPARAM(VK_ESCAPE), LPARAM(0)) };
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

fn pump() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn read_items(menu: Menu) -> Vec<Item> {
    let n = unsafe { GetMenuItemCount(Some(menu.1)) }.max(0);
    (0..n as u32)
        .filter_map(|i| unsafe {
            let mut info = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_STATE | MIIM_SUBMENU | MIIM_STRING,
                ..Default::default()
            };
            GetMenuItemInfoW(menu.1, i, true, &mut info).ok()?;
            let mut buf = vec![0u16; info.cch as usize + 1];
            if info.cch > 0 {
                info.dwTypeData = windows::core::PWSTR(buf.as_mut_ptr());
                info.cch += 1;
                GetMenuItemInfoW(menu.1, i, true, &mut info).ok()?;
            }
            let raw = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
            let separator = info.fType.0 & MFT_SEPARATOR.0 != 0;
            let owner_drawn = info.fType.0 & MFT_OWNERDRAW.0 != 0;
            Some(Item {
                text: if owner_drawn && raw.is_empty() { "\u{2026}".into() } else { label(&raw) },
                enabled: info.fState.0 & MFS_DISABLED.0 == 0,
                checked: info.fState.0 & MFS_CHECKED.0 != 0,
                submenu: !info.hSubMenu.is_invalid(),
                separator,
            })
        })
        .collect()
}

/// A menu entry's words as shown: no `&` mnemonics, no `\t` shortcut column.
pub fn label(raw: &str) -> String {
    let words = raw.split('\t').next().unwrap_or("");
    let mut out = String::new();
    let mut amp = false;
    for c in words.chars() {
        if c == '&' && !amp {
            amp = true;
            continue;
        }
        amp = false;
        out.push(c);
    }
    out.trim().to_string()
}
