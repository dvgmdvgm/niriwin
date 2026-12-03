//! Observation: six narrow WinEvent hooks plus the mandatory 1 s rescan.
//!
//! Settled by issue 04 and issue 18:
//!
//! * one source only - `SetWinEventHook`. The shell hook is not used.
//! * **six narrow, non-overlapping ranges**, which is measurably cheaper than one
//!   `EVENT_MIN..EVENT_MAX` hook because every event in the system passes through it.
//!   Overlapping ranges deliver every event twice; GlazeWM shipped that bug twice.
//! * `WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS`. The skip flag was measured to
//!   cut exactly our own overlay windows and no useful event: an event about a foreign
//!   window we moved is attributed to the *target's* thread, not ours (issue 18).
//! * hook-side filter: window object, child id zero. komorebi checks only the object
//!   and lets child accessibility events leak into the pipeline.
//! * a 1 s `EnumWindows` rescan that **insures against lost events instead of
//!   replacing them**. Neither komorebi nor GlazeWM has one, and both pay with
//!   hand-maintained exception lists of 110 and 226 applications.

use std::cell::RefCell;

use windows::Win32::Foundation::HWND;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, KillTimer, PostThreadMessageW, SetTimer, TranslateMessage, EVENT_OBJECT_CLOAKED,
    EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE, EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART, MSG,
    OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_TIMER,
};

/// The one polling frequency the intake has. Every other constant in the program is
/// the placement engine's business.
pub const RESCAN_MS: u32 = 1000;

/// The placement engine's episode check. The second and last timer in the program:
/// an open episode that hears nothing for this long buys one frame-bounds read.
pub const CHECK_MS: u32 = 400;

/// **Overview's own cadence is the render thread's frame**, not a timer of this thread.
///
/// It was a 10 ms `SetTimer`, and that was two defects in one line. `WM_TIMER` is the
/// lowest-priority message there is: it is only handed out when the queue holds nothing
/// else, and a mouse on the move keeps a move in the queue - so every glide, zoom and camera
/// move froze for as long as the hand kept moving, which is exactly when a release throws
/// one. And a timer of 10 ms fires every 15.6: a picture stepped 64 times a second under a
/// panel drawing 144.
///
/// So the thread that draws the frame rings for it ([`pan_frame`], once a frame while the
/// cadence is live), as a posted message - which this loop hands out ahead of input.
static PAN_LIVE: AtomicBool = AtomicBool::new(false);
/// When the [`WM_PAN`] still in the queue was posted (`GetTickCount64`), zero for none: a pump
/// busy for a frame is not sent a second. **It expires** ([`PAN_LOST_MS`]): a thread message
/// is dropped by any modal loop this thread happens to be in (the tray's menu), and a ring
/// that could be lost for good would stop every overview move mid-air, the closing one
/// included.
static PAN_POSTED_AT: AtomicU64 = AtomicU64::new(0);
/// How long an unanswered ring is waited for before the next frame rings again.
const PAN_LOST_MS: u64 = 100;
/// The thread [`run`] pumps on, zero before it starts.
static PUMP_TID: AtomicU32 = AtomicU32::new(0);

/// **Arm or disarm the pan cadence.** Called from one place only,
/// [`crate::shell::overview_ui::cadence`], which decides from what overview has in motion.
pub fn pan(on: bool) {
    if PAN_LIVE.swap(on, Ordering::Relaxed) != on && on {
        // The render thread may be asleep with nothing to draw: it is the clock now.
        crate::shell::curtain::nudge();
    }
}

/// Whether the cadence is armed - the render thread stays awake while it is.
pub fn pan_live() -> bool {
    PAN_LIVE.load(Ordering::Relaxed)
}

/// **One frame went by**, said by the render thread: the pump is rung for a [`Tick::Pan`],
/// unless the last ring is still unanswered.
pub fn pan_frame() {
    if !PAN_LIVE.load(Ordering::Relaxed) {
        return;
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() }.max(1);
    if !ring_due(PAN_POSTED_AT.load(Ordering::Relaxed), now) {
        return;
    }
    let tid = PUMP_TID.load(Ordering::Relaxed);
    let posted = tid != 0 && unsafe { PostThreadMessageW(tid, WM_PAN, WPARAM(0), LPARAM(0)) }.is_ok();
    PAN_POSTED_AT.store(if posted { now } else { 0 }, Ordering::Relaxed);
}

/// Whether a frame rings the pump: nothing is waiting, or what waits was posted so long ago
/// that it was lost.
pub fn ring_due(posted_at: u64, now: u64) -> bool {
    posted_at == 0 || now.saturating_sub(posted_at) >= PAN_LOST_MS
}

