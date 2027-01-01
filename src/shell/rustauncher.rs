//! **The launcher beside us** (ADR 0028): Rustauncher, a program of its own that may run or not. Two things pass
//! between the two, and neither needs the other to be there.
//!
//! * **Our look goes to it.** [`tell_look`] keeps `data\look.toml` at what the shell wears now and says so to
//!   every window there is (`NiriWin.Look`); the launcher puts the same on.
//! * **Its clipboard history comes to us.** It writes every copy to `data\clipboard\history.jsonl` beside its
//!   exe. While it runs, one thread here sleeps on that folder and on the launcher's process, and the shelf
//!   shows that history; when it goes, what was shown stays and our own listener goes on with it.
//!
//! Nothing polls: the launcher says when it is up (`Rustauncher.Up`), and every copy is an occasion to look for it.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::Storage::FileSystem::{
    FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_FILE_NAME,
    FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{CreateEventW, OpenProcess, SetEvent, WaitForMultipleObjects, INFINITE, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW, SendMessageTimeoutW, HWND_BROADCAST, HWND_MESSAGE,
    SMTO_ABORTIFHUNG, WM_COPYDATA,
};

use crate::model::events::{DomainEvent, LoadItem, ShelfItem};
use crate::model::lent::{self, What, LENT};
use crate::shell::{dress, log, overlay, win};

/// The launcher's hidden window, and the mark its orders carry.
const SERVICE: PCWSTR = w!("Rustauncher.Service");
const ORDER: usize = 0x524C_4348;

/// History is on in our config, and how long it is.
static WANT: AtomicBool = AtomicBool::new(false);
static MOST: AtomicUsize = AtomicUsize::new(0);
/// What wakes the thread; zero until it runs.
static KICK: AtomicUsize = AtomicUsize::new(0);
/// The folder of the history that is shown now.
static FROM: Mutex<Option<PathBuf>> = Mutex::new(None);
/// What the pump has not taken yet, and what the thread has not sent.
static NEWS: Mutex<Vec<Option<(Vec<ShelfItem>, usize)>>> = Mutex::new(Vec::new());
static ORDERS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ------------------------------------------------------------------------------ its history

/// The config's switch and size; the first "on" starts the thread, which then lives as long as the program.
pub fn set_wanted(on: bool, most: u32) {
    MOST.store(most as usize, Ordering::Relaxed);
    WANT.store(on, Ordering::Relaxed);
    static STARTED: OnceLock<()> = OnceLock::new();
    if on {
        STARTED.get_or_init(|| {
            if let Ok(e) = unsafe { CreateEventW(None, false, false, None) } {
                KICK.store(e.0 as usize, Ordering::Release);
                let _ = std::thread::Builder::new().name("rustauncher".into()).spawn(move || run(HANDLE(KICK.load(Ordering::Acquire) as *mut _)));
            }
        });
    }
    look_again();
}

/// The launcher may have come, or there is something for the thread to do.
pub fn look_again() {
    let e = KICK.load(Ordering::Acquire);
    if e != 0 {
        let _ = unsafe { SetEvent(HANDLE(e as *mut _)) };
    }
}

/// Whether the history shown is the launcher's: our own listener keeps still then.
pub fn lends() -> bool {
    lock(&FROM).is_some()
}

/// Whether `path` is a picture of the launcher's history.
pub fn is_picture(path: &Path) -> bool {
    lock(&FROM).as_deref().is_some_and(|d| path.parent() == Some(d) && path.extension().is_some_and(|e| e == "png"))
}

/// The message the launcher sends to everyone when it is up.
pub fn up() -> u32 {
    static ID: OnceLock<u32> = OnceLock::new();
    *ID.get_or_init(|| unsafe { RegisterWindowMessageW(w!("Rustauncher.Up")) })
}

/// The launcher's entry `id` thrown away on the shelf, or used from it. Sent by the thread: the pump waits for nobody.
pub fn ask(id: u64, forget: bool) {
    lock(&ORDERS).push(format!("{} {id}", if forget { "clip-remove" } else { "clip-lift" }));
    look_again();
}

pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    std::mem::take(&mut *lock(&NEWS)).into_iter().map(|lent| DomainEvent::ClipboardLent { lent, at_ms }).collect()
}

fn tell(news: Option<(Vec<ShelfItem>, usize)>) {
    lock(&NEWS).push(news);
    overlay::wake();
}

/// The launcher that runs: its window and the folder its program lies in.
fn found() -> Option<(HWND, PathBuf)> {
    let h = unsafe { FindWindowExW(Some(HWND_MESSAGE), None, SERVICE, None) }.ok().filter(|h| !h.is_invalid())?;
    Some((h, Path::new(&win::exe_of(h)?).parent()?.join("data")))
}

/// Whether it keeps a history at all: its own switch, on when nothing is said.
pub fn keeps(settings: &str) -> bool {
    settings.parse::<toml_edit::DocumentMut>().ok().and_then(|d| d.get("clipboard")?.get("enabled")?.as_bool()).unwrap_or(true)
}

