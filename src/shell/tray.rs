//! The tray: the program's only visible surface, and its lifecycle desk.
//!
//! "Three items and no more" stood here, and it is buried honestly rather than left to
//! rot: the item **count** stopped being the invariant when the log and the refusal dump
//! needed a way in from outside (issue 10), and the configurator will bring a sixth. The
//! invariant that survives is narrower and the one that was ever load-bearing: **the tray
//! neither asks nor decides.** Every item here is a file operation or a Win32 call - the
//! decisions were taken in issue `11` and the spec's fixed frame.
//!
//! Four things are load-bearing:
//!
//! * **No window of our own.** The icon hangs on the hidden top-level window ticket 26
//!   already raised for `WM_QUERYENDSESSION`; [`on_message`] is called from its window
//!   procedure. A second invisible window would be a second thing to keep alive.
//! * **Exactly one file outside the program folder**, ever: the Startup shortcut, and
//!   only while the toggle is on. Everything else - the log, the persistent strip -
//!   lives in `.\data\` beside the exe (spec, "one static exe").
//! * **The tray writes no file of the program's own** (ticket 35). The persistent strip
//!   moved out of here into `shell::lifecycle` in full - write, read and delete - where
//!   the core map pointed in the first place, and the restart below now finds it already
//!   on disk instead of authoring it.
//! * **The restart exits without the cascade.** The successor inherits the desktop
//!   exactly as it stands, parked columns included; unparking here would scatter the
//!   very strip we just handed over (issue 11 §6). The clean cascade belongs to the
//!   *exit* item, and only to it.
//! * **The tray is the escalation floor** (ticket 39). It can speak on any Windows
//!   desktop, at any foreground, and whether or not the top bar exists - so every
//!   lasting state reaches the person here and every other surface is an amplifier.
//!   The two shapes get two carriers, because they *are* two shapes: a state lasts and
//!   is carried by the standing tip ([`tip`]), an event happened once and is announced
//!   once ([`announces`]). A toast for a lasting state would fire on every `Alt+Tab`
//!   into an elevated console; a standing signal for an event would be lit forever.
//!
//! Neither carrier is a new build input. The tip is `NIM_MODIFY` over the `NIF_TIP`
//! that already stands, and the balloon is `NIF_INFO` on the same structure - a
//! different icon would need a resource script and would answer nothing, because "the
//! icon changed" is not an answer to "why did my hotkey do nothing".
//!
//! The order issue 11 §6 laid down for the restart - write the handoff, then ask for
//! elevation, and delete it again if elevation is refused - is gone with the thing it
//! ordered. UAC is still cancellable, and a cancelled restart is still invisible; it is
//! invisible for free now, because there is nothing left here to undo.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    IShellLinkW, SHGetKnownFolderPath, ShellExecuteExW, ShellLink, Shell_NotifyIconW,
    FOLDERID_Startup, KNOWN_FOLDER_FLAG, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO,
    NIM_ADD, NIM_DELETE, NIM_MODIFY, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, SEE_MASK_NOASYNC,
    SHELLEXECUTEINFOW, ShellExecuteW,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, FindWindowW, GetCursorPos, GetSystemMetrics,
    LoadIconW, LoadImageW, RegisterWindowMessageW, SetForegroundWindow, TrackPopupMenu, HICON,
    IDI_APPLICATION, IMAGE_ICON, LR_SHARED, SM_CXSMICON, SM_CYSMICON, MF_CHECKED,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, SW_SHOWNORMAL, TPM_RETURNCMD, TPM_RIGHTBUTTON,
    WM_APP, WM_LBUTTONUP, WM_RBUTTONUP,
};

use crate::model::intents::Diagnostic;
use crate::shell::{bar, config_ui, lifecycle, log, pump, single_instance};

/// The icon's callback message. `WM_APP` itself is the keyboard thread's doorbell
/// (`observe::WM_WAKE`), so this one sits next to it.
const WM_TRAY: u32 = WM_APP + 1;

