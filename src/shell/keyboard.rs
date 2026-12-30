//! The one low-level keyboard hook, and everything issue `02` measured about it.
//!
//! Five things here are load-bearing. None of them may be simplified away:
//!
//! * **One mechanism, `WH_KEYBOARD_LL`.** `RegisterHotKey` gives no key-up, reserves
//!   Win for the OS, and loses the registration race to the shell - three independent
//!   disqualifications. Both mature projects whose source was read (GlazeWM, whkd via
//!   `win-hotkeys`) arrived at the same answer.
//! * **A dedicated thread with its own message loop.** The hook is called by *sending a
//!   message* to the installing thread, so that thread must pump; and it must be a
//!   thread that never does placement work, because a callback slower than
//!   `LowLevelHooksTimeout` (~300 ms by default, 1000 ms ceiling) gets the hook removed
//!   silently. The callback matches a precomputed table, pushes, wakes the main thread
//!   and returns - it never waits for an answer. `win-hotkeys` does a blocking 250 ms
//!   round trip inside its callback; that is the mine we are stepping around.
//! * **A reinstall guard.** "There is no way for the application to know whether the
//!   hook is removed" [MS]. So the hook is torn down and put back on a timer,
//!   unconditionally, forever.
//! * **The masking key.** A swallowed `Win+<key>` still leaves the system seeing a Win
//!   keydown and keyup with nothing in between, and that opens the Start menu; the same
//!   pair on Alt opens the foreground window's menu bar, which is why the masking
//!   widened to Win-or-Alt the day the default table did. An unassigned key code
//!   injected in the middle stops both. GlazeWM has no masking and has exactly that
//!   bug (#1215).
//! * **`GetKeyState`, never `GetAsyncKeyState`.** The asynchronous state is documented
//!   as unreadable from inside this callback - it has not been updated yet.
//!
//! Deafness is a fact, not a bug: with the foreground on an elevated window (while we
//! are not), on the lock screen, under UAC or on the Secure Desktop, nothing arrives
//! here at all. UIPI, a different desktop, or both. There is no workaround inside our
//! contract, and the rescan absorbs whatever the layout missed meanwhile.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
    VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, KillTimer, SetTimer,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT,
    LLKHF_ALTDOWN, LLKHF_INJECTED, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN,
    WM_SYSKEYUP, WM_TIMER,
};

use crate::model::events::Chord;
use crate::model::input::{self as vk, Bindings, Gate, ALT, CTRL, DEFAULT_MASK_VK, SHIFT, WIN};
use crate::shell::{log, overlay};
use windows::Win32::System::SystemInformation::GetTickCount64;

/// How often the hook is torn down and put back. The OS removes a slow hook without
/// telling anyone, so the guard cannot check - it can only redo. Two seconds is the
/// longest the user should ever be deaf; the pair of calls costs nothing.
const GUARD_MS: u32 = 2000;

/// Dropping this file into `.\data\` makes the hook thread unhook itself once, which is
/// how "the OS removed it silently" is reproduced without an OS that will do it on cue.
/// The guard puts it back on its next tick.
const UNHOOK_SENTINEL: &str = "unhook-test";

/// The table, copied here so the callback never asks the model anything.
///
/// **Replaceable, and it has to be** (ticket 41). It was a `OnceLock` while the config
/// was read once at startup; the configurator rebinds an action mid-session, and the
/// model's own table is not the one this callback matches against - the hook thread was
/// handed a clone precisely so that it asks nobody anything. A write-once cell would have
/// closed the rebinding checkbox on visibility rather than on effect: the row would move
/// in the model, the chord on the keyboard would not.
///
/// ponytail: an `RwLock` in a hook callback, on the same argument as [`QUEUE`] below. The
/// only writer takes it to drop one `Bindings` and store another, a few hundred
/// nanoseconds against a ~300 ms budget, and it writes when a person types in a settings
/// window rather than per keystroke on the desktop.
static BINDINGS: RwLock<Option<Bindings>> = RwLock::new(None);

/// Swallowed chords waiting for the main thread.
///
/// ponytail: a mutex in a hook callback. The only other holder takes it to `mem::take`
/// a `Vec` and drops it, so the critical section is nanoseconds against a ~300 ms
/// budget. A lock-free queue goes in if a callback is ever actually seen to stall.
static QUEUE: Mutex<Vec<Chord>> = Mutex::new(Vec::new());

