//! **What the bar's widgets read**, gathered off every thread that draws or decides (ADR 0008).
//!
//! Each source - processor and memory, network, battery, audio, the media session, the
//! radios, the Wi-Fi name, the power plan, brightness, the keyboard layout - runs its calls on
//! a worker of its own. The collector asks a worker for a fresh reading and waits for it with a
//! timeout; a worker that does not answer in time leaves its reading at "no data" (`None`) and
//! is not asked again until it does answer, so one hung driver can never hold up another
//! source, the bar, the panels or the model.
//!
//! The collector runs only while something shows a reading ([`want`]); with the plain bar
//! (A's default widgets) nothing here ever wakes. A new reading repaints the bars and the
//! panel only when a value a person can see actually changed.
//!
//! Commands (a volume slider, a radio toggle, a media key, a power plan) are sent to the
//! worker that owns the source and run there; the panel never calls a system API itself.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// One media session as SMTC describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub playing: bool,
    /// Seconds into the track, and its length, when the player says.
    pub position: Option<f64>,
    pub length: Option<f64>,
}

/// The battery as the system reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub minutes_left: Option<u32>,
}

/// Everything the widgets and panels read. `None` is "no data" - failed, timed out, or not
/// read yet; an `Option` inside means the thing itself may be absent (no battery, no media
/// session, no brightness control), which is a fact rather than a failure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Data {
    pub cpu: Option<f32>,
    pub ram: Option<f32>,
    /// Bytes a second, down and up.
    pub down: Option<f64>,
    pub up: Option<f64>,
    pub battery: Option<Option<Battery>>,
    /// Volume 0-100 and mute, of the default output and of the default microphone.
    pub volume: Option<(u32, bool)>,
    pub output: Option<String>,
    pub mic: Option<(u32, bool)>,
    pub brightness: Option<Option<u32>>,
    /// Whether each radio is on; `Some(None)` is "this machine has none".
    pub wifi: Option<Option<bool>>,
    pub bluetooth: Option<Option<bool>>,
    /// The connected network's name.
    pub network: Option<Option<String>>,
    /// The active power plan's name, and every plan by name.
    pub plan: Option<(String, Vec<String>)>,
    pub media: Option<Option<Media>>,
    /// The program that plays, by its path.
    pub player: Option<String>,
    /// Windows' media session service is off: players are seen and cannot be worked.
    pub no_sessions: bool,
    /// The foreground window's keyboard layout as a short code (`EN`), and every installed
    /// layout as `(code, full name)`.
    pub layout: Option<String>,
    pub layouts: Option<Vec<(String, String)>>,
    /// Windows' own switches: Game Mode, Do not disturb, Night light.
    pub game_mode: Option<bool>,
    pub dnd: Option<bool>,
    pub night_light: Option<bool>,
    /// The programs with a sound of their own.
    pub voices: Vec<crate::shell::mixer::Voice>,
    /// Where the sound can go; read while quick settings are out.
    pub outputs: Vec<crate::shell::mixer::Output>,
    /// The busiest programs, and the loads of the last minutes; read while the system monitor's panel is out.
    pub procs: Vec<crate::model::procs::Proc>,
    pub loads: Vec<(f32, f32)>,
}

/// Which groups of sources something is showing right now - a bit per [`Group`]: the bar's
/// widgets, and the open panel's.
static WANTED: AtomicU32 = AtomicU32::new(0);
static WANTED_BAR: AtomicU32 = AtomicU32::new(0);
static WANTED_PANEL: AtomicU32 = AtomicU32::new(0);
/// What the Frame shell's bar and open drawers read (ADR 0009).
static WANTED_FRAME: AtomicU32 = AtomicU32::new(0);
static WANTED_EDGES: AtomicU32 = AtomicU32::new(0);
/// What the menu that is up reads.
static WANTED_MENU: AtomicU32 = AtomicU32::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    System = 1,
    Audio = 2,
    Radios = 4,
    Power = 8,
    Media = 16,
    Keyboard = 32,
    Brightness = 64,
    Voices = 128,
    Procs = 256,
}

static DATA: Mutex<Option<Data>> = Mutex::new(None);

/// The readings as they stand. Never blocks on a source: this is a lock and a clone.
pub fn current() -> Data {
    lock(&DATA).clone().unwrap_or_default()
}