const ICON_ID: u32 = 1;

const ID_AUTOSTART: usize = 1;
const ID_RESTART: usize = 2;
const ID_EXIT: usize = 3;
const ID_OPEN_LOG: usize = 4;
const ID_DUMP_REFUSALS: usize = 5;
const ID_SETTINGS: usize = 6;
const ID_SUPPORT: usize = 7;

/// Where the tray's "Support NiriWin" item sends people.
pub const SUPPORT_URL: &str = "https://paypal.me/codedagoth";

/// The Startup-folder shortcut. **The one file this program ever writes outside its
/// own folder**, and the user's to delete by hand if they prefer.
const SHORTCUT: &str = "NiriWin.lnk";

/// How long a successor waits for its predecessor to let go of the single-instance
/// mutex. Deliberately shorter than the watchdog's 2 s grace: the successor must be
/// holding the mutex by the time the outgoing watchdog looks, or a rescue fires on an
/// intentional restart.
const HANDOVER_TRIES: usize = 30;
const HANDOVER_STEP_MS: u64 = 50;

/// Set by the menu (which runs inside the window procedure) and read by the pump on
/// its next tick. The restart needs the model's strip, and the window procedure has no
/// way to reach it - the same arrangement the keyboard hook already uses.
static RESTART: AtomicBool = AtomicBool::new(false);

/// `TaskbarCreated`, registered at install time. Explorer restarts; an icon that did
/// not come back would be a program with no way out but the emergency chord.
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

/// **The two lasting states, and the whole of what the standing tip reports.** Written
/// by the pump thread and read by it; the atomics are for `static`, not for a race.
///
/// Deafness is deliberately *not* a state of the model - the model neither records it
/// nor reacts to it (CONTEXT.md, *Deafness*), so it is measured and shown entirely here.
/// Dormancy is a state of the model and arrives as the diagnostic the model already
/// emits; it is kept here only so the tip can rank the two.
static DEAF: AtomicBool = AtomicBool::new(false);
static DORMANT: AtomicBool = AtomicBool::new(false);

/// **One balloon per session**, whatever the count. The announcement is a pointer and
/// not a report - the report is the log, which is where a person who wants the list is
/// going anyway - so there is nothing to deduplicate per rule and no counter to keep.
static ANNOUNCED: AtomicBool = AtomicBool::new(false);

// ---------------------------------------------------------------- the icon and menu

/// Hang the icon on the session window ticket 26 already raised.
pub fn install(log: &mut log::Log) {
    let Ok(hwnd) = (unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) }) else {
        log.line("tray: the session window is missing; no tray icon this session");
        return;
    };
    TASKBAR_CREATED.store(
        unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        Ordering::Relaxed,
    );
    log.line(&format!(
        "tray: installed={} own_icon={} autostart={} SystemRoot={}",
        add_icon(hwnd),
        own_icon().is_some(),
        autostart_enabled(),
        std::env::var("SystemRoot").is_ok()
    ));
}

fn add_icon(hwnd: HWND) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: core::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: own_icon().unwrap_or_else(|| unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default()),
        ..Default::default()
    };
    // **The live tip, never a literal.** Explorer restarting re-adds the icon through
    // this very function, and a literal here would quietly drop the standing signal on
    // every `TaskbarCreated` - precisely while a person is looking for it.
    fill(&mut data.szTip, current_tip());
    unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool()
}

/// The program's own icon - resource 1, linked into the exe by `build.rs` from
/// `assets/niriwin.ico` - at the tray's size for this DPI. `None` only for a build
/// without it (a test binary); the caller falls back to the stock icon.
fn own_icon() -> Option<HICON> {
    let exe = unsafe { GetModuleHandleW(None) }.ok()?;
    let (cx, cy) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
    // LR_SHARED: the system owns the handle, so re-adding after `TaskbarCreated` leaks nothing.
    let icon = unsafe { LoadImageW(Some(exe.into()), PCWSTR(1 as _), IMAGE_ICON, cx, cy, LR_SHARED) }.ok()?;
    Some(HICON(icon.0))
}

