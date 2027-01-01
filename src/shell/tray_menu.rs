//! **A tray icon's own context menu, inside the frame's popout**: the program is asked for its
//! menu as a right click asks it, the native menu window (`#32768`) is caught as it opens,
//! moved off screen, read through `MN_GETHMENU` and closed. A chosen entry opens the menu the
//! same way again and selects that entry, so programs that read the choice back
//! (`TPM_RETURNCMD`) and programs that wait for `WM_COMMAND` both act on it.
//!
//! A right click on the icon shows the same entries as a menu of ours ([`pop`], ADR 0026), so a program's menu
//! wears the skin too; with Shift held it is the program's own. A left click goes to the program as it is, and the
//! menu it opens, if it opens one, is caught and shown in ours the same way ([`pop_left`]).
//!
//! Programs whose menu is not a native one (Qt, some WinUI) show none: their popout keeps
//! the title, and a right click on the icon still opens their own menu.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetDoubleClickTime, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMenuItemCount, GetMenuItemInfoW, GetWindowThreadProcessId, IsWindow, PeekMessageW, PostMessageW,
    SendMessageTimeoutW, SetWindowPos, TranslateMessage, EVENT_SYSTEM_MENUPOPUPSTART, HMENU, HWND_BOTTOM, MENUITEMINFOW,
    MFS_CHECKED, MFS_DISABLED, MFT_OWNERDRAW, MFT_SEPARATOR, MIIM_FTYPE, MIIM_STATE, MIIM_STRING, MIIM_SUBMENU, MSG,
    PM_REMOVE, SMTO_ABORTIFHUNG, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, WINEVENT_OUTOFCONTEXT, WM_KEYDOWN,
};

use crate::model::menu::{icon_for_words, Face, Menu, Row, State};
use crate::model::tray_wire::{click_events, Button};
use crate::shell::menu::Ask;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub text: String,
    pub enabled: bool,
    pub checked: bool,
    pub submenu: bool,
    pub separator: bool,
    /// What the submenu holds before it is opened; many a program fills it only then.
    pub items: Vec<Item>,
}

/// Each icon's menu as last read.
static MENUS: Mutex<Option<HashMap<u64, Vec<Item>>>> = Mutex::new(None);
/// Those that something was chosen in since: they may say something else now.
static STALE: Mutex<Vec<u64>> = Mutex::new(Vec::new());

fn keep(key: u64, list: Vec<Item>) {
    lock(&STALE).retain(|k| *k != key);
    lock(&MENUS).get_or_insert_with(HashMap::new).insert(key, list);
}

/// The icon whose menu a worker is busy with: one at a time, a program has one menu open.
static BUSY: Mutex<Option<u64>> = Mutex::new(None);
/// A left click is being watched for the menu it opens.
static WATCHING: AtomicBool = AtomicBool::new(false);

/// Whether the worker of `key` may begin.
fn claim(key: u64) -> bool {
    let mut busy = lock(&BUSY);
    let free = busy.is_none();
    if free {
        *busy = Some(key);
    }
    free
}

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
const VK_RIGHT: usize = 0x27;
/// The words of an entry a program draws itself.
const UNNAMED: &str = "\u{2026}";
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
    spawn(key, Button::Right, false, move |menu| {
        keep(key, read_items(menu));
        crate::shell::frame::repaint_all();
        false
    });
}

/// Choose entry `index` of `key`'s menu (as [`items`] listed it).
pub fn invoke(key: u64, index: usize) {
    invoke_at(key, Button::Right, items(key), vec![index]);
}

/// Choose the entry the places `path` lead to, through submenus, in the menu `button` opens, shown as `list`.
fn invoke_at(key: u64, button: Button, mut list: Vec<Item>, path: Vec<usize>) {
    // The menu may have changed since it was shown: the entries are found by their words.
    let mut words = Vec::new();
    for i in &path {
        let Some(it) = list.get(*i).cloned() else { return };
        words.push(it.text);
        list = it.items;
    }
    lock(&STALE).push(key);
    // A person's choice waits for whoever is reading a menu now.
    let steps = words.into_iter().zip(path).collect();
    spawn(key, button, true, move |menu| follow(menu, steps));
}

/// The entries `steps` (their words, and their places when those are gone) chosen one after another.
fn follow(mut menu: Native, steps: Vec<(String, usize)>) -> bool {
    for (n, (word, index)) in steps.iter().enumerate() {
        let now = read_items(menu);
        let at = now.iter().position(|i| i.text == *word && i.enabled && !i.separator).unwrap_or(*index);
        let _ = unsafe { SendMessageTimeoutW(menu.0, MN_SELECTITEM, WPARAM(at), LPARAM(0), SMTO_ABORTIFHUNG, 300, None) };
        CAUGHT.with(|c| c.set(None));
        let last = n + 1 == steps.len();
        let _ = unsafe { PostMessageW(Some(menu.0), WM_KEYDOWN, WPARAM(if last { VK_RETURN } else { VK_RIGHT }), LPARAM(0)) };
        if last {
            return true;
        }
        // Its submenu opens in a window of its own, caught as the first one was.
        let Some(next) = caught(Duration::from_millis(500), false).and_then(menu_of) else { return false };
        menu = next;
    }
    false
}