/// What is shown now, as a set of groups. The bar says what its widgets need, an open panel
/// adds its own; the collector starts on the first non-empty set and sleeps on an empty one.
pub fn want(groups: u32) {
    WANTED_BAR.store(groups, Ordering::Relaxed);
    wanted_now();
}

/// What the open panel reads; zero when it closes.
pub fn want_panel(groups: u32) {
    WANTED_PANEL.store(groups, Ordering::Relaxed);
    wanted_now();
}

/// What the menu that is up reads, read at once; zero when it goes.
pub fn want_menu(groups: u32) {
    WANTED_MENU.store(groups, Ordering::Relaxed);
    wanted_now();
    if groups != 0 {
        want_refresh();
    }
}

/// What the Frame shell shows now; zero when it is off. `edges`: the part of it that always stands on the
/// screen, on the bands; the rest is in drawers.
pub fn want_frame(groups: u32, edges: u32) {
    WANTED_EDGES.store(edges, Ordering::Relaxed);
    WANTED_FRAME.store(groups, Ordering::Relaxed);
    wanted_now();
}

/// How often a reading that is on no screen is taken: a drawer comes out with one, and [`watch`] has it read
/// again as it does.
pub(crate) const KEPT: Duration = Duration::from_secs(30);

/// The groups shown by something that is out - a drawer, a panel, an empty desk's shell: ours, and
/// [`crate::shell::sysinfo`]'s.
static WATCHED: [AtomicU32; 2] = [AtomicU32::new(u32::MAX), AtomicU32::new(u32::MAX)];

fn watched(g: Group) -> bool {
    WATCHED[0].load(Ordering::Relaxed) & g as u32 != 0
}

/// [`crate::shell::sysinfo`]'s groups that are seen now.
pub(crate) fn watched_sys() -> u32 {
    WATCHED[1].load(Ordering::Relaxed)
}

/// **Which readings anyone can see**, told by the renderer each pass: `bars` of ours, `sys` of
/// [`crate::shell::sysinfo`]'s. What comes out is fresh at once.
pub(crate) fn watch(bars: u32, sys: u32) {
    if bars & !WATCHED[0].swap(bars, Ordering::Relaxed) != 0 {
        want_refresh();
    }
    if sys & !WATCHED[1].swap(sys, Ordering::Relaxed) != 0 {
        crate::shell::sysinfo::poke();
    }
}

fn seen(g: Group) -> bool {
    watched(g) || standing(g)
}

/// Whether a reading is taken on this round of its collector: `asked` for, on a screen (`shown`), or
/// [`KEPT`] old.
pub(crate) fn due(asked: bool, shown: bool, read: &mut Option<Instant>) -> bool {
    let due = asked || shown || read.is_none_or(|t| t.elapsed() >= KEPT);
    if due {
        *read = Some(Instant::now());
    }
    due
}

/// A reading that stands on a band or in an open panel, whatever drawers are in.
fn standing(g: Group) -> bool {
    (WANTED_BAR.load(Ordering::Relaxed) | WANTED_PANEL.load(Ordering::Relaxed) | WANTED_EDGES.load(Ordering::Relaxed) | WANTED_MENU.load(Ordering::Relaxed)) & g as u32 != 0
}

fn wanted_now() {
    let groups =
        WANTED_BAR.load(Ordering::Relaxed) | WANTED_PANEL.load(Ordering::Relaxed) | WANTED_FRAME.load(Ordering::Relaxed) | WANTED_MENU.load(Ordering::Relaxed);
    let before = WANTED.swap(groups, Ordering::Relaxed);
    if before != groups && groups != 0 {
        start();
        if let Some(tx) = COLLECTOR.get() {
            let _ = tx.lock().map(|t| t.send(Job::Poke));
        }
    }
}

fn wanted(g: Group) -> bool {
    WANTED.load(Ordering::Relaxed) & g as u32 != 0
}

/// Something a person did in a panel, carried to the worker that owns the source.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Volume(u32),
    Mute(bool),
    Mic(u32),
    MicMute(bool),
    Brightness(u32),
    Wifi(bool),
    Bluetooth(bool),
    Plan(String),
    PlayPause,
    Next,
    Previous,
    Layout(String),
    /// A program's own level, and its mute, by its path.
    VoiceLevel(String, u32),
    VoiceMute(String, bool),
    /// The output a program's sound goes to by itself; `None`: where everyone's does.
    VoiceOutput(String, Option<String>),
    /// The output, by its id.
    Output(String),
    /// The track from this share of its length on.
    Seek(f32),
}