/// As much of `s` as fits, NUL-terminated. Every string this file hands Win32 goes
/// through here: the fields are fixed arrays and the tip is the one a person reads.
fn fill(dst: &mut [u16], s: &str) {
    let last = dst.len() - 1;
    dst[..last]
        .iter_mut()
        .zip(s.encode_utf16())
        .for_each(|(slot, c)| *slot = c);
}

/// Take the icon down before leaving. Windows only reaps an orphaned icon when the
/// user happens to sweep the mouse over it, and a ghost NiriWin in the tray is exactly
/// the kind of trace this program promises not to leave.
pub fn remove_icon() {
    let Ok(hwnd) = (unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) }) else {
        return;
    };
    let data = NOTIFYICONDATAW {
        cbSize: core::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

/// Called first thing from the session window's procedure. `None` means "not ours".
pub fn on_message(hwnd: HWND, msg: u32, _w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let taskbar = TASKBAR_CREATED.load(Ordering::Relaxed);
    if taskbar != 0 && msg == taskbar {
        add_icon(hwnd);
        return Some(LRESULT(0));
    }
    if msg != WM_TRAY {
        return None;
    }
    let event = (l.0 as u32) & 0xFFFF;
    // The balloon was a pointer at the log, so clicking it goes where it pointed - the
    // same call the "Open log" item makes, and deliberately not a second surface that
    // would try to recite what the log already holds.
    if event == NIN_BALLOONUSERCLICK {
        open_with_shell(&log::data_dir().join(log::FILE));
        return Some(LRESULT(0));
    }
    if event == WM_RBUTTONUP || event == WM_LBUTTONUP {
        menu(hwnd);
    }
    Some(LRESULT(0))
}

fn menu(hwnd: HWND) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
        return;
    };
    let check = if autostart_enabled() {
        MF_CHECKED
    } else {
        MF_UNCHECKED
    };
    unsafe {
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, w!("Settings"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING | check, ID_AUTOSTART, w!("Start with Windows"));
        let _ = AppendMenuW(
            menu,
            MF_STRING,
            ID_RESTART,
            w!("Restart with administrator rights"),
        );
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN_LOG, w!("Open log"));
        let _ = AppendMenuW(menu, MF_STRING, ID_DUMP_REFUSALS, w!("Dump refusals"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, ID_SUPPORT, w!("Support NiriWin ♥"));
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, w!("Exit"));
    }

    let mut p = POINT::default();
    let chosen = unsafe {
        let _ = GetCursorPos(&mut p);
        // The documented dance: without the foreground first, the menu never receives
        // its dismissal and hangs around after the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        cmd.0 as usize
    };

    let mut log = log::Log::open(&log::data_dir(), "manager");
    match chosen {
        // The one item that opens a window of ours. The window lives on its own UI thread
        // (`configurator-port/03`); the first click starts it, every later one brings the
        // same window forward.
        ID_SETTINGS => {
            log.line(&format!("tray: settings ok={}", config_ui::open()));
        }
        ID_AUTOSTART => {
            let want = !autostart_enabled();
            let ok = set_autostart(want);
            log.line(&format!(
                "tray: autostart {} ok={ok} ({})",
                if want { "on" } else { "off" },
                shortcut_path().map_or_else(|| "?".into(), |p| p.display().to_string())
            ));
        }
        // The window procedure cannot reach the model; the pump picks this up on its
        // next tick, at most 400 ms away.
        ID_RESTART => {
            log.line("tray: restart with administrator rights requested");
            RESTART.store(true, Ordering::SeqCst);
        }
        ID_OPEN_LOG => {
            let path = log::data_dir().join(log::FILE);
            log.line(&format!("tray: open log ok={}", open_with_shell(&path)));
        }
        // The seam is not touched: the tray still cannot reach the model, it only drops
        // the sentinel on the floor. The pump dumps within a second and opens the result.
        ID_DUMP_REFUSALS => {
            let ok = std::fs::write(log::data_dir().join(pump::DUMP_SENTINEL), "").is_ok();
            log.line(&format!("tray: refusal dump requested ok={ok}"));
        }
        // Not `open_with_shell`: its Notepad fallback makes no sense for a URL.
        ID_SUPPORT => {
            let url = wide(OsStr::new(SUPPORT_URL));
            let r = unsafe {
                ShellExecuteW(
                    None,
                    w!("open"),
                    PCWSTR(url.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
            };
            log.line(&format!("tray: support link ok={}", r.0 as usize > 32));
        }
        ID_EXIT => {
            remove_icon();
            lifecycle::clean_exit("tray");
            // Never `PostQuitMessage`: `WM_QUIT` is the lowest-priority message there
            // is, so returning to the loop hands the pending rescan a chance to re-park
            // everything the cascade just brought back (ticket 26).
            std::process::exit(0);
        }
        _ => {}
    }
}

// ----------------------------------------------- the standing tip and the one balloon

/// The tip at rest. Not a sentence: nothing has happened, and a program that explains
/// itself when there is nothing to explain teaches the person to stop reading.
const TIP_AT_REST: &str = "NiriWin";

/// The tip while the program cannot hear the keyboard. It **explains** rather than
/// labels: the person arrives here from a hotkey that did nothing, and "deaf" on its own
/// is not an answer to that question. No remedy is offered - see [`menu`], where
/// `ID_RESTART` stays what it always was and is never proposed on account of deafness.
const TIP_DEAF: &str =
    "NiriWin cannot hear the keyboard: the window in front runs with higher rights.";

/// The tip while the program is dormant. From outside, dormancy looks like the program
/// having died, which is the whole reason it escalates at all.
const TIP_DORMANT: &str =
    "NiriWin is standing by: this is not the Windows desktop it started on.";

const BALLOON_TITLE: &str = "NiriWin: check your configuration";
const BALLOON_TEXT: &str = "Something in niriwin.toml was not understood and was stepped \
                            over; the rest of the file is in use. Click here to open the \
                            log for the list.";

/// **State to tip**: the whole of what the tray says about the program as a whole, and
/// pure, so it is the one part of this file a test can reach.
///
/// **Dormancy outranks deafness wherever both hold.** While dormant no hotkey does
/// anything regardless of who holds the foreground, so naming the foreground would
/// explain the wrong cause.
pub fn tip(dormant: bool, deaf: bool) -> &'static str {
    match (dormant, deaf) {
        (true, _) => TIP_DORMANT,
        (false, true) => TIP_DEAF,
        (false, false) => TIP_AT_REST,
    }
}

