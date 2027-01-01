//! Lifecycle: the stateless rescue scan, the watchdog spawn, and the one hidden
//! window that turns a Windows session end into a clean exit.
//!
//! The rescue scan is the whole "no window ever lost" guarantee, and it is deliberately
//! **one function with three callers** (issue 11 §2): the manager at startup, the
//! manager on a clean exit, and the watchdog after the manager died however it died.
//! Idempotency is what makes that legal - run against a healthy desktop it finds
//! nothing - so no caller has to know why it ran, and the three never have to agree
//! on a protocol.
//!
//! Two things here are load-bearing and were paid for by measurement:
//!
//! * **Minimized windows are filtered by the iconic flag, never by coordinates.** They
//!   all lie outside the virtual desktop by construction; the coordinates are not even
//!   constant across DPI (issues 11 and 18). The rule lives in `model::rescue`.
//! * **The session end is a clean exit.** Applications save their own geometry when
//!   the session ends, so shutting down with windows parked poisons their configs and
//!   they open off-screen next time, without us and possibly forever (issue 11 §8).
//!   That is why an invisible top-level window exists at all: `WM_QUERYENDSESSION` is
//!   delivered to windows, and a thread message queue never sees it.
//!
//! **The persistent strip** lives here too, in full - write, read and delete (ticket
//! 35). It came out of the tray because it was never a tray concern: it is what the
//! program hands its own successor, and the three moments it turns on are the three
//! this module already owns. The word "intentional" is struck from it - the file is
//! written once a second from the rescan tick and erased on a clean exit, so **a file
//! on the floor means precisely "the previous process did not survive"**.

use crate::shell::win::rect_of;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, WINDOW_EX_STYLE, WINDOW_STYLE, WNDCLASSW,
    WM_CLIPBOARDUPDATE, WM_CLOSE, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENDSESSION, WM_POWERBROADCAST,
    WM_QUERYENDSESSION, WM_SETTINGCHANGE, WM_WTSSESSION_CHANGE, WS_EX_TOOLWINDOW,
};

use crate::model::events::MonitorDesc;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::PlacementBatch;
use crate::model::layout::{Layout, Seat};
use crate::model::rescue::{self, Candidate};
use crate::model::width::AssignedWidth;
use crate::shell::{bar, log, monitors, place, win};

/// The manager's invisible window. The watchdog finds it by this name to ask politely
/// for an exit before it stops asking (issue 11 §4).
pub const SESSION_WINDOW_CLASS: PCWSTR = w!("NiriWinSession");

/// A watchdog that dies while we live is a safety net that disappeared silently, and
/// a silently disappearing safety net is the whole reason this ticket exists. It is
/// respawned - but not forever, because a watchdog that cannot start at all would
/// otherwise become a spawn loop.
const RESPAWN_LIMIT: usize = 3;

/// The message that asked for a reality resync, or zero. The window procedure runs on
/// the pump's own thread but cannot reach the model from inside a `DispatchMessageW`,
/// so it leaves the reason here and the pump picks it up on its next rescan - the same
/// shape the tray's menu uses, and for the same reason.
///
/// One slot, not a queue: three notifications arriving together are one resync, and a
/// resync is idempotent anyway.
static RESYNC: AtomicU32 = AtomicU32::new(0);

/// Ask the pump to read the monitors again on its next pass (the Frame shell changed the
/// work areas it reserves).
pub fn request_resync() {
    RESYNC.store(u32::MAX, Ordering::Relaxed);
    crate::shell::overlay::wake();
}

/// Whether [`take_resync_request`] has one to take.
pub fn resync_asked() -> bool {
    RESYNC.load(Ordering::Relaxed) != 0
}

