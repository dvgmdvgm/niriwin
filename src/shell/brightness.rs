//! **The brightness schedule, run and edited** (`.scratch/frame-fixes/spec.md`, 3.
//! Brightness). A thread sets every monitor to the period's percent when a period starts, at
//! start, after a wake and when a new schedule arrives; a hand on the slider in between holds
//! until the next of those. It is edited in the OSD itself (the button under the brightness
//! slider opens it beside the sliders); each edit writes `[frame]`'s two keys.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use crate::model::brightness::{self as b, PERIODS};
use crate::model::frame_config::FrameConfig;
use crate::shell::bar_data::{command, Command};

pub type Schedule = ([u32; PERIODS], bool);

static NOW: Mutex<Option<Schedule>> = Mutex::new(None);
static RUNNER: OnceLock<Mutex<Sender<()>>> = OnceLock::new();

/// The schedule the config says (`config_io::spread`); the first and every new one apply at once.
pub fn configure(frame: &FrameConfig) {
    set((frame.brightness_schedule, frame.brightness_auto), false);
}

fn set(s: Schedule, force: bool) {
    let changed = lock(&NOW).replace(s) != Some(s);
    if changed || force {
        let tx = RUNNER.get_or_init(|| {
            let (tx, rx) = channel();
            let _ = std::thread::Builder::new().name("brightness-schedule".into()).spawn(move || run(rx));
            Mutex::new(tx)
        });
        let _ = lock(tx).send(());
    }
}

fn seconds_of_day() -> u32 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    u32::from(t.wHour) * 3600 + u32::from(t.wMinute) * 60 + u32::from(t.wSecond)
}

/// Applies the period's percent when told, when the period changes, and after a wake - seen as
/// the wall clock moving further than the wait (sleep, or the clock set by hand).
fn run(rx: Receiver<()>) {
    let mut applied = None;
    loop {
        let wait = Duration::from_secs(u64::from(b::seconds_to_boundary(seconds_of_day()).min(60)));
        let before = SystemTime::now();
        let told = match rx.recv_timeout(wait) {
            Ok(()) => true,
            Err(RecvTimeoutError::Timeout) => false,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let woke = SystemTime::now().duration_since(before).is_ok_and(|d| d > wait + Duration::from_secs(30));
        if woke {
            // Monitors come back from standby a few seconds after the machine; DDC/CI before that is lost.
            std::thread::sleep(Duration::from_secs(5));
        }
        let period = b::period_at(seconds_of_day());
        if told || woke || applied != Some(period) {
            applied = Some(period);
            if let Some((schedule, true)) = *lock(&NOW) {
                command(Command::Brightness(schedule[period]));
            }
        }
    }
}

/// The schedule in use: each period's percent, and whether it runs.
pub fn schedule() -> Schedule {
    lock(&NOW).unwrap_or((b::DEFAULT_SCHEDULE, false))
}

static LAST_EDIT: Mutex<Option<Instant>> = Mutex::new(None);
static WRITING: AtomicBool = AtomicBool::new(false);

/// One edit from the OSD's schedule panel: in use at once, written to the file once the
/// edits have been quiet a moment (a dragged slider is many edits).
pub fn edit(f: impl FnOnce(&mut Schedule)) {
    let mut s = schedule();
    f(&mut s);
    set(s, true);
    *lock(&LAST_EDIT) = Some(Instant::now());
    if !WRITING.swap(true, Ordering::AcqRel) {
        let _ = std::thread::Builder::new().name("brightness-save".into()).spawn(|| {
            while lock(&LAST_EDIT).is_some_and(|t| t.elapsed() < Duration::from_millis(500)) {
                std::thread::sleep(Duration::from_millis(100));
            }
            WRITING.store(false, Ordering::Release);
            write(schedule());
        });
    }
}

/// The two keys into `.\data\niriwin.toml`; the pump reads the file again by itself.
fn write(s: Schedule) {
    let path = crate::shell::log::data_dir().join(crate::model::config::FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let said = match b::save(&text, &s.0, s.1) {
        Some(out) if out == text => return,
        Some(out) => match std::fs::write(&path, out) {
            Ok(()) => return,
            Err(e) => format!("{} ({e})", path.display()),
        },
        None => format!("{} is not valid TOML", path.display()),
    };
    crate::shell::frame::notifs::push("NiriWin".into(), "The brightness schedule was not saved".into(), said);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
