//! The one low-level mouse hook. The keyboard's shape one device over
//! ([`crate::shell::keyboard`]), because there is nothing here that wants a second
//! style: one `WH_MOUSE_LL` on a dedicated thread with its own message loop, a
//! non-blocking callback answering from a precomputed table, a reinstall guard, and
//! `GetKeyState` rather than `GetAsyncKeyState`.
//!
//! What is different, and what carries the whole file:
//!
//! * **The swallow rule is absolute.** Mod held means the event is ours and never
//!   reaches the application; Mod released means the application gets it untouched.
//!   Every row of that rule lives in [`crate::model::pointer::verdict`], which is a
//!   pure table this file merely obeys - no exception may be added here, and the
//!   horizontal wheel without Mod is the row that matters most.
//! * **`Mod` is a mouse role, not a modifier concept.** One configurable key,
//!   defaulting to Win. Hardcoded until ticket 33; [`set_mod`] is the seam it will use.
//! * **`Mod`+LMB synthesizes the native drag** rather than opening a second move path:
//!   the button-down is swallowed and `WM_NCLBUTTONDOWN`/`HTCAPTION` is posted, after
//!   which the OS runs its own move loop and everything downstream is the plain
//!   title-bar drag of issue 10 - `MOVESIZESTART`, the drag frame, `MOVESIZEEND`.
//! * **The button-up is passed through *and* reported.** Passed because the very move
//!   loop we synthesized ends on it; reported because it is the drag latch's fourth
//!   closing condition (issue 10) and a plain native drag holds no `Mod` at all.
//!
//! Injected input is ignored, exactly as the keyboard hook ignores it - which is why
//! live testing of this file needs a measurement build.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Mutex;

use windows::Win32::System::SystemInformation::GetTickCount64;
use crate::model::episode::DRAG_TIMEOUT_MS;

use windows::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetAncestor, GetForegroundWindow, GetMessageW, KillTimer, PostMessageW,
    SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
    WindowFromPoint, GA_ROOT, HC_ACTION, HHOOK, HTCAPTION, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT,
    WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL,
    WM_CANCELMODE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER,
};

use crate::model::events::{MouseButton, PointerInput};
use crate::model::input::{ALT, CTRL, SHIFT, WIN};
use crate::model::pointer::{self, DEFAULT_MOD};
use crate::shell::{keyboard, log, overlay};

/// The reinstall guard's period. Same reasoning as the keyboard's: the OS removes a
/// slow hook without telling anyone, so the guard cannot check - it can only redo.
const GUARD_MS: u32 = 2000;

/// Dropping this file into `.\data\` makes the hook thread unhook itself once.
const UNHOOK_SENTINEL: &str = "unhook-mouse-test";

/// The mouse `Mod` role. One modifier bit, from [`crate::model::input`]'s vocabulary.
static MOD_BIT: AtomicU32 = AtomicU32::new(DEFAULT_MOD);

/// The one bit of state the swallow rule needs: a right button whose down we swallowed
/// must have its up swallowed too, or the application sees an unpaired release. Read
/// and written on the hook thread only.
static RMB_TAKEN: AtomicBool = AtomicBool::new(false);
/// The middle button's twin of [`RMB_TAKEN`]: taken while a drag frame is open.
static MMB_TAKEN: AtomicBool = AtomicBool::new(false);

/// The left button is down, as the hook last saw it (real input only). While it is, every
/// move is reported - the trail a content drag is followed by after it leaves the bar.
static LMB_HELD: AtomicBool = AtomicBool::new(false);

/// A drag frame is open (`MOVESIZESTART` seen, no end yet): the right button is then the
/// drag's target flip, `Mod` or not. Set by the pump, cleared by it on `MOVESIZEEND` and by
/// the hook on the left button's release, and by the clock after the latch's timeout (which
/// reaches no one as an event). Holds the tick count of the opening, 0 when closed.
static FRAME_OPEN: AtomicU64 = AtomicU64::new(0);

pub fn set_frame_open(open: bool) {
    FRAME_OPEN.store(if open { unsafe { GetTickCount64() }.max(1) } else { 0 }, Ordering::Relaxed);
}