/// **`key`'s own menu, in our clothes**, where `ask` says; `own`, or a menu that cannot be read, is left to the
/// program: it is sent the right click.
pub fn pop(key: u64, ask: Ask, own: bool) {
    let theirs = move || crate::shell::tray_host::click(key, Button::Right, ask.at.0, ask.at.1);
    if own || foreign(key) {
        return theirs();
    }
    if !items(key).is_empty() && !lock(&STALE).contains(&key) {
        // As it was when the pointer came to the icon.
        return if readable(&items(key)) { show(key, ask, Button::Right, items(key)) } else { theirs() };
    }
    // It is not read yet, or is being read now. One that comes when something else was asked for is not wanted.
    let (mine, front) = (crate::shell::menu::ask(), crate::shell::task_windows::foreground());
    let _ = std::thread::Builder::new().name("tray-pop".into()).spawn(move || {
        let ours = read_now(key) && readable(&items(key));
        if crate::shell::menu::asked() != mine || crate::shell::task_windows::foreground() != front {
            return;
        }
        if ours { show(key, ask, Button::Right, items(key)) } else { theirs() }
    });
}

/// **A left click on `key`**: the program hears it as it always did; a menu it answers with is shown in our clothes.
/// `own`, or a menu that cannot be read, is left to the program.
pub fn pop_left(key: u64, ask: Ask, own: bool) {
    let theirs = move || crate::shell::tray_host::click(key, Button::Left, ask.at.0, ask.at.1);
    // The second press of a double click is not kept waiting.
    if own || WATCHING.swap(true, Ordering::SeqCst) {
        return theirs();
    }
    let mine = crate::shell::menu::ask();
    let _ = std::thread::Builder::new().name("tray-left".into()).spawn(move || {
        // The pointer's coming has the other menu read: a moment for that one to be put away, no more.
        let until = Instant::now() + Duration::from_millis(400);
        let mut free = claim(key);
        while !free && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
            free = claim(key);
        }
        let front = unsafe { GetForegroundWindow() };
        let target = crate::shell::tray_host::target(key);
        let list = match target {
            Some((hwnd, ..)) if free => left_menu(hwnd, theirs),
            _ => {
                theirs();
                None
            }
        };
        if free {
            *lock(&BUSY) = None;
        }
        WATCHING.store(false, Ordering::SeqCst);
        let (Some(list), Some((hwnd, callback, uid, version))) = (list, target) else { return };
        if !readable(&list) {
            // Asked again, unwatched; not through `click`, which would call it a double one.
            return crate::shell::tray_host::send(hwnd, callback, click_events(version, uid, Button::Left, false, ask.at.0, ask.at.1));
        }
        // The program took the foreground for its menu: back to whoever had it.
        if unsafe { GetForegroundWindow() } != front {
            let _ = crate::shell::place::foreground(front);
        }
        if crate::shell::menu::asked() == mine {
            crate::shell::bar_panel::close();
            show(key, ask, Button::Left, list);
        }
    });
}

/// `click` made, and the native menu the program of `hwnd` answers it with: read and put away. `None`: it opened none.
pub fn left_menu(hwnd: HWND, click: impl FnOnce()) -> Option<Vec<Item>> {
    let mut list = None;
    // Some programs wait for a second press before they answer the first.
    let wait = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64 + 300);
    let caught = catch(hwnd, Button::Left, wait, true, click, |menu| {
        list = Some(read_items(menu));
        false
    });
    // Caught but not read is a menu all the same: an empty one, left to the program.
    (caught == Some(true)).then(|| list.unwrap_or_default())
}

/// `key`'s menu read before this returns; whether there is one.
fn read_now(key: u64) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let asked = spawn(key, Button::Right, true, move |menu| {
        keep(key, read_items(menu));
        let _ = tx.send(());
        false
    });
    // The menu caught to be read is put away before anything else is asked of its program.
    let read = asked && rx.recv().is_ok();
    while read && lock(&BUSY).is_some_and(|k| k == key) {
        std::thread::sleep(Duration::from_millis(5));
    }
    read
}

/// Every entry says what it is: one a program draws itself and names nowhere cannot be shown for it.
fn readable(list: &[Item]) -> bool {
    !list.is_empty() && list.iter().all(|i| i.separator || (i.text != UNNAMED && !i.text.is_empty()))
}