/// Asks for a fresh reading of everything shown, now - after a command, so the panel shows
/// what the system says rather than where the person's hand left the slider.
pub fn want_refresh() {
    if let Some(tx) = COLLECTOR.get() {
        let _ = tx.lock().map(|t| t.send(Job::Poke));
    }
}

/// The brightness asked for last and not yet written ([`NOTHING`]: none waits). A drag sends
/// one command a move; the worker writes only the newest, and skips the rest.
static BRIGHTNESS: AtomicU32 = AtomicU32::new(NOTHING);
const NOTHING: u32 = u32::MAX;

/// The volume and microphone levels asked for last and not yet written, as [`BRIGHTNESS`].
static VOLUME: AtomicU32 = AtomicU32::new(NOTHING);
static MIC: AtomicU32 = AtomicU32::new(NOTHING);
/// The same of a program's level, and of a place in the track (the bits of its share).
static VOICE: Mutex<Option<(String, u32)>> = Mutex::new(None);
static SEEK: AtomicU32 = AtomicU32::new(NOTHING);

pub fn command(c: Command) {
    if frozen() {
        return;
    }
    start();
    // The hand's value is shown at once; the system's read-back follows it.
    match c {
        Command::Brightness(p) => {
            BRIGHTNESS.store(p, Ordering::Release);
            update(|d| {
                if let Some(Some(_)) = d.brightness {
                    d.brightness = Some(Some(p));
                }
            });
        }
        Command::Volume(v) => {
            VOLUME.store(v, Ordering::Release);
            update(|d| d.volume = Some((v, d.volume.is_some_and(|x| x.1))));
        }
        Command::Mic(v) => {
            MIC.store(v, Ordering::Release);
            update(|d| d.mic = Some((v, d.mic.is_some_and(|x| x.1))));
        }
        Command::Mute(m) => update(|d| d.volume = d.volume.map(|(v, _)| (v, m))),
        Command::MicMute(m) => update(|d| d.mic = d.mic.map(|(v, _)| (v, m))),
        Command::Seek(share) => {
            SEEK.store(share.to_bits(), Ordering::Release);
            update(|d| {
                if let Some(Some(m)) = &mut d.media {
                    m.position = m.length.map(|l| l * f64::from(share));
                }
            });
        }
        // With no service the player may not have heard: shown is what it does.
        Command::PlayPause => update(|d| {
            if let (Some(Some(m)), false) = (&mut d.media, d.no_sessions) {
                m.playing = !m.playing;
            }
        }),
        Command::VoiceLevel(ref exe, l) => {
            *lock(&VOICE) = Some((exe.clone(), l));
            update(|d| d.voices.iter_mut().filter(|v| v.is(exe)).for_each(|v| v.level = l));
        }
        Command::VoiceMute(ref exe, m) => update(|d| d.voices.iter_mut().filter(|v| v.is(exe)).for_each(|v| v.muted = m)),
        Command::VoiceOutput(ref exe, ref id) => update(|d| d.voices.iter_mut().filter(|v| v.is(exe)).for_each(|v| v.sent = id.clone())),
        Command::Output(ref id) => update(|d| d.outputs.iter_mut().for_each(|o| o.chosen = o.id == *id)),
        _ => {}
    }
    if let Some(tx) = COLLECTOR.get() {
        let _ = tx.lock().map(|t| t.send(Job::Command(c)));
    }
}

/// One of Windows' own switches the shell flips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Switch {
    GameMode,
    Dnd,
    NightLight,
}

/// Flips `s`: shown at once, written on a thread of its own, read back by the next poll.
pub fn switch(s: Switch) {
    if frozen() {
        return;
    }
    let d = current();
    let now = match s {
        Switch::GameMode => d.game_mode,
        Switch::Dnd => d.dnd,
        Switch::NightLight => d.night_light,
    };
    switch_to(s, !now.unwrap_or(false));
}

/// Sets `s`, as [`switch`] flips it.
pub fn switch_to(s: Switch, on: bool) {
    if frozen() {
        return;
    }
    use crate::shell::sources as src;
    update(|d| {
        *match s {
            Switch::GameMode => &mut d.game_mode,
            Switch::Dnd => &mut d.dnd,
            Switch::NightLight => &mut d.night_light,
        } = Some(on);
    });
    let _ = std::thread::Builder::new().name("switch".into()).spawn(move || match s {
        Switch::GameMode => src::set_game_mode(on),
        Switch::Dnd => src::set_dnd(on),
        Switch::NightLight => src::set_night_light(on),
    });
}