/// **Event to balloon**: which of the model's escalating statements is announced rather
/// than merely stood for.
///
/// [`Diagnostic::escalates`] decides the *audience* and this decides the *shape*: every
/// escalating line but one happened once and can only be announced, while
/// [`Diagnostic::Dormant`] lasts and is carried by [`tip`] instead. The table is read,
/// never widened - deafness is not in it at all, because it is not a statement of the
/// model's.
pub fn announces(d: &Diagnostic) -> bool {
    d.escalates() && !matches!(d, Diagnostic::Dormant { .. })
}

fn current_tip() -> &'static str {
    tip(
        DORMANT.load(Ordering::Relaxed),
        DEAF.load(Ordering::Relaxed),
    )
}

/// **Hearing, as the pump last measured it.** The floor updates its own tip and then
/// tells the amplifier; the bar may be absent or switched off, and that is exactly the
/// difference between the two.
///
/// Logged on the transition and only on the transition - the fact is re-measured on
/// every foreground change and on every rescan, and a line per rescan is not a log.
pub fn set_deaf(deaf: bool, log: &mut log::Log) {
    if DEAF.swap(deaf, Ordering::Relaxed) == deaf {
        return;
    }
    log.line(match deaf {
        true => "hearing: lost - the window in front outranks us; no chord arrives",
        // The return of hearing has no event of its own: this is the mandatory rescan
        // or a foreground change speaking, and the rescan has already absorbed whatever
        // the layout missed.
        false => "hearing: back",
    });
    set_tooltip();
    bar::set_deaf(deaf);
}