/// The thread running the event loop, to be woken when something lands in the queue.

/// **Whether the foreground window's rule hands it every chord we own** -
/// `inhibit-binds`, the declared escape hatch for the Alt convention (ticket 22). The
/// default table eats `Alt+Left` and `Alt+Right`, and one line of config is how a program
/// with its own rich shortcuts gets the whole keyboard back.
///
/// Kept apart from [`OURS_FOREGROUND`] on purpose although both mean "not ours": that one
/// is a fact of our own window, told by its own procedure, and this one is a policy the
/// user wrote about somebody else's, re-evaluated on every observation like every other
/// predicate property.
static FOREGROUND_INHIBITS: AtomicBool = AtomicBool::new(false);

/// **Whether a window of ours holds the foreground.** A chord typed into the
/// configurator's own field belongs to the field, and `inhibit-binds` cannot say so: it
/// matches on an *observed* window's class and executable, and windows of this process
/// are never observed (`win::collect` skips them, the WinEvent hooks carry
/// `WINEVENT_SKIPOWNPROCESS`, and both must stay that way - `GetWindowTextW` on one's
/// own window blocks, at a measured 2.1 s per rescan against 40 ms).
///
/// So the window says so itself, from its own procedure, and this callback reads one
/// atomic. **There is no foreground poll**: asking who holds the foreground on a timer
/// would be a second authority over a fact the window already knows first-hand.
static OURS_FOREGROUND: AtomicBool = AtomicBool::new(false);

/// **Win tapped alone opens the Frame shell's launcher** (ADR 0009): on only while the frame
/// is the shell and its `win-opens-launcher` is on; the tap itself is `model::win_tap`.
static WIN_TAP_ON: AtomicBool = AtomicBool::new(false);
static WIN_TAP: Mutex<crate::model::win_tap::WinTap> = Mutex::new(crate::model::win_tap::WinTap::new());
static WIN_TAPPED: AtomicBool = AtomicBool::new(false);

pub fn set_win_tap(on: bool) {
    WIN_TAP_ON.store(on, Ordering::Relaxed);
}

/// Whether Win was tapped since the pump last asked.
pub fn take_win_tap() -> bool {
    WIN_TAPPED.swap(false, Ordering::Relaxed)
}

/// A mouse button went down: a Win held now is Win+click, not a tap.
pub fn win_tap_cancel() {
    if let Ok(mut t) = WIN_TAP.try_lock() {
        t.other();
    }
}

fn win_tap(vk_code: u32, down: bool) {
    if !WIN_TAP_ON.load(Ordering::Relaxed) {
        return;
    }
    let Ok(mut t) = WIN_TAP.try_lock() else { return };
    let now = unsafe { GetTickCount64() };
    let is_win = vk_code == vk::VK_LWIN || vk_code == vk::VK_RWIN;
    if is_win && down {
        let others = HELD.load(Ordering::Relaxed) & !WIN != 0;
        t.win_down(now, others);
    } else if is_win && !down {
        if t.win_up(now) {
            drop(t);
            // The release would open Start: a masking key between the press and it.
            mask();
            WIN_TAPPED.store(true, Ordering::Relaxed);
            overlay::wake();
        }
    } else if down {
        t.other();
    }
}

/// **The next chord belongs to the configurator, whatever it is** (ticket 44).
///
/// The same family of mechanism as [`OURS_FOREGROUND`] and deliberately so - the spec says
/// one mechanism serves both - but it is the *inverse* of it, and that inversion is the
/// whole feature. While the configurator holds the foreground the flag above makes this
/// callback pass everything through, and an ordinary key then reaches our window as
/// `WM_KEYDOWN`. A chord carrying `Win` does not: the shell takes it and our window never
/// hears a thing. So recording a chord cannot live in a window procedure. It lives here,
/// above the deafness rule, which is also what makes the program's own chords recordable
/// instead of being run.
///
/// It disarms itself on the first chord. One press, one recording - a flag a person had to
/// lower by hand would be a keyboard that stayed swallowed.
static RECORDING: AtomicBool = AtomicBool::new(false);

/// The chord that was recorded, waiting for the thread that pumps. A slot and not a queue:
/// [`RECORDING`] lets exactly one through.
static RECORDED: Mutex<Option<Chord>> = Mutex::new(None);

