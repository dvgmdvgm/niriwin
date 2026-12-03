//! **The one thread Slint's windows live on** - the configurator's and the shelf panel's.
//!
//! Slint keeps a context per thread but one process-wide event-loop proxy: the first thread
//! to touch Slint owns `slint::invoke_from_event_loop` for everyone. Two UI threads would
//! therefore deliver one window's posts to the other's loop, so there is exactly one, started
//! lazily by the first [`post`] and never torn down. Pump -> UI is [`post`]; a Slint
//! component is not `Send`, so each window keeps itself in a thread-local of its own module.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::Win32::System::Threading::GetCurrentThreadId;

type Job = Box<dyn FnOnce() + Send>;

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
static STARTED: AtomicBool = AtomicBool::new(false);
/// Raised once the thread's Slint context (and with it the proxy) exists.
static READY: AtomicBool = AtomicBool::new(false);
static THREAD: AtomicU32 = AtomicU32::new(0);

/// The thread's id (0 before the first [`post`]): what a carry-out attaches its input to.
pub fn id() -> u32 {
    THREAD.load(Ordering::Relaxed)
}

/// Run `job` on the UI thread, starting it if it is not up. False if it could not start.
pub fn post(job: impl FnOnce() + Send + 'static) -> bool {
    JOBS.lock().unwrap_or_else(|e| e.into_inner()).push(Box::new(job));
    if STARTED.swap(true, Ordering::SeqCst) {
        if READY.load(Ordering::SeqCst) {
            let _ = slint::invoke_from_event_loop(drain);
        }
        return true;
    }
    let spawned = std::thread::Builder::new().name("slint".into()).spawn(run).is_ok();
    if !spawned {
        STARTED.store(false, Ordering::SeqCst);
    }
    spawned
}

fn drain() {
    let jobs = std::mem::take(&mut *JOBS.lock().unwrap_or_else(|e| e.into_inner()));
    for job in jobs {
        job();
    }
}

fn run() {
    THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    // The default backend and renderer.
    let _ = slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select();
    // Touching Slint creates the thread's context, which publishes the process-wide proxy;
    // the timer fires on the loop's first turn and takes whatever was posted before it.
    slint::Timer::single_shot(std::time::Duration::ZERO, drain);
    READY.store(true, Ordering::SeqCst);
    // Not `run_event_loop`: that returns when the last window hides, and this thread
    // outlives every close.
    let _ = slint::run_event_loop_until_quit();
}