/// Dormancy, off the diagnostic the model already emits. No log line of its own: the
/// model's own statement is written where every other diagnostic is.
pub fn set_dormant(dormant: bool) {
    if DORMANT.swap(dormant, Ordering::Relaxed) != dormant {
        set_tooltip();
    }
}

/// `NIM_MODIFY` over the tip that already stands. Nothing else on the structure is
/// touched: `NIF_TIP` alone means the icon, the callback and the balloon are left as
/// they are.
fn set_tooltip() {
    let Ok(hwnd) = (unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) }) else {
        return;
    };
    let mut data = NOTIFYICONDATAW {
        cbSize: core::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_TIP,
        ..Default::default()
    };
    fill(&mut data.szTip, current_tip());
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
    }
}

/// **One balloon per session**, raised by the first misconfiguration of any kind and by
/// nothing afterwards. Called on every diagnostic; it is the latch, not the caller, that
/// keeps the promise, so no call site has to know whether it is the first.
///
/// If the icon is not there at all, the session log is the whole of it: a missing
/// surface gets no second rescue.
pub fn announce(d: &Diagnostic, log: &mut log::Log) {
    if !announces(d) || ANNOUNCED.swap(true, Ordering::Relaxed) {
        return;
    }
    let Ok(hwnd) = (unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) }) else {
        return;
    };
    let mut data = NOTIFYICONDATAW {
        cbSize: core::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    fill(&mut data.szInfoTitle, BALLOON_TITLE);
    fill(&mut data.szInfo, BALLOON_TEXT);
    let ok = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool();
    log.line(&format!("balloon: one per session, raised ok={ok}"));
}

// ------------------------------------------------------------------------ autostart

/// The Startup folder, asked of the shell rather than assembled from `%APPDATA%`: the
/// folder is redirectable and the shell is the only thing that knows where it went.
fn startup_dir() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Startup, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
        s.map(PathBuf::from)
    }
}

/// Where the one file outside the program folder lives, when it lives at all.
pub fn shortcut_path() -> Option<PathBuf> {
    startup_dir().map(|d| d.join(SHORTCUT))
}

pub fn autostart_enabled() -> bool {
    shortcut_path().is_some_and(|p| p.exists())
}

/// Create or remove the shortcut. Nothing else is touched anywhere - no registry key,
/// no scheduled task, no second copy of the exe.
pub fn set_autostart(on: bool) -> bool {
    let Some(path) = shortcut_path() else {
        return false;
    };
    if !on {
        // Already gone counts as removed: the user is invited to delete it by hand.
        return std::fs::remove_file(&path).is_ok() || !path.exists();
    }
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    unsafe {
        // The shell link is an apartment object. A different model already in place is
        // not an error here - the call is made once, from the thread that pumps.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(link) = CoCreateInstance::<_, IShellLinkW>(&ShellLink, None, CLSCTX_INPROC_SERVER)
        else {
            return false;
        };
        let exe_w = wide(exe.as_os_str());
        if link.SetPath(PCWSTR(exe_w.as_ptr())).is_err() {
            return false;
        }
        // The working directory is what makes `.\data\` land beside the exe when the
        // shell starts us from somewhere else entirely.
        if let Some(dir) = exe.parent() {
            let dir_w = wide(dir.as_os_str());
            let _ = link.SetWorkingDirectory(PCWSTR(dir_w.as_ptr()));
        }
        let _ = link.SetDescription(w!("NiriWin scrollable window manager"));
        let Ok(file) = link.cast::<IPersistFile>() else {
            return false;
        };
        let path_w = wide(path.as_os_str());
        file.Save(PCWSTR(path_w.as_ptr()), true).is_ok()
    }
}

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Open a file the way a double-click would, falling back to Notepad.
///
/// `.log` and a fresh `.txt` dump often have no association at all on a clean machine,
/// and a second `ShellExecute` is far cheaper than the answer "the tray does nothing".
/// `ShellExecuteW` reports success as a value **above 32**; anything else is an error
/// code wearing an `HINSTANCE`.
pub fn open_with_shell(path: &Path) -> bool {
    let file = wide(path.as_os_str());
    let opened = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if opened.0 as usize > 32 {
        return true;
    }
    let fallback = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("notepad.exe"),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    fallback.0 as usize > 32
}

