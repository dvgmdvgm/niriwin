//! **The rules of [`crate::model::automation`], kept**: a thread that looks at the clock, the plug and the
//! programs every few seconds while there is a rule, and at once when another program comes to the front; it
//! sleeps while there is none.

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use crate::model::automation::{name_of, spell_habits, spell_programs, Do, Facts, Habit, Hushed, Rules, Runner};
use crate::shell::bar_data::{switch_to, Switch};

const EVERY: Duration = Duration::from_secs(5);

static RULES: Mutex<Option<Rules>> = Mutex::new(None);
static RUNNER: OnceLock<Mutex<Sender<Word>>> = OnceLock::new();

/// What wakes the thread: something changed; the program is leaving and everyone gets back what was taken.
enum Word {
    Look,
    Leave(Sender<()>),
}

/// The rules the config has (`config_io::spread`).
pub fn configure(rules: &Rules) {
    let changed = lock(&RULES).replace(rules.clone()).unwrap_or_default() != *rules;
    if !changed {
        return;
    }
    let tx = RUNNER.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("automation".into()).spawn(move || run(rx));
        Mutex::new(tx)
    });
    let _ = lock(tx).send(Word::Look);
}

/// Another window came to the front.
pub fn front_changed() {
    let by_front = [Habit::Hush, Habit::Focus, Habit::Eco];
    if !lock(&RULES).as_ref().is_some_and(|r| r.habits.iter().any(|(_, h)| h.iter().any(|h| by_front.contains(h)))) {
        return;
    }
    if let Some(tx) = RUNNER.get() {
        let _ = lock(tx).send(Word::Look);
    }
}

/// The program is leaving: whoever was muted or held back by a habit is not any more.
pub fn release() {
    let Some(tx) = RUNNER.get() else { return };
    let (done, wait) = channel();
    if lock(tx).send(Word::Leave(done)).is_ok() {
        let _ = wait.recv_timeout(Duration::from_secs(1));
    }
}

/// Whether the program at `exe` is held so.
pub fn holds(exe: &str, h: Habit) -> bool {
    lock(&RULES).as_ref().is_some_and(|r| !r.habits.is_empty() && r.has(exe, h))
}

/// Takes up or drops a program's habit, saved.
pub fn hold(exe: &str, h: Habit, on: bool) {
    keep("frame.program-habits", spell_habits(&rules().with_habit(exe, h, on)).join(", "));
}

pub fn rules() -> Rules {
    lock(&RULES).clone().unwrap_or_default()
}

/// The mode the machine is in while the program at `exe` runs.
pub fn rule_of(exe: &str) -> Option<u8> {
    rules().rule_of(exe)
}

/// Sets or takes away a program's rule, saved.
pub fn set_rule(exe: &str, mode: Option<u8>) {
    keep("frame.power-programs", spell_programs(&rules().with_rule(exe, mode)).join(", "));
}

/// One of the rules, as its line in the settings has it, saved at once.
pub fn keep(id: &'static str, value: String) {
    crate::shell::config_ui::post(crate::model::configurator::Intent::Keep(id, crate::model::settings::Value::Text(value)));
}

/// What the habits took and will give back.
#[derive(Default)]
struct Taken {
    muted: HashMap<String, Hushed>,
    /// The processes on the frugal cores.
    slowed: HashSet<u32>,
    /// The screen is kept on by a program's habit, not by hand.
    awake: bool,
}

impl Taken {
    fn run(&mut self, asked: Vec<Do>) {
        for d in asked {
            match d {
                // Told to be what it is already, a switch is left alone.
                Do::Night(on) => switch_to(Switch::NightLight, on),
                Do::Quiet(on) => switch_to(Switch::Dnd, on),
                Do::Power(m) => crate::shell::frame::sys_link::set_power_mode(m),
                Do::Awake(on) => self.keep_awake(on),
            }
        }
    }

    fn hold(&mut self, rules: &Rules, f: &Facts) {
        let away = rules.behind(Habit::Hush, f);
        let held: Vec<(String, bool)> = f.running.iter().filter(|n| rules.has(n, Habit::Hush)).map(|n| (n.clone(), away.contains(n))).collect();
        if !held.is_empty() || !self.muted.is_empty() {
            crate::shell::mixer::hush(&held, &mut self.muted);
        }
        let slow = rules.behind(Habit::Eco, f);
        if !slow.is_empty() || !self.slowed.is_empty() {
            let now: HashSet<u32> = processes().into_iter().filter(|(_, n)| slow.contains(n)).map(|(p, _)| p).collect();
            now.difference(&self.slowed).for_each(|p| frugal(*p, true));
            self.slowed.difference(&now).for_each(|p| frugal(*p, false));
            self.slowed = now;
        }
    }