/// **Every environment change is a resync, never an exit** (spec, "Lifecycle, watchdog,
/// rescue"). What the pump should say in the log about why it is resyncing, and `None`
/// when nobody asked. Reading takes the request.
pub fn take_resync_request() -> Option<&'static str> {
    match RESYNC.swap(0, Ordering::Relaxed) {
        0 => None,
        WM_DISPLAYCHANGE => Some("display change"),
        WM_DPICHANGED => Some("scale change"),
        WM_SETTINGCHANGE => Some("work area change"),
        WM_POWERBROADCAST => Some("sleep/wake"),
        WM_WTSSESSION_CHANGE => Some("session change (RDP or user switch)"),
        _ => Some("environment change"),
    }
}

/// **The rescue scan.** Every top-level window that the selection predicate would take
/// into a column, is fully outside the virtual desktop, and is not minimized, is moved
/// back onto its monitor in a per-monitor cascade.
///
/// The predicate is what keeps us off applications that park their own windows: an
/// owned window, a tool window or a window without `WS_THICKFRAME` is never a candidate
/// (issue 11 §2), except one as large as its monitor - a dead-parked fullscreen window. The floating layer needs no special
/// case either - v0 never parks it, so it is never off the desktop, so it is never
/// touched.
///
/// Returns how many windows were moved.
pub fn rescue_scan(log: &mut log::Log) -> usize {
    // Explorer's taskbar and work area first, so the cascade lands on the desktop the user
    // is left with. A no-op unless a run (this one, or a dead one) took the taskbar.
    if crate::shell::taskbar::restore_if_left() {
        log.line("rescue: Explorer's taskbar, work area and TaskbandHWND restored");
    }
    let n = place::restore_layered();
    if n > 0 {
        log.line(&format!("rescue: {n} drag-translucent window(s) made opaque"));
    }
    rescue_scan_skipping(log, &HashSet::new())
}

/// The same scan, with a list of windows it must leave alone.
///
/// The **fourth** caller is the reality resync (ticket 36), and it is the only one that
/// has a model to protect: while the manager is alive its own dead-parked windows are
/// off the desktop *by design*, and rescuing them would undo the layout that was
/// recomputed a moment earlier. The other three callers run when there is no model left
/// - that is precisely why they pass nothing.
pub fn rescue_scan_skipping(log: &mut log::Log, skip: &HashSet<WindowId>) -> usize {
    let monitors: Vec<MonitorDesc> = monitors::enumerate()
        .iter()
        .map(|m| MonitorDesc {
            id: m.id,
            bounds: rect_of(m.bounds),
            work_area: rect_of(m.work_area),
            scale: m.dpi as f64 / 96.0,
            primary: m.primary,
            key: m.key.clone(),
        })
        .collect();

    let mut reader = win::Reader::new();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut names: HashMap<WindowId, String> = HashMap::new();
    for hwnd in win::top_level_windows() {
        let a = reader.read(hwnd);
        let Some(fb) = win::frame_bounds(hwnd) else {
            continue;
        };
        // No rule is consulted (CONTEXT.md): rescue runs when there is no rule set left.
        if skip.contains(&a.id) || !rescue::is_candidate(&a, rect_of(fb), &monitors) {
            continue;
        }
        names.insert(a.id, format!("{} {}", a.id, a.identity));
        candidates.push(Candidate {
            id: a.id,
            frame: rect_of(fb),
            minimized: win::is_minimized(hwnd),
            monitor: MonitorId(
                unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as usize as u64,
            ),
        });
    }

    let entries = rescue::plan(&candidates, &monitors);
    if entries.is_empty() {
        log.line(&format!(
            "rescue: {} candidate(s), none off the desktop",
            candidates.len()
        ));
        return 0;
    }
    for e in &entries {
        let (x, y) = e.target.position();
        log.line(&format!(
            "rescue  {} -> ({x},{y})",
            names.get(&e.id).cloned().unwrap_or_else(|| e.id.to_string())
        ));
    }
    let total = entries.len();
    // No waiting for confirmations, on any path: a rescue that waited for a stubborn
    // window would be an exit that never ends, and the user would reach for the task
    // manager - the safest road turned into the most dangerous one (issue 11 §1).
    let failed = place::apply_batch(&PlacementBatch::new(0, entries));
    for id in &failed {
        log.line(&format!(
            "rescue FAILED {}",
            names.get(id).cloned().unwrap_or_else(|| id.to_string())
        ));
    }
    total - failed.len()
}

