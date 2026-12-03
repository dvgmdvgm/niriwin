//! The watchdog: the same exe, launched with `--watchdog <pid>`.
//!
//! It blocks on the parent's process handle - zero CPU, zero polling - and it does not
//! distinguish a clean exit from a crash from a kill, because it must not: the rescue
//! scan is idempotent, so there is nothing to tell apart and nothing to gain by trying
//! (issue 11 §3).
//!
//! The emergency chord lives here rather than in the manager, and that is the entire
//! reason it works: `RegisterHotKey` delivers to the message queue of the process that
//! registered it, so a chord registered by the manager is delivered into exactly the
//! queue that is wedged. Here it survives a hung message loop, a crash, and a keyboard
//! hook the OS silently removed for being slow (issue 02). Its honest meaning is
//! "kill the manager, then rescue" - anything gentler leaves a live manager fighting
//! the watchdog over placement (issue 11 §4).
//!
//! The watchdog creates no visible window and never blocks Windows from shutting down.

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, MsgWaitForMultipleObjects, PeekMessageW, PostMessageW, MSG, PM_REMOVE, QS_ALLINPUT,
    WM_CLOSE, WM_HOTKEY,
};

use crate::shell::{lifecycle, log, single_instance};

/// How long to wait after the parent died before looking around. Long enough for an
/// intentional restart to have taken the mutex, short enough that a user watching
/// their windows disappear does not conclude they are gone.
const GRACE_MS: u32 = 2000;

/// How long the manager gets to honour a polite request to exit before it stops being
/// a request.
const POLITE_MS: u32 = 2000;

/// How often to try the emergency chord again while something else still holds it.
const RETRY_MS: u32 = 2000;

/// The one registered hotkey in the whole program, and deliberately not a Win chord:
/// `RegisterHotKey` loses the Win race to the shell (issue 02). `Ctrl+Alt+Shift+Esc`
/// sits next to the task manager's chord in muscle memory, which is exactly where a
/// user reaching for this one is already headed.
const HOTKEY_ID: i32 = 1;
const HOTKEY_VK: u32 = 0x1B; // VK_ESCAPE

/// The standard right to wait on a handle. The `windows` crate types it per object
/// kind, so the process flavour of it is spelled out here rather than imported.
const SYNCHRONIZE: PROCESS_ACCESS_RIGHTS = PROCESS_ACCESS_RIGHTS(0x0010_0000);

pub fn run(parent_pid: u32, mut log: log::Log) {
    let parent = unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | SYNCHRONIZE,
            false,
            parent_pid,
        )
    };
    let Ok(parent) = parent else {
        log.line(&format!(
            "watchdog: cannot open pid {parent_pid}; nothing to watch, exiting"
        ));
        return;
    };

    // Force the thread's message queue into existence before anything is posted to it.
    drain_messages();
    let mut hotkey = register_hotkey();
    log.line(&format!(
        "watchdog: watching pid {parent_pid}, emergency chord Ctrl+Alt+Shift+Esc registered={hotkey}"
    ));

    // Block on the handle and on the message queue at once. The queue exists only for
    // WM_HOTKEY; there is no window here to receive anything else.
    //
    // While the chord is *not* ours the wait is given a timeout and the registration is
    // retried. Measured on a restart: the outgoing watchdog still holds the hotkey for
    // its two-second grace, so the successor's very first attempt fails - and without
    // the retry the emergency chord would be quietly gone for the rest of the session,
    // which is the exact class of silent failure this ticket exists to prevent.
    loop {
        let timeout = if hotkey { u32::MAX } else { RETRY_MS };
        let r = unsafe { MsgWaitForMultipleObjects(Some(&[parent]), false, timeout, QS_ALLINPUT) };
        if r == WAIT_OBJECT_0 {
            log.line("watchdog: parent gone");
            break;
        }
        if r == WAIT_TIMEOUT {
            hotkey = register_hotkey();
            if hotkey {
                log.line("watchdog: emergency chord registered on retry");
            }
            continue;
        }
        if r.0 != WAIT_OBJECT_0.0 + 1 {
            log.line(&format!("watchdog: wait failed ({}), rescuing anyway", r.0));
            break;
        }
        if drain_messages() {
            emergency(parent, &mut log);
            break;
        }
    }

    // Two seconds, then the mutex. A successor holding it means this death was an
    // intentional restart and the layout is already someone else's business - and the
    // check is what makes an explicit "I am leaving on purpose" flag unnecessary, a
    // flag that would not survive the crash it is needed for (issue 11 §5).
    //
    // A plain sleep, and it has to be: waiting on the parent's handle would return the
    // instant it was signalled - which it already is - and the grace would silently be
    // no grace at all. (Measured: the first run rescued 44 ms after the kill.)
    std::thread::sleep(std::time::Duration::from_millis(GRACE_MS as u64));
    if single_instance::taken() {
        log.line("watchdog: a successor holds the single-instance mutex; exiting silently");
        unsafe {
            let _ = CloseHandle(parent);
        }
        return;
    }

    let cut = crate::shell::seam::uncut_recorded();
    log.line(&format!("watchdog: {cut} seam cut(s) removed"));
    let n = lifecycle::rescue_scan(&mut log);
    log.line(&format!("watchdog: rescue done, {n} window(s) brought back"));
    unsafe {
        let _ = CloseHandle(parent);
    }
}

fn register_hotkey() -> bool {
    unsafe {
        RegisterHotKey(
            None,
            HOTKEY_ID,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            HOTKEY_VK,
        )
    }
    .is_ok()
}

/// `true` when the emergency chord was pressed.
fn drain_messages() -> bool {
    let mut fired = false;
    let mut msg = MSG::default();
    while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
        if msg.message == WM_HOTKEY {
            fired = true;
        }
    }
    fired
}

/// Ask, wait, then stop asking. The polite half matters: a manager that is merely
/// unresponsive to the *user* may still be able to unpark its own windows, and its
/// clean exit is tidier than our scan.
fn emergency(parent: HANDLE, log: &mut log::Log) {
    log.line("watchdog: emergency chord - asking the manager to exit");
    if let Ok(hwnd) = unsafe { FindWindowW(lifecycle::SESSION_WINDOW_CLASS, None) } {
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, Default::default(), Default::default()) };
    }
    if unsafe { WaitForSingleObject(parent, POLITE_MS) } == WAIT_OBJECT_0 {
        log.line("watchdog: the manager exited on request");
        return;
    }
    log.line("watchdog: the manager did not exit; terminating it");
    unsafe {
        let _ = TerminateProcess(parent, 1);
    }
}