pub fn frame_open() -> bool {
    let since = FRAME_OPEN.load(Ordering::Relaxed);
    since != 0 && unsafe { GetTickCount64() }.saturating_sub(since) < DRAG_TIMEOUT_MS
}

/// The synthesized caption drag, waiting for the mouse to move: the press that armed
/// it has to land on the target thread before the move loop can read the button as
/// held. Set at the press, spent on the first move, dropped by a release that never
/// moved. Hook thread only, like the bit above.
static DRAG_ARMED: AtomicBool = AtomicBool::new(false);

/// A wheel notch was reported since `Mod` last came up: the model holds a gesture, and
/// the release has to be told to it. Written by the mouse hook, spent by the keyboard's.
static WHEEL_HELD: AtomicBool = AtomicBool::new(false);

/// The keyboard hook saw a modifier change and `held` is what is down now. If the mouse
/// `Mod` role is not among it and a wheel gesture is open, the model hears `ModUp`.
pub fn mod_released(held: u32) {
    if held & MOD_BIT.load(Ordering::Relaxed) == 0 && WHEEL_HELD.swap(false, Ordering::Relaxed) {
        if let Ok(mut q) = QUEUE.lock() {
            q.push(PointerInput::ModUp);
        }
        overlay::wake();
    }
}

/// Swallowed (and passed-through-but-reported) pointer events waiting for the main
/// thread. Same ponytail note as the keyboard's queue: the only other holder takes the
/// lock to `mem::take` a `Vec` and drop it.
static QUEUE: Mutex<Vec<PointerInput>> = Mutex::new(Vec::new());


/// The left button is up although the hook never said so (a drop into an elevated window
/// hides the release from it). Clears the hook's latch; the caller feeds the model the up.
pub fn missed_release() -> bool {
    let up = (unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } as u16) & 0x8000 == 0;
    if up {
        LMB_HELD.store(false, Ordering::Relaxed);
        set_frame_open(false);
    }
    up
}

/// The pointer positions by a corner, and the first one away from it, in order, for the hot corner: a
/// flick through a corner pixel must not be coalesced away. Capped, newest kept; the main thread drains
/// it on the same wake-up as the queue above.
static CURSOR: Mutex<Vec<(f64, f64)>> = Mutex::new(Vec::new());
const CURSOR_CAP: usize = 256;

/// The monitors, as the pump last read them, and whether the last position was one the corner hears.
static SCREENS: Mutex<(Vec<crate::model::geom::Rect>, bool)> = Mutex::new((Vec::new(), true));

/// The monitors changed: whose corners [`note_cursor`] listens by.
pub fn set_screens(bounds: Vec<crate::model::geom::Rect>) {
    if let Ok(mut s) = SCREENS.lock() {
        *s = (bounds, true);
    }
}

/// The positions seen since the last call.
pub fn drain_cursor() -> Vec<(f64, f64)> {
    match CURSOR.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => Vec::new(),
    }
}

fn note_cursor(pt: POINT) {
    let heard = SCREENS.lock().map_or(true, |mut s| {
        crate::shell::frame::edge_touched((pt.x as f64, pt.y as f64), &s.0);
        let hears = crate::model::layout::corner_hears((pt.x as f64, pt.y as f64), &s.0);
        std::mem::replace(&mut s.1, hears) || hears
    });
    if !heard {
        return;
    }
    let Ok(mut q) = CURSOR.lock() else {
        return;
    };
    let first = q.is_empty();
    if q.len() >= CURSOR_CAP {
        q.remove(0);
    }
    q.push((pt.x as f64, pt.y as f64));
    drop(q);
    if first {
        overlay::wake();
    }
}

/// Install the hook on its own thread. Call once, from the thread that pumps.
pub fn start(dir: PathBuf) {
    overlay::note_main_thread();
    std::thread::spawn(move || hook_thread(dir));
}

/// The mouse `Mod` role, for ticket 33 to overwrite from config. One of the bits of
/// [`crate::model::input`]; anything else means "no Mod", which is a legal choice.
pub fn set_mod(bit: u32) {
    MOD_BIT.store(bit, Ordering::Relaxed);
}