enum Job {
    Poke,
    Command(Command),
}

static COLLECTOR: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

/// How long one source may take before its reading is "no data".
const TIMEOUT: Duration = Duration::from_millis(1500);
/// How often a shown reading is refreshed.
const PERIOD: Duration = Duration::from_millis(2000);

fn start() {
    COLLECTOR.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("bar-data".into()).spawn(move || collect(rx));
        Mutex::new(tx)
    });
}

/// One source's worker: a thread that runs one reading or one command at a time, and the
/// flag that says it is still busy with the last one.
struct Worker {
    group: Group,
    tx: Sender<Box<dyn FnOnce() + Send>>,
    busy: std::sync::Arc<std::sync::atomic::AtomicBool>,
    since: Option<Instant>,
    read: Option<Instant>,
}

impl Worker {
    fn new(group: Group) -> Worker {
        let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new().name(format!("bar-data-{group:?}")).spawn(move || {
            crate::shell::sources::thread_init();
            crate::shell::quiet_thread();
            while let Ok(job) = rx.recv() {
                job();
            }
        });
        Worker { group, tx, busy: Default::default(), since: None, read: None }
    }

    /// Runs `job` unless the worker is still busy; a job that outlives [`TIMEOUT`] leaves
    /// `stale` to mark its readings as "no data".
    fn run(&mut self, job: impl FnOnce() + Send + 'static, stale: impl FnOnce(&mut Data)) {
        if self.busy.load(Ordering::Acquire) {
            if self.since.is_some_and(|t| t.elapsed() > TIMEOUT) {
                update(stale);
            }
            return;
        }
        self.busy.store(true, Ordering::Release);
        self.since = Some(Instant::now());
        let busy = self.busy.clone();
        let _ = self.tx.send(Box::new(move || {
            job();
            busy.store(false, Ordering::Release);
        }));
    }
}

/// Readings held still for the offscreen shots (`examples/bar_shots.rs`): the canvas's own
/// numbers, no collector overwriting them, and no slider or wheel reaching the real hardware.
static FROZEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) fn frozen() -> bool {
    FROZEN.load(Ordering::Relaxed)
}

pub fn freeze(d: Data) {
    FROZEN.store(true, Ordering::Relaxed);
    *lock(&DATA) = Some(d);
}

/// What of the readings widgets of these kinds draw, the rest left out: the same twice, and their bands are
/// the same picture.
pub fn drawn(d: &Data, kinds: impl IntoIterator<Item = crate::model::bar_widgets::Kind>) -> Data {
    use crate::model::bar_widgets::Kind as W;
    let mut out = Data::default();
    for k in kinds {
        match k {
            // A band has no line of the track: where it is now is no new picture.
            W::Media => out.media = d.media.clone().map(|m| m.map(|m| Media { position: None, ..m })),
            W::Sysmon => (out.cpu, out.ram, out.down) = (d.cpu, d.ram, d.down),
            W::Keyboard => out.layout = d.layout.clone(),
            // Which are heard, not how loud.
            W::Tasks => out.voices = d.voices.iter().filter(|v| v.muted || v.sounding).map(|v| crate::shell::mixer::Voice { level: 0, ..v.clone() }).collect(),
            W::QuickSettings | W::Status => {
                (out.volume, out.battery, out.wifi, out.bluetooth, out.network) = (d.volume, d.battery, d.wifi, d.bluetooth, d.network.clone());
                // That there is traffic is an icon's word; how much is not.
                out.down = out.down.or(d.down.map(|_| 0.0));
            }
            _ => {}
        }
    }
    out
}

/// Writes into the readings and repaints the bar and the panel if anything they show changed. `f` only
/// writes: a source is read before, never in it - every painted frame waits for this lock, and a
/// monitor asked for its brightness under it stopped the renderer for 60 ms every two seconds.
pub(crate) fn update(f: impl FnOnce(&mut Data)) {
    if frozen() {
        return;
    }
    let (before, after) = {
        let mut d = lock(&DATA);
        let before = d.clone().unwrap_or_default();
        let mut after = before.clone();
        f(&mut after);
        *d = Some(after.clone());
        (before, after)
    };
    if after == before {
        return;
    }
    // A network's speed is another number at every reading: that painted every band of every monitor anew.
    if WANTED_PANEL.load(Ordering::Relaxed) != 0 || crate::shell::bar::draws_apart(&before, &after) {
        crate::shell::bar::repaint_all();
    }
    crate::shell::frame::data_changed();
}