    fn keep_awake(&mut self, on: bool) {
        // Kept on by hand it is the hand's to let go.
        if on && crate::shell::frame::sys_link::keep_awake_since().is_none() || !on && self.awake {
            crate::shell::frame::sys_link::keep_awake(on);
            self.awake = on;
        }
    }
}

/// A process on the frugal cores at a frugal clock, as Task Manager's efficiency mode has it; or left to Windows.
fn frugal(pid: u32, on: bool) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, ProcessPowerThrottling, SetProcessInformation, PROCESS_POWER_THROTTLING_CURRENT_VERSION, PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        PROCESS_SET_INFORMATION,
    };
    let speed = if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 };
    let state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: speed, StateMask: speed };
    unsafe {
        // Refused by a program with more rights than ours: it runs as it did.
        if let Ok(p) = OpenProcess(PROCESS_SET_INFORMATION, false, pid) {
            let _ = SetProcessInformation(p, ProcessPowerThrottling, &state as *const _ as *const _, size_of_val(&state) as u32);
            let _ = CloseHandle(p);
        }
    }
}

fn run(rx: Receiver<Word>) {
    crate::shell::quiet_thread();
    crate::shell::sources::thread_init();
    let mut runner = Runner::default();
    let mut taken = Taken::default();
    let mut front = None;
    loop {
        let rules = rules();
        let told = if rules.any() {
            rx.recv_timeout(EVERY)
        } else {
            // With no rule left nothing is remembered of the last ones.
            let last = runner.step(&rules, &Facts::default(), None);
            taken.run(last);
            runner = Runner::default();
            taken.hold(&rules, &Facts::default());
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match told {
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(Word::Leave(done)) => {
                taken.hold(&Rules::default(), &Facts::default());
                // Here and now: no other thread will live to do it.
                for d in runner.step(&Rules::default(), &Facts::default(), None) {
                    if let Do::Quiet(on) = d {
                        crate::shell::sources::set_dnd(on);
                    }
                }
                let _ = done.send(());
                return;
            }
            _ => {}
        }
        let rules = self::rules();
        let power = !rules.programs.is_empty() || rules.plugged.is_some() || rules.battery.is_some();
        let now = if power { crate::shell::sysinfo::power_mode_now() } else { None };
        front = in_front().or(front);
        let facts = Facts { front: front.clone(), ..facts(&rules) };
        taken.hold(&rules, &facts);
        let asked = runner.step(&rules, &facts, now);
        taken.run(asked);
    }
}

fn facts(rules: &Rules) -> Facts {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Facts {
        minute: u32::from(t.wHour) * 60 + u32::from(t.wMinute),
        sun: crate::shell::sysinfo::current().weather.and_then(|w| w.sun),
        plugged: plugged(),
        running: if rules.programs.is_empty() && rules.habits.is_empty() { Vec::new() } else { running() },
        front: None,
        quiet: rules.habits.iter().any(|(_, h)| h.contains(&Habit::Focus)).then(crate::shell::sources::dnd),
    }
}

/// The program in front, or an empty name for the bare desktop; `None`: one of our own windows, or none for the
/// moment between two.
fn in_front() -> Option<String> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetShellWindow};
    let h = unsafe { GetForegroundWindow() };
    if !h.is_invalid() && h == unsafe { GetShellWindow() } {
        return Some(String::new());
    }
    crate::shell::win::is_a_stranger(h).then(|| crate::shell::win::exe_of(h)).flatten().map(|e| name_of(&e))
}

fn plugged() -> Option<bool> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    match s.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

/// The names of the programs that run, in lower case, each once.
pub fn running() -> Vec<String> {
    let mut out: Vec<String> = processes().into_iter().map(|(_, n)| n).collect();
    out.sort();
    out.dedup();
    out
}

/// Every process and its program's name, in lower case.
fn processes() -> Vec<(u32, String)> {
    use windows::Win32::System::RemoteDesktop::{WTSEnumerateProcessesW, WTSFreeMemory, WTS_PROCESS_INFOW};
    let mut list: *mut WTS_PROCESS_INFOW = std::ptr::null_mut();
    let mut n = 0u32;
    unsafe {
        if WTSEnumerateProcessesW(None, 0, 1, &mut list, &mut n).is_err() || list.is_null() {
            return Vec::new();
        }
        let out = std::slice::from_raw_parts(list, n as usize)
            .iter()
            .filter(|p| !p.pProcessName.is_null())
            .filter_map(|p| Some((p.ProcessId, name_of(&p.pProcessName.to_string().ok()?))))
            .collect();
        WTSFreeMemory(list as *mut _);
        out
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    #[test]
    fn this_very_program_is_among_those_that_run() {
        let me = std::env::current_exe().unwrap();
        assert!(super::running().contains(&super::name_of(&me.to_string_lossy())));
    }
}