/// The clean exit: unpark everything, monitor by monitor, floating layer untouched.
///
/// It is the rescue scan, because after the last placement the two are the same act -
/// and one act that is right by construction beats two that have to agree.
pub fn clean_exit(reason: &str) {
    let mut log = log::Log::open(&log::data_dir(), "manager");
    log.line(&format!("exit: clean ({reason})"));
    // **`ABM_REMOVE` before anything else.** A registration the shell still believes in
    // is a new kind of litter and the rescue scan below will not pick it up - rescue is
    // about windows. It goes first because it gives the work area back, and the cascade
    // that follows should lay windows out on the desktop the user is about to be left
    // with (ticket 28).
    // Our Shell_TrayWnd goes before the taskbar comes back: icons go to Explorer again.
    crate::shell::tray_host::stop();
    // Whom a habit muted or held back speaks and runs again.
    crate::shell::automation::release();
    // The Frame shell moved Windows' volume flyout off screen (ADR 0009 §11): back it goes.
    crate::shell::osd_hook::restore();
    if bar::deregister() {
        log.line("exit: application bar registration removed");
    }
    // **A file on the floor means the previous process did not survive**, so this exit
    // has to take its own file with it. It goes before the cascade, not after: the
    // cascade is the slow part, and a crash in the middle of it would leave a strip
    // describing a desktop that is already half unparked.
    erase_strip(&log::data_dir(), &mut log);
    crate::shell::picture::sweep(&[]);
    // In process: each window gets its own region back before the record sweep strips any.
    crate::shell::seam::release_all();
    let cut = crate::shell::seam::uncut_recorded();
    log.line(&format!("exit: {cut} seam cut(s) removed"));
    let n = rescue_scan(&mut log);
    log.line(&format!("exit: clean ({reason}); {n} window(s) brought back"));
}

/// Spawn the watchdog - the same exe with a flag - and keep an eye on it in turn.
///
/// The environment is inherited whole, which is not incidental: without `SystemRoot`
/// a spawned NiriWin gets no hardware D3D11 device while DirectComposition falsely
/// reports success (issue 06).
pub fn spawn_watchdog() {
    let pid = std::process::id();
    std::thread::spawn(move || {
        let mut log = log::Log::open(&log::data_dir(), "manager");
        for attempt in 0..=RESPAWN_LIMIT {
            let mut child = match spawn_one(pid) {
                Ok(c) => c,
                Err(e) => {
                    log.line(&format!("watchdog: spawn failed: {e}"));
                    return;
                }
            };
            log.line(&format!("watchdog: pid {} watching pid {pid}", child.id()));
            let _ = child.wait();
            if attempt == RESPAWN_LIMIT {
                log.line("watchdog: keeps exiting while we live; giving up on respawning");
                return;
            }
            log.line("watchdog: exited while we are alive; respawning");
        }
    });
}

fn spawn_one(pid: u32) -> std::io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(std::env::current_exe()?);
    cmd.arg("--watchdog").arg(pid.to_string());
    // The environment is inherited whole, so this normally changes nothing. It is here
    // for the case where it is not: a NiriWin started from Task Scheduler, from a
    // service, or through `CreateProcessAsUser` can arrive without `SystemRoot`, and a
    // child of that one would inherit the hole. Without it hardware D3D11 fails while
    // DirectComposition still reports success, so the loss is silent (issue 06).
    if let Some(root) = system_root() {
        cmd.env("SystemRoot", root);
    }
    cmd.spawn()
}