/// What a chosen entry asks: the entry itself, or the program's own menu where a submenu could not be read.
#[derive(Clone)]
enum Chosen {
    Entry(Vec<usize>),
    Theirs,
}

fn show(key: u64, ask: Ask, button: Button, list: Vec<Item>) {
    let shown = list.clone();
    let build = move || {
        let (tip, app) = crate::shell::frame::tray_link::tip(key)?;
        let exe = crate::shell::tray_host::icons().into_iter().find(|i| i.key == key).map(|i| i.exe).unwrap_or_default();
        let title = crate::model::procs::titled(&app);
        let note = tip.lines().next().unwrap_or("").trim().to_string();
        let note = if note.eq_ignore_ascii_case(&title) { String::new() } else { note };
        Some(page(Menu::new(Face::Program(exe), title, note), &shown, &[]))
    };
    crate::shell::menu::open(ask, build, move |c, _| match c {
        Chosen::Entry(path) => invoke_at(key, button, list.clone(), path),
        Chosen::Theirs => crate::shell::tray_host::click(key, button, ask.at.0, ask.at.1),
    });
}

fn page(menu: Menu<Chosen>, list: &[Item], path: &[usize]) -> Menu<Chosen> {
    list.iter().enumerate().fold(menu, |m, (n, i)| {
        let at: Vec<usize> = path.iter().copied().chain([n]).collect();
        let icon = icon_for_words(&i.text);
        match i {
            i if i.separator => m.rule(),
            i if i.submenu && i.enabled && readable(&i.items) => m.more(icon, i.text.clone(), "", page(Menu::new(Face::None, i.text.clone(), ""), &i.items, &at)),
            i => m.row(Row::Act {
                icon,
                label: i.text.clone(),
                note: String::new(),
                state: if i.checked { State::Tick(true) } else { State::None },
                enabled: i.enabled,
                alarm: false,
                stay: false,
                act: if i.submenu { Chosen::Theirs } else { Chosen::Entry(at) },
            }),
        }
    })
}

/// A native menu window and the menu it shows.
#[derive(Clone, Copy)]
struct Native(HWND, HMENU);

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

fn native(hwnd: HWND) -> bool {
    let mut buf = [0u16; 16];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize]) == "#32768"
}

/// After a left click a menu a program draws itself stays where it put it.
unsafe extern "system" fn on_native_menu(hook: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, thread: u32, time: u32) {
    if native(hwnd) {
        unsafe { on_menu(hook, event, hwnd, object, child, thread, time) }
    }
}