/// **"Press a key" for `keyboard.mask-vk`** (`look/24`): the same family of mechanism as
/// [`RECORDING`]/[`RECORDED`], armed by the configurator and disarmed by the first key this
/// callback sees. It is deliberately *not* [`RECORDING`]: a chord is filtered to "not a bare
/// modifier" and matched against the table before it is kept, and neither filter belongs to
/// a masking key, which exists to be an unassigned, harmless code - a bare modifier is a
/// legal answer here where it is not a legal chord.
static MASK_CAPTURE: AtomicBool = AtomicBool::new(false);

/// The raw virtual-key code captured, waiting for the thread that pumps. A slot for the
/// same reason [`RECORDED`] is one: [`MASK_CAPTURE`] lets exactly one through.
static CAPTURED_MASK_VK: Mutex<Option<u32>> = Mutex::new(None);

/// **Arm the capture.** Called from the configurator's own window procedure, exactly where
/// [`record_next_chord`] is - one control armed by one click, on the thread that owns the
/// window that asked.
pub fn capture_next_mask_vk() {
    MASK_CAPTURE.store(true, Ordering::Relaxed);
}

/// The captured code, taken. `None` until a key is pressed, and `None` again afterwards.
pub fn captured_mask_vk() -> Option<u32> {
    match CAPTURED_MASK_VK.lock() {
        Ok(mut slot) => slot.take(),
        Err(e) => e.into_inner().take(),
    }
}

/// Whether an overview session is up. The one chord that is not in the table: a flat
/// table matches whole chords, so a row for `Esc` would swallow `Esc` globally and
/// always (ticket 37). Gated on the session instead, and the session is the model's
/// answer - this flag is only its copy, for a callback that may ask nothing (ticket 38).
static OVERVIEW_OPEN: AtomicBool = AtomicBool::new(false);
/// A content drag is open, as the pump last read it from the model: `Esc` is reported.
static CONTENT_DRAG: AtomicBool = AtomicBool::new(false);

/// **KeyTip mode's keys**, or zero while it is down (`.scratch/keytips/spec.md` R5). The
/// mode is the pump's; this is only its copy, raised and lowered from there.
static KEYTIPS: AtomicU64 = AtomicU64::new(0);

/// A mouse button went down, or a key that is not the mode's, while KeyTip mode was up -
/// the hooks' word for the pump, which ends the mode (Q6, Q10).
static KEYTIPS_END: AtomicBool = AtomicBool::new(false);

/// Told by the pump whenever the mode goes up or down.
pub fn set_keytips(keys: u64) {
    KEYTIPS.store(keys, Ordering::Relaxed);
}

/// Called from the mouse hook on every real button press, and from this callback on a key
/// the mode does not keep. Rings only while the mode is up.
pub fn end_keytips() {
    if KEYTIPS.load(Ordering::Relaxed) != 0 && !KEYTIPS_END.swap(true, Ordering::Relaxed) {
        overlay::wake();
    }
}

/// Whether the mode was told to end since the last call.
pub fn keytips_ended() -> bool {
    KEYTIPS_END.swap(false, Ordering::Relaxed)
}

/// **When the person last asked to leave the foreground window** - Alt+Tab, Alt+Esc,
/// Ctrl+Esc, the Win key, a click outside the foreground window (the mouse hook's), or a
/// chord of ours. `hold-focus` lets a foreground change through only shortly after one of
/// these ([`crate::model::predicate::takes_focus_back`]). `0` is never; the clock is
/// `GetTickCount64`, the pump's own.
static LAST_SWITCH_MS: AtomicU64 = AtomicU64::new(0);

/// Stamp a switch the person asked for, now. Called from both hook callbacks.
pub fn note_switch() {
    LAST_SWITCH_MS.store(unsafe { GetTickCount64() }, Ordering::Relaxed);
}

/// How long ago the last switch was, or `None` when there never was one.
pub fn since_switch(now_ms: u64) -> Option<u64> {
    match LAST_SWITCH_MS.load(Ordering::Relaxed) {
        0 => None,
        at => Some(now_ms.saturating_sub(at)),
    }
}