/// The render thread's frame, as a doorbell for this one. A thread message like [`WM_WAKE`];
/// the tray and the bar own `WM_APP + 1` and `+ 2` as window messages.
pub const WM_PAN: u32 = WM_APP + 3;

/// Posted to this thread by the keyboard hook's thread when it has swallowed something.
/// The chord itself waits in the keyboard module's queue - the message is a doorbell,
/// not a payload, because a posted message cannot carry one safely.
pub const WM_WAKE: u32 = WM_APP;

const RANGES: [(u32, u32); 6] = [
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE), // 0x8001..0x8003, SHOW included
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND), // 0x16..0x17
    (EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND), // 0x0A..0x0B
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), // 0x03
    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE), // 0x800B..0x800C
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED), // 0x8017..0x8018
];

/// What the observer hands upwards. Nothing is decided here.
#[derive(Clone, Copy, Debug)]
pub enum Tick {
    /// A raw WinEvent about one window.
    Event { event: u32, hwnd: HWND },
    /// The 1 s rescan is due.
    Rescan,
    /// The 400 ms episode check is due. It reaches the model as a plain tick - the
    /// model has no other clock, and the shell decides nothing about it.
    Check,
    /// Another thread has left something for this one. Currently only the keyboard
    /// hook, which may not touch the model from its own thread.
    Wake,
    /// One frame of whatever overview has in motion - a carried column's row, a glide, a
    /// camera move. Armed by [`pan`] and silent the rest of the time.
    Pan,
}

thread_local! {
    static QUEUE: RefCell<Vec<(u32, HWND)>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != OBJID_WINDOW.0 || id_child != 0 || hwnd.is_invalid() {
        return;
    }
    QUEUE.with(|q| q.borrow_mut().push((event, hwnd)));
}

struct Hooks([HWINEVENTHOOK; 6]);

impl Drop for Hooks {
    fn drop(&mut self) {
        for h in self.0 {
            if !h.is_invalid() {
                unsafe {
                    let _ = UnhookWinEvent(h);
                }
            }
        }
    }
}

/// Installs the hooks and the rescan timer, then pumps messages forever, handing every
/// event and every rescan to `sink`. Returns when the message loop ends.
///
/// The hooks are `OUTOFCONTEXT`, so the callback runs on this thread while it pumps -
/// draining the queue after each message is enough, no locking is needed anywhere.
pub fn run(mut sink: impl FnMut(Tick)) {
    let hooks = Hooks(RANGES.map(|(min, max)| unsafe {
        SetWinEventHook(
            min,
            max,
            None,
            Some(on_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    }));

    // With a null window the id passed in is ignored and the returned one identifies
    // the timer in `wParam`, so the two are told apart by what `SetTimer` handed back.
    PUMP_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    let rescan_timer = unsafe { SetTimer(None, 1, RESCAN_MS, None) };
    let check_timer = unsafe { SetTimer(None, 2, CHECK_MS, None) };

    // The rescan runs once before anything else: startup is a full scan.
    sink(Tick::Rescan);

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
        if msg.message == WM_TIMER {
            if msg.wParam.0 == check_timer {
                sink(Tick::Check);
            } else {
                sink(Tick::Rescan);
            }
        } else if msg.message == WM_WAKE {
            sink(Tick::Wake);
        } else if msg.message == WM_PAN && msg.hwnd.0.is_null() {
            if PAN_LIVE.load(Ordering::Relaxed) {
                sink(Tick::Pan);
            }
            // Answered only now, after the frame's work: a posted message is handed out
            // ahead of input, so a ring taken while this one was still being answered would
            // put a slow frame's successor in front of the mouse, every time.
            PAN_POSTED_AT.store(0, Ordering::Relaxed);
        }
        let drained = QUEUE.with(|q| std::mem::take(&mut *q.borrow_mut()));
        for (event, hwnd) in drained {
            sink(Tick::Event { event, hwnd });
        }
    }

    pan(false);
    unsafe {
        let _ = KillTimer(None, rescan_timer);
        let _ = KillTimer(None, check_timer);
    }
    drop(hooks);
}

/// Unblocks [`run`] from within a sink callback.
pub fn stop() {
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
    }
}

#[cfg(test)]
mod tests {
    use super::ring_due;

    #[test]
    fn a_frame_rings_once_and_rings_again_only_for_a_lost_ring() {
        assert!(ring_due(0, 5_000), "nothing waiting");
        assert!(!ring_due(5_000, 5_008), "the last ring is still unanswered: one a frame is not two");
        assert!(ring_due(5_000, 5_100), "a ring a modal loop swallowed does not stop the cadence for good");
    }
}