fn run(kick: HANDLE) {
    loop {
        send_orders();
        if WANT.load(Ordering::Relaxed) {
            if let Some((h, data)) = found() {
                follow(kick, h, &data);
            }
        }
        unsafe { WaitForMultipleObjects(&[kick], false, INFINITE) };
    }
}

/// Show the history in `data` until the launcher goes, or either side is switched off.
fn follow(kick: HANDLE, launcher: HWND, data: &Path) {
    let dir = data.join("clipboard");
    let wide: Vec<u16> = dir.to_string_lossy().encode_utf16().chain([0]).collect();
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(launcher, Some(&mut pid)) };
    let Ok(process) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return };
    let seen = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
    if let Ok(change) = unsafe { FindFirstChangeNotificationW(PCWSTR(wide.as_ptr()), false, seen) } {
        let since = now();
        let on = || WANT.load(Ordering::Relaxed) && keeps(&std::fs::read_to_string(data.join("settings.toml")).unwrap_or_default());
        while on() {
            *lock(&FROM) = Some(dir.clone());
            send_orders();
            if let Ok(text) = std::fs::read_to_string(dir.join("history.jsonl")) {
                let (clips, lead) = lent::shown(lent::read(&text), MOST.load(Ordering::Relaxed), since);
                tell(Some((clips.into_iter().map(|c| item(&dir, c)).collect(), lead)));
            }
            let why = unsafe { WaitForMultipleObjects(&[process, kick, change], false, INFINITE) };
            if why == WAIT_OBJECT_0 {
                break;
            }
            // A copy is a few writes: they are read as one.
            std::thread::sleep(Duration::from_millis(30));
            let _ = unsafe { FindNextChangeNotification(change) };
        }
        let _ = unsafe { FindCloseChangeNotification(change) };
        if lock(&FROM).take().is_some() {
            tell(None);
        }
    }
    let _ = unsafe { CloseHandle(process) };
}

/// An entry as the shelf keeps it. A file that is gone is still an entry, as in the launcher.
fn item(dir: &Path, c: lent::Clip) -> ShelfItem {
    let files = |paths: Vec<PathBuf>| {
        let bytes = paths.iter().filter_map(|p| p.metadata().ok()).filter(|m| m.is_file()).map(|m| m.len()).sum();
        let folder = paths.iter().any(|p| p.is_dir());
        LoadItem::Files(paths, bytes, folder)
    };
    let load = match c.what {
        What::Text(t) => LoadItem::Text(t),
        What::Files(f) => files(f.into_iter().map(PathBuf::from).collect()),
        What::Picture(name) => files(vec![dir.join(name)]),
    };
    ShelfItem { id: c.id | LENT, load }
}

fn send_orders() {
    for order in std::mem::take(&mut *lock(&ORDERS)) {
        let Some((h, _)) = found() else { continue };
        let text: Vec<u16> = order.encode_utf16().chain([0]).collect();
        let d = COPYDATASTRUCT { dwData: ORDER, cbData: (text.len() * 2) as u32, lpData: text.as_ptr() as *mut _ };
        unsafe { SendMessageTimeoutW(h, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as isize), SMTO_ABORTIFHUNG, 2000, None) };
    }
}

// ------------------------------------------------------------------------------ our look

/// What of the shell's look another program needs to look the same, as it stands in `data\look.toml`.
pub fn look() -> String {
    let (d, s) = (dress::now(), dress::surface());
    let mut out = format!("# What NiriWin wears now, for programs that want to look the same. Written by NiriWin, read by nobody here.\nskin = \"{}\"\n", d.skin.word());
    let c = d.c;
    for (name, rgb) in [("ground", c.ground), ("ink", c.ink), ("dim", c.dim), ("accent", c.accent), ("on", c.on), ("second", c.second), ("third", c.third), ("card", s.card), ("line", s.line)] {
        out += &format!("{name} = \"#{rgb:06X}\"\n");
    }
    out
}

/// **Keep the file at what is worn now** and say so when it changes. On the pump's tick: the night of Stickers
/// comes by the clock, and nobody tells.
pub fn tell_look() {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let text = look();
    if *lock(&LAST) == text {
        return;
    }
    let (path, tmp) = (log::data_dir().join("look.toml"), log::data_dir().join("look.tmp"));
    if std::fs::write(&tmp, &text).and_then(|()| std::fs::rename(&tmp, &path)).is_ok() {
        *lock(&LAST) = text;
        unsafe {
            let _ = PostMessageW(Some(HWND_BROADCAST), RegisterWindowMessageW(w!("NiriWin.Look")), WPARAM(0), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_history_switched_off_there_is_not_lent() {
        assert!(keeps("") && keeps("theme = \"dark\"\n[clipboard]\nmax = 5\n"));
        assert!(!keeps("[clipboard]\nenabled = false\n"));
    }

    #[test]
    fn the_look_reads_back() {
        let d: toml_edit::DocumentMut = look().parse().expect("toml");
        assert!(crate::model::skin::Skin::parse(d["skin"].as_str().unwrap()).is_some());
        assert!(d["card"].as_str().unwrap().starts_with('#'));
    }
}