/// The keys that ask Windows for another window: Win on either edge (Start opens on the
/// release), Alt+Tab, Alt+Esc and Ctrl+Esc. Injected keys are nobody's request.
fn asks_to_switch(k: &KBDLLHOOKSTRUCT, msg: u32) -> bool {
    if k.flags.0 & LLKHF_INJECTED.0 != 0 {
        return false;
    }
    let vk = k.vkCode;
    let alt = k.flags.0 & LLKHF_ALTDOWN.0 != 0;
    let pressed = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
    let released = msg == WM_KEYUP || msg == WM_SYSKEYUP;
    (vk == VK_LWIN.0 as u32 || vk == VK_RWIN.0 as u32) && (pressed || released)
        || pressed && vk == VK_TAB.0 as u32 && alt
        || pressed && vk == VK_ESCAPE.0 as u32 && (alt || down(VK_CONTROL))
}

/// Install the hook on its own thread. Call once, from the thread that pumps.
pub fn start(bindings: Bindings, dir: PathBuf) {
    overlay::note_main_thread();
    set_bindings(bindings);
    std::thread::spawn(move || hook_thread(dir));
}

/// **The table, replaced whole** - at startup by [`start`], and again by the pump every
/// time the configurator rebinds something (ticket 41).
///
/// Whole and never merged, for the reason the model replaces its rule set whole: the
/// caller holds the one authoritative table, and a second merge rule here would be a
/// second author of what a chord means.
pub fn set_bindings(bindings: Bindings) {
    match BINDINGS.write() {
        Ok(mut slot) => *slot = Some(bindings),
        Err(e) => *e.into_inner() = Some(bindings),
    }
}

/// Whether a window of ours holds the foreground, for the **mouse** hook to read.
///
/// The same fact, one device over: while the configurator has the foreground a `Mod`+click
/// inside its own window must not reach the model either, and the flag it already keeps is
/// the whole of the answer (ticket 40's twin defect, closed by ticket 41).
pub fn ours_foreground() -> bool {
    OURS_FOREGROUND.load(Ordering::Relaxed)
}

/// **The facts that silence the chord sheet**, read off the flags the hook's gate keeps.
pub fn silence() -> crate::model::chord_sheet::Silence {
    crate::model::chord_sheet::Silence {
        overview: OVERVIEW_OPEN.load(Ordering::Relaxed),
        keytips: KEYTIPS.load(Ordering::Relaxed) != 0,
        inhibits: FOREGROUND_INHIBITS.load(Ordering::Relaxed),
        ours: ours_foreground(),
    }
}

/// Everything swallowed since the last call. The main thread stamps the events with its
/// own clock - the model's time is a payload and has exactly one source.
pub fn drain() -> Vec<Chord> {
    match QUEUE.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => Vec::new(),
    }
}

/// Told by the pump on every foreground change; read by the callback.
pub fn set_foreground_inhibits(inhibits: bool) {
    FOREGROUND_INHIBITS.store(inhibits, Ordering::Relaxed);
}

/// Told by our own window's procedure when it takes and loses the foreground. It must
/// be told on **every** way out - deactivation, close and destroy alike - because a flag
/// left standing would make the program deaf to its own chords for the rest of the
/// session and nothing would ever notice (ticket 40).
pub fn set_ours_foreground(ours: bool) {
    OURS_FOREGROUND.store(ours, Ordering::Relaxed);
}

/// Told by the pump when overview is raised and lowered (ticket 38).
pub fn set_overview_open(open: bool) {
    OVERVIEW_OPEN.store(open, Ordering::Relaxed);
}

/// Whether overview is up, for the mouse hook.
pub fn overview_open() -> bool {
    OVERVIEW_OPEN.load(Ordering::Relaxed)
}

/// Told by the pump after every event: whether the model has a content drag open.
/// **A key overview's own window received**: the foreground is overview's while it is up,
/// so a bare overview key the hook let through (removed by Windows, or a stale modifier
/// read) lands there, and is queued as if the hook had swallowed it.
///
/// **A bound chord too**, not only the bare keys: the hook lets a chord through whenever a
/// rule above the table says so (`inhibit-binds` of the window overview took the foreground
/// from still stands, the guard's reinstall gap), and with overview up the key then arrives
/// here and nowhere else. Never twice: what the hook queued it also swallowed.
pub fn overview_key(vk: u32) -> bool {
    if !OVERVIEW_OPEN.load(Ordering::Relaxed) || is_modifier(vk) {
        return false;
    }
    let chord = Chord { vk, modifiers: modifiers_now() };
    let bound = match BINDINGS.read() {
        Ok(t) => t.as_ref().is_some_and(|b| vk::overview_takes(b, chord)),
        Err(e) => e.into_inner().as_ref().is_some_and(|b| vk::overview_takes(b, chord)),
    };
    if bound {
        queue(chord);
    }
    bound
}