// ------------------------------------------------------------- the elevated restart

/// Called by the pump on every tick. Does nothing at all unless the menu asked for a
/// restart, and never returns if the restart succeeded.
///
/// **It writes nothing** (ticket 35). The strip is on disk already - the rescan tick put
/// it there a second ago at the latest - so the whole "write the handoff, then ask for
/// elevation, and delete it again if elevation is refused" order is gone with the thing
/// it ordered. A refused UAC prompt is now invisible for free: nothing was done to undo.
pub fn service(log: &mut log::Log) {
    if !RESTART.swap(false, Ordering::SeqCst) {
        return;
    }
    if !relaunch_elevated() {
        log.line("restart: elevated relaunch refused or failed; carrying on unchanged");
        return;
    }
    remove_icon();
    // The **fifth** exit path, and the one `clean_exit` does not cover: this one leaves
    // by `std::process::exit` without the cascade. The application-bar registration has
    // to come off here too, or the successor docks a second bar over the first one's
    // reservation and the work area shrinks twice (ticket 28).
    bar::deregister();
    // **No cascade.** The windows stay parked exactly as they are and become the
    // successor's business; unparking them here would scatter the strip we just
    // handed over (issue 11 §6). The watchdog will find the successor's mutex and
    // stand down rather than rescue.
    log.line("restart: elevated successor started; leaving without the cascade");
    std::process::exit(0);
}

fn relaunch_elevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let exe_w = wide(exe.as_os_str());
    let dir_w = wide(exe.parent().unwrap_or(Path::new(".")).as_os_str());
    // The environment is not touched: the elevated process is built by the shell from
    // the user's own environment, and `SystemRoot` must survive - without it hardware
    // D3D11 fails while DirectComposition falsely reports success (issue 06).
    // `SEE_MASK_NOASYNC` is mandatory here: the calling process exits immediately after.
    let mut info = SHELLEXECUTEINFOW {
        cbSize: core::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe_w.as_ptr()),
        lpDirectory: PCWSTR(dir_w.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }.is_ok()
}

/// The single-instance mutex, with the one wait an intentional restart needs.
///
/// The predecessor only lets go *after* `ShellExecuteEx` has returned, so a successor
/// that tried once and gave up would kill itself in the ordinary case. The wait is
/// taken only when a strip file is on the floor.
///
/// Since ticket 35 that file is written once a second rather than only at a restart, so
/// the wait is now taken on nearly every start. The outcome is unchanged and only later:
/// a user starting the program twice still fails, 1.5 s further on, because the running
/// predecessor never lets the mutex go.
pub fn acquire_instance(dir: &Path) -> Option<single_instance::InstanceGuard> {
    if !lifecycle::strip_present(dir) {
        return single_instance::acquire();
    }
    for _ in 0..HANDOVER_TRIES {
        if let Some(guard) = single_instance::acquire() {
            return Some(guard);
        }
        std::thread::sleep(std::time::Duration::from_millis(HANDOVER_STEP_MS));
    }
    None
}