fn collect(rx: Receiver<Job>) {
    crate::shell::quiet_thread();
    use crate::shell::sources as s;
    let mut workers: Vec<Worker> = [Group::System, Group::Audio, Group::Radios, Group::Power, Group::Media, Group::Keyboard, Group::Brightness, Group::Voices, Group::Procs]
        .into_iter()
        .map(Worker::new)
        .collect();
    let mut net = s::NetMeter::default();
    let mut cpu = s::CpuMeter::default();
    loop {
        let period = if crate::shell::frame::widget_kind().is_some() { Duration::from_millis(1000) } else { PERIOD };
        let job = if WANTED.load(Ordering::Relaxed) == 0 {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(if workers.iter().any(|w| wanted(w.group) && seen(w.group)) { period } else { KEPT })
        };
        let asked = matches!(job, Ok(Job::Poke));
        match job {
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(Job::Command(c)) => {
                let group = match &c {
                    Command::Volume(_) | Command::Mute(_) | Command::Mic(_) | Command::MicMute(_) | Command::Output(_) => Group::Audio,
                    Command::VoiceLevel(..) | Command::VoiceMute(..) | Command::VoiceOutput(..) => Group::Voices,
                    Command::Brightness(_) => Group::Brightness,
                    Command::Wifi(_) | Command::Bluetooth(_) => Group::Radios,
                    Command::Plan(_) => Group::Power,
                    Command::PlayPause | Command::Next | Command::Previous | Command::Seek(_) => Group::Media,
                    Command::Layout(_) => Group::Keyboard,
                };
                if let Some(w) = workers.iter().find(|w| w.group == group) {
                    // A command is queued even behind a busy reading: it is a person's act.
                    let _ = w.tx.send(Box::new(move || match c {
                        // Latest wins: a job finding nothing waiting was superseded by an earlier one.
                        Command::Brightness(_) => match BRIGHTNESS.swap(NOTHING, Ordering::AcqRel) {
                            NOTHING => {}
                            p => s::perform(Command::Brightness(p)),
                        },
                        Command::Volume(_) => match VOLUME.swap(NOTHING, Ordering::AcqRel) {
                            NOTHING => {}
                            v => s::perform(Command::Volume(v)),
                        },
                        Command::Mic(_) => match MIC.swap(NOTHING, Ordering::AcqRel) {
                            NOTHING => {}
                            v => s::perform(Command::Mic(v)),
                        },
                        Command::VoiceLevel(..) => {
                            let newest = lock(&VOICE).take();
                            if let Some((exe, l)) = newest {
                                s::perform(Command::VoiceLevel(exe, l));
                            }
                        }
                        Command::Seek(_) => match SEEK.swap(NOTHING, Ordering::AcqRel) {
                            NOTHING => {}
                            bits => s::perform(Command::Seek(f32::from_bits(bits))),
                        },
                        c => s::perform(c),
                    }));
                }
                continue;
            }
            Ok(Job::Poke) | Err(RecvTimeoutError::Timeout) => {}
        }
        for w in workers.iter_mut() {
            if !wanted(w.group) || !due(asked, seen(w.group), &mut w.read) {
                continue;
            }
            match w.group {
                Group::System => {
                    // The two meters keep state between samples; they are cheap, local calls
                    // and are read on the collector itself, never on a drawing thread.
                    let (c, (down, up), ram, battery) = (cpu.sample(), net.sample(), s::memory(), s::battery());
                    update(|d| {
                        d.cpu = c;
                        d.down = down;
                        d.up = up;
                        d.ram = ram;
                        d.battery = battery;
                        // A minute or two of them, for the panel's graph; kept only while it is out.
                        if WANTED_PANEL.load(Ordering::Relaxed) & Group::Procs as u32 == 0 {
                            d.loads.clear();
                        } else if let (Some(c), Some(r)) = (c, ram) {
                            d.loads.push((c, r));
                            let n = d.loads.len().saturating_sub(120);
                            d.loads.drain(..n);
                        }
                    });
                }
                Group::Audio => w.run(
                    || {
                        let (v, out, mic) = (s::volume(), s::output_name(), s::mic());
                        let outputs = (crate::shell::menu::is_open() || crate::shell::frame::widget_kind() == Some(crate::model::drawers::Kind::QuickSettings)).then(crate::shell::mixer::outputs);
                        update(|d| {
                            if let Some(o) = outputs {
                                d.outputs = o;
                            }
                            d.volume = v;
                            d.output = out;
                            d.mic = mic;
                        })
                    },
                    |d| {
                        d.volume = None;
                        d.output = None;
                        d.mic = None;
                    },
                ),
                Group::Radios => w.run(
                    || {
                        let (wifi, bt, net) = (s::radio(true), s::radio(false), s::network_name());
                        update(|d| {
                            d.wifi = wifi;
                            d.bluetooth = bt;
                            d.network = net;
                        })
                    },
                    |d| {
                        d.wifi = None;
                        d.bluetooth = None;
                        d.network = None;
                    },
                ),
                Group::Power => w.run(
                    || {
                        let (plan, game, dnd, night) = (s::plans(), s::game_mode(), s::dnd(), s::night_light());
                        update(|d| {
                            d.plan = plan;
                            d.game_mode = Some(game);
                            d.dnd = Some(dnd);
                            d.night_light = Some(night);
                        })
                    },
                    |d| d.plan = None,
                ),
                Group::Media => w.run(
                    || {
                        let (media, off, player) = (s::media(), s::no_sessions(), s::player(&current().voices));
                        update(|d| (d.media, d.no_sessions, d.player) = (media, off, player))
                    },
                    |d| d.media = None,
                ),
                Group::Keyboard => w.run(
                    || {
                        let (l, all) = (s::layout(), s::layouts());
                        update(|d| {
                            d.layout = l;
                            d.layouts = all;
                        })
                    },
                    |d| d.layout = None,
                ),
                Group::Procs => w.run(
                    || {
                        let procs = s::busiest(6);
                        update(|d| d.procs = procs)
                    },
                    |d| d.procs.clear(),
                ),
                Group::Voices => w.run(
                    || {
                        let voices = crate::shell::mixer::voices();
                        update(|d| d.voices = voices)
                    },
                    |d| d.voices.clear(),
                ),
                // No read-back while a write waits: it would show a value already superseded.
                Group::Brightness if BRIGHTNESS.load(Ordering::Acquire) != NOTHING => {}
                Group::Brightness => w.run(
                    || {
                        let brightness = s::brightness();
                        update(|d| d.brightness = brightness)
                    },
                    |d| d.brightness = None,
                ),
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_no_one_sees_is_taken_seldom_and_at_once_when_asked() {
        let mut read = None;
        assert!(due(false, false, &mut read), "the first one is taken: a drawer never comes out empty");
        assert!(!due(false, false, &mut read), "and is good for a while in a closed drawer");
        assert!(due(true, false, &mut read), "asked for - the drawer comes out");
        assert!(due(false, true, &mut read) && due(false, true, &mut read), "on a screen: every round");
        read = Instant::now().checked_sub(KEPT);
        assert!(read.is_none() || due(false, false, &mut read));
    }

    #[test]
    fn a_band_is_another_picture_only_when_something_on_it_changed() {
        use crate::model::bar_widgets::Kind as W;
        let a = Data { cpu: Some(7.0), down: Some(812.0), volume: Some((40, false)), brightness: Some(Some(50)), wifi: Some(Some(true)), ..Default::default() };
        let b = Data { cpu: Some(9.0), down: Some(95_000.0), brightness: Some(Some(80)), ..a.clone() };
        let same = |k: &[W]| drawn(&a, k.iter().copied()) == drawn(&b, k.iter().copied());
        assert!(same(&[W::QuickSettings, W::Clock, W::Workspaces, W::Status]), "none of them draws a load, a speed or the brightness");
        assert!(!same(&[W::QuickSettings, W::Sysmon]), "the loads are on the band");
        let muted = Data { volume: Some((40, true)), ..a.clone() };
        assert!(drawn(&a, [W::QuickSettings]) != drawn(&muted, [W::QuickSettings]), "a mute is seen on its icon");
        let cut = Data { down: None, ..a.clone() };
        assert!(drawn(&a, [W::Status]) != drawn(&cut, [W::Status]), "and that the cable went");
    }
}