pub fn set_content_drag(open: bool) {
    CONTENT_DRAG.store(open, Ordering::Relaxed);
}

/// **Arm the recorder** - the next chord goes to the configurator instead of to the
/// layout, to the shell, or to whatever else would have had it.
///
/// Called by the pump when the Bindings panel's Record asks for it
/// (`configurator::Act::RecordChord`, `configurator-port/09`); the chord comes back through
/// [`recorded`] and the pump hands it to the model.
pub fn record_next_chord() {
    RECORDING.store(true, Ordering::Relaxed);
}

/// **Disarm the recorder and the mask capture** unanswered - the configurator closed while
/// one waited (`configurator::Act::Disarm`, `configurator-port/12`). Without it the next
/// key pressed anywhere, in any program, would still be taken.
pub fn disarm() {
    RECORDING.store(false, Ordering::Relaxed);
    MASK_CAPTURE.store(false, Ordering::Relaxed);
}

/// The recorded chord, taken. `None` until one is pressed, and `None` again afterwards.
pub fn recorded() -> Option<Chord> {
    match RECORDED.lock() {
        Ok(mut slot) => slot.take(),
        Err(e) => e.into_inner().take(),
    }
}

/// **Diagnostics for "binds die inside overview"** (the owner's report, 2026-12-05: after a
/// while Win+A inside overview opens Windows' Quick Settings instead of closing it). Keys
/// the callback saw while overview was up, and the ones it let through with the state that
/// decided it. Written by the callback without waiting, logged by this thread on its tick.
static OVERVIEW_SEEN: AtomicU32 = AtomicU32::new(0);

/// `(vk, modifiers, LLKHF flags, ours_foreground, inhibits)` of each key let through.
static OVERVIEW_PASSED: Mutex<Vec<[u32; 5]>> = Mutex::new(Vec::new());

fn note_overview_pass(k: &KBDLLHOOKSTRUCT) {
    // try_lock: the callback never waits; a lost note costs nothing.
    if let Ok(mut v) = OVERVIEW_PASSED.try_lock() {
        if v.len() < 64 {
            v.push([
                k.vkCode,
                modifiers_now(),
                k.flags.0,
                OURS_FOREGROUND.load(Ordering::Relaxed) as u32,
                FOREGROUND_INHIBITS.load(Ordering::Relaxed) as u32,
            ]);
        }
    }
}

/// One line per tick while overview is up: how many keys reached the hook, and why each
/// let-through one was not ours. Silence while keys are pressed means the hook was not called.
fn log_overview(log: &mut log::Log) {
    let seen = OVERVIEW_SEEN.swap(0, Ordering::Relaxed);
    let passed = match OVERVIEW_PASSED.lock() {
        Ok(mut v) => std::mem::take(&mut *v),
        Err(e) => std::mem::take(&mut *e.into_inner()),
    };
    if seen == 0 && passed.is_empty() {
        if OVERVIEW_OPEN.load(Ordering::Relaxed) {
            log.line("overview: no key reached the hook this tick");
        }
        return;
    }
    log.line(&format!("overview: {seen} key(s) reached the hook, {} let through", passed.len()));
    for [vk, mods, flags, ours, inhibits] in passed {
        log.line(&format!(
            "overview let through vk=0x{vk:02X} mods={mods} injected={} ours_fg={ours} inhibits={inhibits}",
            flags & LLKHF_INJECTED.0 != 0
        ));
    }
}