/// On a worker: click `key` with `button`, catch its menu, run `f`; `f` returns whether it chose an
/// entry (else the menu is closed with Escape). `false`: a worker is busy with another, or `key` has none.
/// `wait`: until that one is done.
fn spawn(key: u64, button: Button, wait: bool, f: impl FnOnce(Native) -> bool + Send + 'static) -> bool {
    // What is known to be foreign is the right click's menu only.
    let foreign = move || button == Button::Right && foreign(key);
    if foreign() || !wait && !claim(key) {
        return false;
    }
    let _ = std::thread::Builder::new().name("tray-menu".into()).spawn(move || {
        let until = Instant::now() + Duration::from_secs(3);
        while wait && !claim(key) {
            if Instant::now() > until {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        // What was found out while this waited.
        if foreign() {
            *lock(&BUSY) = None;
            return;
        }
        if let Some((hwnd, callback, uid, version)) = crate::shell::tray_host::target(key) {
            // shortcut: a program placing its menu at the cursor rather than at these coordinates
            // shows it there for the instant before the hook moves it.
            let click = || crate::shell::tray_host::send(hwnd, callback, click_events(version, uid, button, false, -32000, -32000));
            if catch(hwnd, button, Duration::from_millis(1500), false, click, f) == Some(false) && button == Button::Right {
                lock(&FOREIGN).get_or_insert_with(Default::default).insert(key);
            }
        }
        *lock(&BUSY) = None;
    });
    true
}

/// The menu window that opens within `wait`, off screen by then. `one`: a menu that comes after another press of
/// the mouse is that press's, not ours.
fn caught(wait: Duration, one: bool) -> Option<HWND> {
    let until = Instant::now() + wait;
    loop {
        pump();
        if let Some(w) = CAUGHT.with(|c| c.get()) {
            return Some(w);
        }
        let pressed = || [VK_LBUTTON, VK_RBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0);
        if Instant::now() > until || one && pressed() {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn menu_of(window: HWND) -> Option<Native> {
    let mut h = 0usize;
    let _ = unsafe { SendMessageTimeoutW(window, MN_GETHMENU, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 300, Some(&mut h)) };
    (h != 0).then(|| Native(window, HMENU(h as *mut _)))
}

/// `click` made, the menu the program of `hwnd` opens caught and given to `f`; whether there was one that can be
/// read. `None`: it could not be listened for (the click is made all the same).
fn catch(hwnd: HWND, button: Button, wait: Duration, one: bool, click: impl FnOnce(), f: impl FnOnce(Native) -> bool) -> Option<bool> {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    CAUGHT.with(|c| c.set(None));
    let hook = unsafe { SetWinEventHook(EVENT_SYSTEM_MENUPOPUPSTART, EVENT_SYSTEM_MENUPOPUPSTART, None, Some(if button == Button::Right { on_menu } else { on_native_menu }), pid, 0, WINEVENT_OUTOFCONTEXT) };
    click();
    if hook.is_invalid() {
        return None;
    }
    let window = caught(wait, one);
    if !window.is_some_and(native) {
        // Not a menu we can read: put away whatever the ask opened.
        // Escape, not WM_CLOSE: the window the event named is not known to be only a popup.
        if let Some(w) = window {
            let _ = unsafe { PostMessageW(Some(w), WM_KEYDOWN, WPARAM(VK_ESCAPE), LPARAM(0)) };
        }
        let _ = unsafe { UnhookWinEvent(hook) };
        return Some(false);
    }
    // Hooked until the choice is made: a submenu on the way to it is caught too.
    let chose = window.and_then(menu_of).is_some_and(f);
    let _ = unsafe { UnhookWinEvent(hook) };
    let window = window.unwrap_or_default();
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
    Some(true)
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

fn read_items(menu: Native) -> Vec<Item> {
    read_menu(menu.1, 0)
}

fn read_menu(menu: HMENU, deep: u32) -> Vec<Item> {
    let n = unsafe { GetMenuItemCount(Some(menu)) }.max(0);
    (0..n as u32)
        .filter_map(|i| unsafe {
            let mut info = MENUITEMINFOW {
                cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_FTYPE | MIIM_STATE | MIIM_SUBMENU | MIIM_STRING,
                ..Default::default()
            };
            GetMenuItemInfoW(menu, i, true, &mut info).ok()?;
            let sub = info.hSubMenu;
            let mut buf = vec![0u16; info.cch as usize + 1];
            if info.cch > 0 {
                info.dwTypeData = windows::core::PWSTR(buf.as_mut_ptr());
                info.cch += 1;
                GetMenuItemInfoW(menu, i, true, &mut info).ok()?;
            }
            let raw = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())]);
            let separator = info.fType.0 & MFT_SEPARATOR.0 != 0;
            let owner_drawn = info.fType.0 & MFT_OWNERDRAW.0 != 0;
            Some(Item {
                text: if owner_drawn && raw.is_empty() { UNNAMED.into() } else { label(&raw) },
                enabled: info.fState.0 & MFS_DISABLED.0 == 0,
                checked: info.fState.0 & MFS_CHECKED.0 != 0,
                submenu: !sub.is_invalid(),
                separator,
                items: if sub.is_invalid() || deep > 3 { Vec::new() } else { read_menu(sub, deep + 1) },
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

#[cfg(test)]
mod tests {
    use super::*;

    fn item(text: &str) -> Item {
        Item { text: text.into(), enabled: true, checked: false, submenu: false, separator: false, items: Vec::new() }
    }

    #[test]
    fn a_programs_menu_becomes_ours_entry_for_entry() {
        let line = Item { separator: true, ..item("") };
        let status = Item { submenu: true, items: vec![item("Online"), Item { checked: true, ..item("Away") }], ..item("Status") };
        let late = Item { submenu: true, ..item("Recent") };
        let list = [item("Open"), line, status, late, Item { enabled: false, ..item("Update") }, item("Quit")];
        assert!(readable(&list));
        let m = page(Menu::default(), &list, &[]);
        assert_eq!(m.rows.len(), 6);
        // The way to an entry is its place in the program's own menu, the lines counted.
        let Row::More { menu, .. } = &m.rows[2] else { panic!("a page") };
        assert!(matches!(&menu.rows[1], Row::Act { act: Chosen::Entry(p), state: State::Tick(true), .. } if *p == [2, 1]));
        assert!(matches!(&m.rows[3], Row::Act { act: Chosen::Theirs, .. }), "what it fills only when opened is the program's to open");
        assert!(matches!(&m.rows[4], Row::Act { enabled: false, .. }));
        assert!(matches!(&m.rows[5], Row::Act { act: Chosen::Entry(p), icon: "power_settings_new", .. } if *p == [5]));
    }

    #[test]
    fn a_menu_that_does_not_say_what_it_offers_is_left_to_its_program() {
        assert!(!readable(&[item("Open"), item(UNNAMED)]) && !readable(&[]));
    }
}