/// `SystemRoot` from the environment, or from the OS if the environment lost it.
fn system_root() -> Option<std::ffi::OsString> {
    if let Some(v) = std::env::var_os("SystemRoot") {
        return Some(v);
    }
    let mut buf = [0u16; 260];
    let n = unsafe { windows::Win32::System::SystemInformation::GetWindowsDirectoryW(Some(&mut buf)) };
    if n == 0 {
        return None;
    }
    Some(std::ffi::OsString::from(String::from_utf16_lossy(
        &buf[..n as usize],
    )))
}

/// The invisible top-level window that hears the session end. It is never shown, so
/// the selection predicate refuses it (not visible) and the hook's
/// `WINEVENT_SKIPOWNPROCESS` never reports it either.
pub fn install_session_window(log: &mut log::Log) {
    let created = unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None).map(|m| m.0).unwrap_or(std::ptr::null_mut()));
        let class = WNDCLASSW {
            lpfnWndProc: Some(wnd_proc),
            hInstance: instance,
            lpszClassName: SESSION_WINDOW_CLASS,
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            SESSION_WINDOW_CLASS,
            w!("NiriWin"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    };
    // RDP connect and disconnect and a fast user switch are the only environment
    // changes that do **not** broadcast: without this registration the strip would
    // simply never hear them (ticket 36).
    let sessions = match &created {
        Ok(hwnd) => unsafe { WTSRegisterSessionNotification(*hwnd, NOTIFY_FOR_THIS_SESSION) }.is_ok(),
        Err(_) => false,
    };
    log.line(&format!(
        "session window installed={} session notifications={sessions}",
        created.is_ok()
    ));
}