/// The hook's own thread: install, pump, and reinstall forever.
fn hook_thread(dir: PathBuf) {
    crate::shell::swift_thread();
    let mut log = log::Log::open(&dir, "keyboard");
    let mut hook = install();
    log.line(&format!("keyboard hook installed ok={}", hook.is_some()));

    let timer = unsafe { SetTimer(None, 1, GUARD_MS, None) };
    let sentinel = dir.join(UNHOOK_SENTINEL);
    let mut msg = MSG::default();
    loop {
        let got = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if got.0 <= 0 {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        if msg.message != WM_TIMER {
            continue;
        }
        log_overview(&mut log);
        // The simulated silent removal: unhook and leave it off for one tick, so the
        // log shows the gap and the next tick shows the repair.
        if sentinel.exists() {
            let _ = std::fs::remove_file(&sentinel);
            uninstall(hook.take());
            log.line("keyboard hook removed (simulated); the guard reinstalls it next tick");
            continue;
        }
        // The guard cannot ask whether the hook is still there, so it does not ask.
        uninstall(hook.take());
        hook = install();
        if hook.is_none() {
            log.line("keyboard hook reinstall FAILED");
        }
    }

    unsafe {
        let _ = KillTimer(None, timer);
    }
    uninstall(hook);
}

fn install() -> Option<HHOOK> {
    // No DLL: a low-level hook is not injected into other processes, it is called in
    // its original context, so the module handle carries no meaning.
    unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), None, 0) }.ok()
}

fn uninstall(hook: Option<HHOOK>) {
    if let Some(h) = hook {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

/// The callback. Read, match, decide, queue, return - nothing else, ever.
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        if let Some(k) = (lparam.0 as *const KBDLLHOOKSTRUCT).as_ref() {
            let msg = wparam.0 as u32;
            if asks_to_switch(k, msg) {
                note_switch();
            }
            let down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
            if k.flags.0 & LLKHF_INJECTED.0 == 0 {
                win_tap(k.vkCode, down);
            }
            if is_modifier(k.vkCode) && k.flags.0 & LLKHF_INJECTED.0 == 0 {
                if !down {
                    // Decided here, from the flags as they stand, never waiting for the pump:
                    // neither the sheet's release nor the one after a mouse gesture may open
                    // Start or the menu bar.
                    if vk::release_needs_mask(
                        k.vkCode,
                        SHEET_SHOWN.load(Ordering::Relaxed),
                        POINTER_TOOK.load(Ordering::Relaxed),
                    ) {
                        mask();
                    }
                }
                note_held(k.vkCode, down);
                if !down {
                    crate::shell::mouse::mod_released(HELD.load(Ordering::Relaxed));
                }
                if HELD.load(Ordering::Relaxed) == 0 {
                    // Full release: "shown since the last press" starts over.
                    SHEET_SHOWN.store(false, Ordering::Relaxed);
                    POINTER_TOOK.store(false, Ordering::Relaxed);
                }
            } else if down && k.flags.0 & LLKHF_INJECTED.0 == 0 {
                // Any real key, bound or not, swallowed or not (Win+R): the chord sheet hides.
                // The hook clears the flag itself, so a release right behind the key is not masked.
                SHEET_SHOWN.store(false, Ordering::Relaxed);
                KEY_PRESSED.store(true, Ordering::Relaxed);
                overlay::wake();
            }
            let watched = down && OVERVIEW_OPEN.load(Ordering::Relaxed) && !is_modifier(k.vkCode);
            if watched {
                OVERVIEW_SEEN.fetch_add(1, Ordering::Relaxed);
            }
            if (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN) && ours(k).is_some() {
                // A chord of ours may move the foreground, and `hold-focus` lets it.
                note_switch();
                return LRESULT(1);
            }
            if watched {
                note_overview_pass(k);
            }
        }
    }
    // The hook handle argument is ignored by the OS, which is why nothing has to be
    // shared with this callback.
    CallNextHookEx(None, code, wparam, lparam)
}