/// Everything the hook took since the last call. The main thread stamps the events
/// with its own clock - the model's time is a payload and has exactly one source.
pub fn drain() -> Vec<PointerInput> {
    match QUEUE.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => Vec::new(),
    }
}

fn hook_thread(dir: PathBuf) {
    crate::shell::swift_thread();
    let mut log = log::Log::open(&dir, "mouse");
    let mut hook = install();
    log.line(&format!("mouse hook installed ok={}", hook.is_some()));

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
        if sentinel.exists() {
            let _ = std::fs::remove_file(&sentinel);
            uninstall(hook.take());
            log.line("mouse hook removed (simulated); the guard reinstalls it next tick");
            continue;
        }
        uninstall(hook.take());
        hook = install();
        if hook.is_none() {
            log.line("mouse hook reinstall FAILED");
        }
    }

    unsafe {
        let _ = KillTimer(None, timer);
    }
    uninstall(hook);
}

fn install() -> Option<HHOOK> {
    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(hook_proc), None, 0) }.ok()
}

fn uninstall(hook: Option<HHOOK>) {
    if let Some(h) = hook {
        unsafe {
            let _ = UnhookWindowsHookEx(h);
        }
    }
}

/// The callback. Classify, ask the table, act on its four answers, return.
unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        if let Some(m) = (lparam.0 as *const MSLLHOOKSTRUCT).as_ref() {
            if m.flags & LLMHF_INJECTED == 0 {
                if wparam.0 as u32 == WM_MOUSEMOVE {
                    note_cursor(m.pt);
                    // The frame's 10 s are inactivity, as the latch's are: a hand still moving it (a carry
                    // that passed into overview runs long) keeps it open. A stale frame no one moves still lapses.
                    if LMB_HELD.load(Ordering::Relaxed) && frame_open() {
                        set_frame_open(true);
                    }
                }
                match wparam.0 as u32 {
                    WM_LBUTTONDOWN => LMB_HELD.store(true, Ordering::Relaxed),
                    WM_LBUTTONUP => {
                        LMB_HELD.store(false, Ordering::Relaxed);
                        set_frame_open(false);
                    }
                    _ => {}
                }
                if matches!(wparam.0 as u32, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
                    // Before the deaf rule: a menu has the keyboard, and our own bands never take it from it.
                    crate::shell::menu::outside_press(m.pt.x, m.pt.y);
                    keyboard::end_keytips();
                    keyboard::win_tap_cancel();
                }
                if clicks_elsewhere(wparam.0 as u32, m.pt) {
                    keyboard::note_switch();
                }
                if let Some(input) = classify(wparam.0 as u32, m) {
                    if ours(input, m.pt) {
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    CallNextHookEx(None, code, wparam, lparam)
}

/// **A button pressed or released outside the foreground window** - the taskbar, the
/// desktop, another window. That is the person asking for another window, and
/// `hold-focus` lets it through; a click inside the held window never is.
fn clicks_elsewhere(msg: u32, pt: POINT) -> bool {
    matches!(
        msg,
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP
    ) && unsafe {
        let fg = GetForegroundWindow();
        GetAncestor(WindowFromPoint(pt), GA_ROOT) != GetAncestor(fg, GA_ROOT)
    }
}

/// Everything the callback decides, in one place. `true` means "swallowed".
fn ours(input: PointerInput, pt: POINT) -> bool {
    // **The keyboard's deaf rule, one device over** (ticket 41). While a window of ours
    // holds the foreground the pointer is that window's, whole: a `Mod`+click inside the
    // configurator's own client area would otherwise be swallowed here and reach the
    // model as a gesture on the desktop underneath. `inhibit-binds` is powerless for the
    // same reason it is powerless on the keyboard - it matches on an *observed* window's
    // class and executable, and windows of this process are never observed.
    //
    // The one line sits here rather than in `pointer::verdict` because this is the only
    // funnel `hook_proc` calls: the table stays a pure statement of what `Mod` means, and
    // the model never learns that the program has windows of its own.
    if keyboard::ours_foreground() {
        return false;
    }
    // A move never consults `Mod` (its row is the same either way), and a move is the
    // one event that arrives a thousand times a second. Reading the key state for it
    // would be the only thing in this callback with a cost worth naming.
    let mod_held = !matches!(input, PointerInput::Moved { .. }) && mod_held();
    // A missed `Mod` key-up leaves the latch stale: a wheel notch with `Mod` up closes it.
    if !mod_held && matches!(input, PointerInput::Wheel { .. }) {
        mod_released(0);
    }
    // **A window carried into overview from the strip** keeps the OS move loop running, and that
    // loop's window, not overview's, hears the wheel: taken here and given to the picture.
    if matches!(input, PointerInput::Wheel { .. } | PointerInput::Zoom { .. }) && keyboard::overview_open() && frame_open() {
        crate::shell::overview_ui::wheel(input, f64::from(pt.x), f64::from(pt.y));
        return true;
    }
    let taken = RMB_TAKEN.load(Ordering::Relaxed);

    let v = pointer::verdict_buttons(mod_held, taken, MMB_TAKEN.load(Ordering::Relaxed), LMB_HELD.load(Ordering::Relaxed), frame_open(), input);
    RMB_TAKEN.store(v.rmb_taken, Ordering::Relaxed);
    MMB_TAKEN.store(v.mmb_taken, Ordering::Relaxed);

    // **The masking key, one device over** (the keyboard's own note on it). `Mod` is Win
    // by default, and a swallowed pointer event leaves the shell looking at a Win
    // keydown/keyup pair with nothing in between - which opens the Start menu the moment
    // the hand lets go of the key after a resize. One mask per swallowed gesture breaks
    // the pair; the injected key comes back through the keyboard hook and is ignored
    // there because it is injected.
    if (v.swallow || v.caption_drag) && matches!(MOD_BIT.load(Ordering::Relaxed), WIN | ALT) {
        keyboard::mask();
        keyboard::pointer_took();
    }
    // **The synthesized drag is armed at the press and fired on the first move after
    // it.** The move loop reads the button from the target thread's own state, and that
    // thread has not seen the button-down yet at the moment this hook returns - a
    // message posted now is read ahead of it and opens the loop with the button
    // apparently up, which is the loop closing again on the same instant. One mouse
    // move later the press has landed and the loop tracks the hand.
    if v.caption_drag {
        DRAG_ARMED.store(true, Ordering::Relaxed);
    }
    match input {
        PointerInput::Moved { .. } if DRAG_ARMED.swap(false, Ordering::Relaxed) => {
            caption_drag(pt)
        }
        // A press that never moved is a click, and a click is not a drag.
        PointerInput::Button {
            button: MouseButton::Left,
            down: false,
        } => DRAG_ARMED.store(false, Ordering::Relaxed),
        _ => {}
    }
    if v.report {
        if matches!(input, PointerInput::Wheel { .. }) {
            WHEEL_HELD.store(true, Ordering::Relaxed);
        }
        report(input, pt);
    }
    v.swallow
}

/// Queue one event for the model, with the cursor position ahead of it: the model has
/// no other way to learn where the pointer is, and a drop point is the whole content
/// of a drag's ending.
fn report(input: PointerInput, pt: POINT) {
    let Ok(mut q) = QUEUE.lock() else {
        return;
    };
    // Coalesced wake-up: one post per burst rather than one per mouse move.
    let first = q.is_empty();
    // **Coalesced positions, too.** The mouse reports hundreds of moves a second and one
    // move costs a whole relayout on the main thread, so a queue that kept every one of
    // them would replay a fast drag long after the hand stopped - the resize crawling
    // after the cursor for seconds. Only the latest position carries anything: the model
    // reads a delta against the cursor it last saw, and dropping the steps in between
    // leaves that delta exactly the same.
    match q.last_mut() {
        Some(PointerInput::Moved { x, y }) => {
            *x = pt.x as f64;
            *y = pt.y as f64;
        }
        _ => q.push(PointerInput::Moved {
            x: pt.x as f64,
            y: pt.y as f64,
        }),
    }
    if !matches!(input, PointerInput::Moved { .. }) {
        q.push(input);
    }
    drop(q);
    if !first {
        return;
    }
    overlay::wake();
}

/// One raw message, as the model's vocabulary. `None` for everything the model has no
/// word for - the X buttons above all, which v0 does not take.
fn classify(msg: u32, m: &MSLLHOOKSTRUCT) -> Option<PointerInput> {
    let button = |button, down| Some(PointerInput::Button { button, down });
    match msg {
        // The delta is the high word, signed. It travels unrounded: 120 versus 1 is
        // the only thing that tells a notched wheel from a precision touchpad.
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            let delta = ((m.mouseData >> 16) as u16 as i16) as i32;
            let held = crate::shell::keyboard::held();
            // `Ctrl` beside the vertical wheel is the zoom (a touchpad's pinch arrives
            // so too); the verdict takes it only with `Mod` held as well.
            Some(match msg == WM_MOUSEWHEEL && held & crate::model::input::CTRL != 0 {
                true => PointerInput::Zoom { delta },
                false => PointerInput::Wheel {
                    horizontal: msg == WM_MOUSEHWHEEL,
                    delta,
                    shift: held & crate::model::input::SHIFT != 0,
                },
            })
        }
        WM_LBUTTONDOWN => button(MouseButton::Left, true),
        WM_LBUTTONUP => button(MouseButton::Left, false),
        WM_RBUTTONDOWN => button(MouseButton::Right, true),
        WM_RBUTTONUP => button(MouseButton::Right, false),
        WM_MBUTTONDOWN => button(MouseButton::Middle, true),
        WM_MBUTTONUP => button(MouseButton::Middle, false),
        WM_MOUSEMOVE => Some(PointerInput::Moved {
            x: m.pt.x as f64,
            y: m.pt.y as f64,
        }),
        _ => None,
    }
}

/// **The synthesized native drag.** Not a second move path: the non-client button-down
/// with a caption hit-test puts the OS into its own modal move loop, so from here on
/// this is the plain title-bar drag - `MOVESIZESTART`, the drag frame, the drop point.
///
/// Posted, never sent: a send from this callback would block on the target's message
/// loop, and the callback has a ~300 ms budget before Windows removes the hook.
///
fn caption_drag(pt: POINT) {
    let hwnd = unsafe { WindowFromPoint(pt) };
    if hwnd.is_invalid() {
        return;
    }
    // The point may land on a child control; the caption belongs to the top level.
    let top = unsafe { GetAncestor(hwnd, GA_ROOT) };
    if top.is_invalid() {
        return;
    }
    let lparam = LPARAM((((pt.y as u16 as u32) << 16) | pt.x as u16 as u32) as i32 as isize);
    // The press passed through, and most applications (Chromium, WinForms, ...) took the
    // mouse capture on it: the move loop then never starts. `WM_CANCELMODE` makes the
    // target's own thread release it ahead of the caption click - measured: without it a
    // capturing window stays put, with it the window follows the hand.
    let _ = unsafe { PostMessageW(Some(top), WM_CANCELMODE, WPARAM(0), LPARAM(0)) };
    let _ = unsafe {
        PostMessageW(
            Some(top),
            WM_NCLBUTTONDOWN,
            WPARAM(HTCAPTION as usize),
            lparam,
        )
    };
}

/// Whether the mouse `Mod` role is held, read the one way that works inside a
/// low-level hook callback (issue 02: the asynchronous state is documented as not yet
/// updated at this point).
pub fn mod_held() -> bool {
    match MOD_BIT.load(Ordering::Relaxed) {
        WIN => down(VK_LWIN) || down(VK_RWIN),
        CTRL => down(VK_CONTROL),
        ALT => down(VK_MENU),
        SHIFT => down(VK_SHIFT),
        // No role configured means the mouse layer takes nothing at all, which has to
        // stay spellable: it is "NiriWin took nothing from me" for the mouse.
        _ => false,
    }
}

fn down(vk: VIRTUAL_KEY) -> bool {
    (unsafe { GetKeyState(vk.0 as i32) } as u16) & 0x8000 != 0
}