/// Session end and "please exit" both mean the same thing here, and both take the
/// same road out: unpark, then go. The process ends inside the handler on purpose -
/// returning to the message loop would let the pending 1 s rescan re-park everything
/// we just brought back, because `WM_QUIT` is the lowest-priority message there is.
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // The tray icon hangs on this window rather than one of its own (ticket 39); its
    // callback messages arrive here first and everything else falls through unchanged.
    if let Some(handled) = crate::shell::tray::on_message(hwnd, msg, w, l) {
        return handled;
    }
    match msg {
        // Before any application is told to save itself. We never object, and we never
        // take a shutdown block reason: blocking a shutdown over window layout would
        // be rude, and one batch fits inside the ~5 s budget many times over.
        WM_QUERYENDSESSION => {
            clean_exit("session end");
            LRESULT(1)
        }
        WM_ENDSESSION => {
            if w.0 != 0 {
                std::process::exit(0);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            clean_exit("close requested");
            std::process::exit(0);
        }
        // **The resync triggers.** Monitor plug and unplug and a scale change arrive as
        // `WM_DISPLAYCHANGE` / `WM_DPICHANGED`, a taskbar or work-area edit as
        // `WM_SETTINGCHANGE`, waking as `WM_POWERBROADCAST`, and RDP and a user switch
        // as `WM_WTSSESSION_CHANGE`. Not one of them is an exit: the request is left
        // for the pump, which resyncs and lets the model recompute everything.
        WM_CLIPBOARDUPDATE => {
            crate::shell::clipboard::updated();
            LRESULT(0)
        }
        WM_DISPLAYCHANGE
        | WM_DPICHANGED
        | WM_SETTINGCHANGE
        | WM_POWERBROADCAST
        | WM_WTSSESSION_CHANGE => {
            crate::shell::monitors::forget();
            RESYNC.store(msg, Ordering::Relaxed);
            DefWindowProcW(hwnd, msg, w, l)
        }
        _ if msg == crate::shell::rustauncher::up() => {
            crate::shell::rustauncher::look_again();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

// ----------------------------------------------------------------- the persistent strip

/// The file and the name it is written under before being moved into place.
const HANDOFF: &str = "handoff.txt";
const HANDOFF_TMP: &str = "handoff.tmp";

/// **The whole-file version gate.** A file that does not open with exactly
/// `niriwin-handoff <this> <uptime>` is ignored in full - no line of it is believed, and
/// adoption runs fresh from the desktop.
///
/// Raised to 3 by ticket 35: the seat grew a column index, an executable and a floating
/// form, and the header grew the tick count. Raising is safe by construction - an older
/// file simply fails the gate and the whole of it is ignored.
const HANDOFF_VERSION: u32 = 4;
const HANDOFF_HEADER: &str = "niriwin-handoff";

/// The layout, as the previous process left it: where every window belonged, how wide
/// its column was, and which column it shared with which. Nothing else survives, and
/// nothing else needs to - the windows themselves are still exactly where that process
/// left them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Handoff {
    pub seats: Vec<Seat>,
    /// Per (monitor, workspace): the scroll offset the workspace owns.
    pub offsets: Vec<(MonitorId, usize, f64)>,
    /// Which workspace each monitor was showing. Not observable: every window of a
    /// hidden workspace is dead-parked at the same coordinate as every other.
    pub active: Vec<(MonitorId, usize)>,
    /// Each monitor's EDID key when it has one: the handles above live until a sleep or a
    /// replug, the key for good (ADR 0004). Read back by [`remap_handoff`].
    pub keys: Vec<(MonitorId, String)>,
}

/// **Seats follow their monitor's key** (audit F-MON-6): a handle in the file that no
/// monitor has now, whose key a monitor of `now` carries, is that monitor under a new
/// handle. Handles still present are left as they are.
pub fn remap_handoff(mut h: Handoff, now: &[(MonitorId, Option<String>)]) -> Handoff {
    let to = |m: MonitorId| -> MonitorId {
        if now.iter().any(|(id, _)| *id == m) {
            return m;
        }
        h.keys
            .iter()
            .find(|(id, _)| *id == m)
            .and_then(|(_, k)| now.iter().find(|(_, nk)| nk.as_deref().is_some_and(|nk| crate::model::config::same_key(nk, k))))
            .map_or(m, |(id, _)| *id)
    };
    let seats = h.seats.iter().cloned().map(|mut s| { s.monitor = to(s.monitor); s }).collect();
    let offsets = h.offsets.iter().map(|&(m, w, x)| (to(m), w, x)).collect();
    let active = h.active.iter().map(|&(m, w)| (to(m), w)).collect();
    (h.seats, h.offsets, h.active) = (seats, offsets, active);
    h
}

/// The file, as text. One line per fact, so a human reading `.\data\` sees something
/// they can understand.
///
/// `uptime_ms` is the system's tick count at the moment of writing, and it is **the
/// honesty boundary, by construction rather than by promise**: the handles every seat
/// is written in terms of live exactly one boot. There is no freshness clock beside it -
/// restoring yesterday's strip is exactly what the user wants.
pub fn format_handoff(h: &Handoff, uptime_ms: u64) -> String {
    format!("{HANDOFF_HEADER} {HANDOFF_VERSION} {uptime_ms}\n{}", body(h))
}

/// Everything below the header. Split out because it is what the once-a-second write
/// compares itself against: the header carries a clock and would differ every tick.
fn body(h: &Handoff) -> String {
    let mut s = String::new();
    for (m, ws, off) in &h.offsets {
        s.push_str(&format!("offset {} {ws} {off}\n", m.0));
    }
    for (m, ws) in &h.active {
        s.push_str(&format!("active {} {ws}\n", m.0));
    }
    for (m, key) in &h.keys {
        // The key is last on the line and reaches the end of it: EDID names hold spaces.
        s.push_str(&format!("monitor {} {key}\n", m.0));
    }
    for seat in &h.seats {
        // The executable is last on the line and reaches the end of it: it is a full
        // path, and a full path may hold spaces.
        s.push_str(&format!(
            "seat {} {} {} {} {} {}{}\n",
            seat.window.0,
            seat.monitor.0,
            seat.workspace,
            seat.column,
            seat.entry_x,
            width_word(seat.width),
            seat.exe.as_deref().map(|e| format!(" {e}")).unwrap_or_default()
        ));
    }
    // A separate line kind, not a seat field: the seat line ends in a free-text path, and
    // a file from before the verb has no such line and still loads under the same version.
    for seat in h.seats.iter().filter(|s| s.fullscreen) {
        s.push_str(&format!("fullscreen {}\n", seat.window.0));
    }
    s
}

/// `float` is a width nobody assigned, which is what a floating window's seat carries:
/// it is written for the sake of its workspace and says nothing else.
fn width_word(w: Option<AssignedWidth>) -> String {
    use crate::model::width::WidthPreset::*;
    match w {
        None => "float".into(),
        Some(AssignedWidth::Preset(OneThird)) => "third".into(),
        Some(AssignedWidth::Preset(Half)) => "half".into(),
        Some(AssignedWidth::Preset(TwoThirds)) => "twothirds".into(),
        Some(AssignedWidth::Preset(Full)) => "full".into(),
        Some(AssignedWidth::Custom(px)) => format!("px:{px}"),
    }
}

fn parse_width(s: &str) -> Option<Option<AssignedWidth>> {
    use crate::model::width::WidthPreset::*;
    Some(match s {
        "float" => None,
        "third" => Some(AssignedWidth::Preset(OneThird)),
        "half" => Some(AssignedWidth::Preset(Half)),
        "twothirds" => Some(AssignedWidth::Preset(TwoThirds)),
        "full" => Some(AssignedWidth::Preset(Full)),
        _ => Some(AssignedWidth::Custom(s.strip_prefix("px:")?.parse().ok()?)),
    })
}

/// **The format is believed whole; reality is checked line by line** (CONTEXT.md). This
/// is the first half only: either the entire file is understood, or `None` is returned
/// and the caller adopts from the desktop as if there had been no file at all. One
/// malformed line anywhere is enough - a partially believed layout is worse than no
/// layout, because it is a layout nobody can explain.
///
/// A seat naming a monitor nobody has, or a window that died, or a handle Windows has
/// since handed to another program, is **not** a malformed line and does not reach this
/// function's judgement at all: it parses, the file stands, and the model drops it in
/// silence where the seat would have been consumed.
///
/// `uptime_ms` is the tick count *now*. Lower than the one in the header means the
/// machine has rebooted since the file was written, so every handle in it belongs to
/// somebody else's boot and the file is not read.
pub fn parse_handoff(text: &str, uptime_ms: u64) -> Option<Handoff> {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let header: Vec<&str> = lines.next()?.split_whitespace().collect();
    let [HANDOFF_HEADER, version, written_at] = header.as_slice() else {
        return None;
    };
    if version.parse::<u32>().ok()? != HANDOFF_VERSION {
        return None;
    }
    // **A reboot is not read.** The machine has been up for less time than had already
    // passed when the file was written, so every handle in it belongs to a boot that is
    // over - and the end of a Windows session was itself a clean exit, which is why
    // there should have been no file here at all.
    if uptime_ms < written_at.parse::<u64>().ok()? {
        return None;
    }
    let mut h = Handoff::default();
    let mut fullscreen = Vec::new();
    for line in lines {
        let f: Vec<&str> = line.split_whitespace().collect();
        match f.as_slice() {
            ["offset", m, ws, x] => h.offsets.push((
                MonitorId(m.parse().ok()?),
                ws.parse().ok()?,
                x.parse().ok()?,
            )),
            ["active", m, ws] => h.active.push((MonitorId(m.parse().ok()?), ws.parse().ok()?)),
            ["monitor", m, key @ ..] if !key.is_empty() => h.keys.push((MonitorId(m.parse().ok()?), key.join(" "))),
            ["seat", win, mon, ws, col, x, w, exe @ ..] => h.seats.push(Seat {
                window: WindowId(win.parse().ok()?),
                monitor: MonitorId(mon.parse().ok()?),
                workspace: ws.parse().ok()?,
                column: col.parse().ok()?,
                entry_x: x.parse().ok()?,
                width: parse_width(w)?,
                // ponytail: runs of whitespace inside a path collapse to one space, so
                // a program installed under a doubly-spaced directory name fails the
                // executable check and loses its seats. Quote the field if that ever
                // turns out to be a real directory.
                exe: (!exe.is_empty()).then(|| exe.join(" ")),
                fullscreen: false,
            }),
            ["fullscreen", win] => fullscreen.push(WindowId(win.parse().ok()?)),
            _ => return None,
        }
    }
    for s in &mut h.seats {
        s.fullscreen = fullscreen.contains(&s.window);
    }
    Some(h)
}

/// Read the strip, delete it, and seed the model with it. Called once, before the first
/// observation - a file read after adoption had already run would be a second authority
/// over the strip.
///
/// Deleted whatever it says, and that is what makes "there is a file" mean exactly "the
/// previous process did not survive": the read is a one-shot, and the live process
/// writes its own a second later anyway.
pub fn seed_strip(layout: &mut Layout, dir: &Path, log: &mut log::Log) {
    let path = dir.join(HANDOFF);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return;
    };
    let _ = std::fs::remove_file(&path);
    match parse_handoff(&text, uptime_ms()) {
        Some(h) => {
            log.line(&format!(
                "strip restored: {} seat(s), {} viewport offset(s)",
                h.seats.len(),
                h.offsets.len()
            ));
            let now: Vec<(MonitorId, Option<String>)> =
                crate::shell::monitors::enumerate().into_iter().map(|m| (m.id, m.key)).collect();
            let h = remap_handoff(h, &now);
            layout.seed_handoff(h.seats, h.offsets, h.active);
        }
        None => log.line("strip ignored whole (version, format, or a reboot since); adopting fresh"),
    }
}

/// **The once-a-second write**, from the rescan tick and from nowhere else. Silent: the
/// feature's voice is three log lines per process lifetime, and this is the first of
/// them - the moment the strip started being kept.
///
/// `last` is the body written last time. Comparing formatted text rather than model
/// state is deliberate: it is the only comparison that is exactly "would the file
/// change", and the file is the whole of what this feature is.
///
/// A failed write is silent and simply retried next second. There is nowhere honest to
/// complain to: the log lives in the very directory that would not take the file.
pub fn persist_strip(layout: &Layout, dir: &Path, last: &mut String, log: &mut log::Log) {
    let h = Handoff {
        seats: layout.seats(),
        offsets: layout.viewport_offsets(),
        active: layout.active_workspaces(),
        keys: layout.monitor_keys(),
    };
    let text = body(&h);
    if text == *last {
        return;
    }
    let tmp = dir.join(HANDOFF_TMP);
    if std::fs::write(&tmp, format_handoff(&h, uptime_ms())).is_err() {
        return;
    }
    // `rename` is `MoveFileExW(MOVEFILE_REPLACE_EXISTING)` on Windows: a successor
    // either sees the previous file or the whole new one, never a torn one - so "what
    // do we do with a half-written file" is not a question that exists.
    if std::fs::rename(&tmp, dir.join(HANDOFF)).is_err() {
        return;
    }
    if last.is_empty() {
        log.line("strip: kept on disk from here on, once a second");
    }
    *last = text;
}

/// Erased, because this exit was a clean one. Every other way out leaves the file
/// standing: a crash, a kill, and the intentional restart that hands the desktop over
/// without a cascade. The watchdog never touches it - it rescues windows and leaves the
/// layout to the successor.
fn erase_strip(dir: &Path, log: &mut log::Log) {
    if std::fs::remove_file(dir.join(HANDOFF)).is_ok() {
        log.line("strip erased: this exit was a clean one");
    }
}

/// Is there a strip on the floor? The single-instance wait asks, and only that.
pub fn strip_present(dir: &Path) -> bool {
    dir.join(HANDOFF).exists()
}

/// The system's tick count - milliseconds since the machine booted. Not a wall clock,
/// deliberately: what has to be compared is boots, and a wall clock cannot say which
/// boot a window handle belongs to.
fn uptime_ms() -> u64 {
    unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }
}