/// **Prefilter, load the flags, ask once, carry out the answer.** `Some(())` means
/// "swallowed"; the queueing and the masking have already happened by then.
///
/// No policy lives here any more (ticket `arch-02`): the five ordered rules are rows of
/// [`Bindings::lookup`], where a test can drive them. Two things stay, and neither is a
/// policy:
///
/// * **The prefilter.** Synthetic input and a lone modifier are not a chord at all, and a
///   chord that does not exist cannot be gated.
/// * **Deafness.** It is a fact about a window of *ours*, told first-hand by that window's
///   own procedure, and the model must no more learn it than the pointer's verdict does -
///   which is why the mouse hook keeps its twin in exactly the same place.
unsafe fn ours(k: &KBDLLHOOKSTRUCT) -> Option<()> {
    // The three lines that decide whether this is a chord at all stand above every policy
    // below, because none of them is a policy: synthetic input is never reacted to - which
    // covers our own masking key, since every one of those is injected, and it is what
    // `win-hotkeys` learned the hard way - and a modifier pressed on its own is not a
    // chord, which is also what keeps a lone Win press from ever being masked.
    if k.flags.0 & LLKHF_INJECTED.0 != 0 {
        return None;
    }
    // **The mask-vk capture, above every policy below and above the modifier filter that
    // follows** (`spec.md` §5: "the capture reads raw hook input before masking, where
    // chord recording already sits"). `k.vkCode` is the code exactly as the driver reported
    // it - nothing here has decided yet whether it is a chord, a modifier, or bound to
    // anything - which is the whole point: a masking key is chosen for being unassigned to
    // any of that.
    if MASK_CAPTURE.swap(false, Ordering::Relaxed) {
        match CAPTURED_MASK_VK.lock() {
            Ok(mut slot) => *slot = Some(k.vkCode),
            Err(e) => *e.into_inner() = Some(k.vkCode),
        }
        overlay::wake();
        return Some(());
    }
    if is_modifier(k.vkCode) {
        return None;
    }
    let chord = Chord {
        vk: k.vkCode,
        modifiers: modifiers_now(),
    };
    let gate = Gate {
        recording: RECORDING.load(Ordering::Relaxed),
        overview_open: OVERVIEW_OPEN.load(Ordering::Relaxed),
        inhibits: FOREGROUND_INHIBITS.load(Ordering::Relaxed),
        keytips: KEYTIPS.load(Ordering::Relaxed),
        content_drag: CONTENT_DRAG.load(Ordering::Relaxed),
    };
    // **The lock is held for the one call and for nothing else.** `send_mask` below
    // injects input, and injected input comes back through this very callback - so a guard
    // still standing across it would be a shared lock taken twice on one thread, which SRW
    // locks do not survive. The verdict and the masking key are two `Copy` values; taking
    // them out is the whole of what the table is for here. A poisoned lock is read anyway:
    // the alternative is a program that has gone deaf and cannot say why.
    let (verdict, mask_vk) = {
        let table = match BINDINGS.read() {
            Ok(t) => t,
            Err(e) => e.into_inner(),
        };
        let bindings = table.as_ref()?;
        (bindings.lookup(chord, gate), bindings.mask_vk)
    };
    // **The recorder, above the deafness rule below** (ticket 44). It has to be: the
    // configurator holds the foreground while it is armed, so deafness would hand the
    // chord straight on, and a chord carrying `Win` would then go to the shell and never
    // reach our window at all. Recorded, swallowed, and *not* queued.
    if verdict.record {
        RECORDING.store(false, Ordering::Relaxed);
        match RECORDED.lock() {
            Ok(mut slot) => *slot = Some(chord),
            Err(e) => *e.into_inner() = Some(chord),
        }
        overlay::wake();
        return Some(());
    }
    // **The one place the program is deliberately deaf**, and the one rule that is still
    // decided here rather than in the table: while our own window has the foreground the
    // keyboard is that window's, whole, and a chord that reached the model from inside a
    // text field would be a keystroke doing two things at once.
    if OURS_FOREGROUND.load(Ordering::Relaxed) {
        return None;
    }
    // A menu opens on a Win or Alt keydown/keyup pair with nothing in between, and
    // swallowing the chord is exactly what creates that pair.
    //
    // ponytail: masked whenever the chord holds Win or Alt. [AHK] documents that such a
    // chord also carrying Ctrl or Shift does not need it; injecting an unassigned key code
    // there is harmless, and one rule is cheaper than two.
    if verdict.ends_keytips {
        end_keytips();
    }
    if verdict.mask {
        send_mask(mask_vk);
    }
    if verdict.queue {
        queue(chord);
    }
    verdict.swallow.then_some(())
}

/// **The held modifier set** as of the last modifier event, for the chord sheet. Written
/// here, read by the pump through [`held`].
static HELD: AtomicU32 = AtomicU32::new(0);

/// A non-modifier key went down since the pump last asked; the doorbell rang behind it.
static KEY_PRESSED: AtomicBool = AtomicBool::new(false);

/// The sheet has been shown since the last key press or full release; read by the hook on a
/// Win or Alt keyup. The pump mirrors the machine's answer into it; the hook also clears it.
static SHEET_SHOWN: AtomicBool = AtomicBool::new(false);

pub fn set_sheet_shown(on: bool) {
    SHEET_SHOWN.store(on, Ordering::Relaxed);
}

pub fn take_key_pressed() -> bool {
    KEY_PRESSED.swap(false, Ordering::Relaxed)
}

pub fn held() -> u32 {
    HELD.load(Ordering::Relaxed)
}

/// A modifier key went down or up. `GetKeyState` has not caught up with the event being
/// processed, so its own class is derived from the event and the other hand's key; the
/// other three classes are read as usual. Rings only when the set changed.
fn note_held(vk: u32, pressed: bool) {
    let (bit, pair) = match vk {
        vk::VK_LWIN | vk::VK_RWIN => (WIN, [vk::VK_LWIN, vk::VK_RWIN]),
        vk::VK_LCONTROL | vk::VK_RCONTROL | vk::VK_CONTROL => (CTRL, [vk::VK_LCONTROL, vk::VK_RCONTROL]),
        vk::VK_LMENU | vk::VK_RMENU | vk::VK_MENU => (ALT, [vk::VK_LMENU, vk::VK_RMENU]),
        _ => (SHIFT, [vk::VK_LSHIFT, vk::VK_RSHIFT]),
    };
    let other_hand = pair.iter().any(|v| *v != vk && down(VIRTUAL_KEY(*v as u16)));
    let mut set = modifiers_now() & !bit;
    if pressed || other_hand {
        set |= bit;
    }
    if HELD.swap(set, Ordering::Relaxed) != set {
        overlay::wake();
    }
}

/// One swallowed chord, left for the main thread with a doorbell behind it.
fn queue(chord: Chord) {
    if let Ok(mut q) = QUEUE.lock() {
        q.push(chord);
    }
    overlay::wake();
}

/// Left and right collapse into one bit each - see [`crate::model::input`].
fn is_modifier(vk: u32) -> bool {
    // Shift / Control / Menu, both Win keys, and the six handed forms of the first three.
    matches!(vk, 0x10..=0x12 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// Which modifiers are held, read the one way that works inside this callback.
fn modifiers_now() -> u32 {
    let mut m = 0;
    if down(VK_LWIN) || down(VK_RWIN) {
        m |= WIN;
    }
    if down(VK_CONTROL) {
        m |= CTRL;
    }
    if down(VK_MENU) {
        m |= ALT;
    }
    if down(VK_SHIFT) {
        m |= SHIFT;
    }
    m
}

fn down(vk: VIRTUAL_KEY) -> bool {
    (unsafe { GetKeyState(vk.0 as i32) } as u16) & 0x8000 != 0
}

/// A mouse gesture took the held `Mod` since it went down; cleared on full release.
static POINTER_TOOK: AtomicBool = AtomicBool::new(false);

/// The mouse hook's word that it swallowed a gesture under Win or Alt: that key's release
/// is masked too ([`vk::release_needs_mask`]).
pub fn pointer_took() {
    POINTER_TOOK.store(true, Ordering::Relaxed);
}

/// The masking key on demand: the mouse hook's (a `Mod`+click or `Mod`+wheel swallows the
/// pointer event, but the Win keydown/keyup pair around it still opens Start) and the
/// keyboard hook's own, on the release of a modifier that showed the chord sheet.
pub fn mask() {
    let vk = match BINDINGS.read() {
        Ok(t) => t.as_ref().map(|b| b.mask_vk),
        Err(e) => e.into_inner().as_ref().map(|b| b.mask_vk),
    };
    send_mask(vk.unwrap_or(DEFAULT_MASK_VK));
}

fn key(vk: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// One harmless keypress between the Win or Alt keydown the shell saw and the keyup it
/// is about to see. Down and up both, so nothing is left held.
fn send_mask(vk: u32) {
    let inputs = [key(vk as u16, KEYBD_EVENT_FLAGS(0)), key(vk as u16, KEYEVENTF_KEYUP)];
    unsafe { SendInput(&inputs, core::mem::size_of::<INPUT>() as i32) };
}

/// `Ctrl+V` into whatever window has the keyboard: the shelf's *Insert*. Injected, so the
/// hook lets it pass as the user's own paste.
pub fn paste() {
    const CONTROL: u16 = 0x11;
    const V: u16 = 0x56;
    let up = KEYEVENTF_KEYUP;
    let none = KEYBD_EVENT_FLAGS(0);
    let inputs = [key(CONTROL, none), key(V, none), key(V, up), key(CONTROL, up)];
    unsafe { SendInput(&inputs, core::mem::size_of::<INPUT>() as i32) };
}
