//! **What the Frame's drawers read** (`.scratch/caelestia-shell/spec.md`, "Data"): the
//! Performance gauges (GPU, CPU temperature, memory, storage), the dashboard's user and system
//! card and its weather, and the status pill's popouts (power mode, battery, Wi-Fi networks,
//! paired Bluetooth devices, keep awake).
//!
//! Built like [`crate::shell::bar_data`]: one worker thread per group, a reading that does not
//! come back in time is "no data" (`None`), and nothing is read while nothing shows it
//! ([`want`]). What the bar already reads - processor load, battery, the radios, the Wi-Fi
//! name - comes from [`crate::shell::sources`].
//!
//! Nothing here touches the registry: the edition comes from `GetProductInfo`, the build from
//! `RtlGetVersion` (ADR 0008 §8).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{GUID, PCSTR, PCWSTR};
use windows::Win32::Foundation::HANDLE;

use crate::model::weather::{self, Weather};
use crate::shell::bar_data::{self, Battery};
use crate::shell::sources as s;

// ------------------------------------------------------------------------------ readings

#[derive(Clone, Debug, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// Percent, the busiest engine type (what Task Manager shows).
    pub usage: Option<f32>,
    /// °C; `None` where the driver does not report it.
    pub temp: Option<f32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WifiNetwork {
    pub ssid: String,
    /// Signal quality, 0-100; 0 where Windows does not say.
    pub signal: u8,
    pub secured: bool,
    pub connected: bool,
    /// A saved profile exists, so [`wifi_connect`] can join it.
    pub has_profile: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BtDevice {
    pub name: String,
    pub connected: bool,
    pub address: u64,
}

/// The account picture, decoded to premultiplied BGRA.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Arc<Vec<u8>>,
}

/// Windows 11's "Power mode" slider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerMode {
    Saver,
    Balanced,
    Performance,
}

/// Everything the drawers read. `None` is "no data" (failed, timed out, not read yet); an
/// `Option` inside means the thing may be absent (no thermal zone, no picture, no battery).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameData {
    pub gpu: Option<Gpu>,
    pub cpu: Option<f32>,
    pub cpu_temp: Option<Option<f32>>,
    /// GiB used and total.
    pub memory: Option<(f32, f32)>,
    /// GiB used and total, of the system drive.
    pub storage: Option<(f32, f32)>,
    /// "up 1 hour, 23 minutes".
    pub uptime: Option<String>,
    /// "Windows 11 Pro".
    pub os: Option<String>,
    pub user: Option<String>,
    pub picture: Option<Option<Picture>>,
    pub weather: Option<Weather>,
    pub power_mode: Option<PowerMode>,
    pub battery: Option<Option<Battery>>,
    pub wifi: Option<Option<bool>>,
    pub ssid: Option<Option<String>>,
    pub networks: Option<Vec<WifiNetwork>>,
    /// Location is off, and Windows tells no program what is in range: `networks` are the saved ones.
    pub wifi_hidden: bool,
    /// The network being joined.
    pub wifi_busy: Option<String>,
    pub bluetooth: Option<Option<bool>>,
    pub bt_devices: Option<Vec<BtDevice>>,
    /// In range and not paired; read while the Bluetooth page is open ([`crate::shell::bluetooth`]).
    pub bt_found: Vec<crate::shell::bluetooth::Found>,
    /// The device being paired or connected, and the number it wants seen.
    pub bt_busy: Option<String>,
    pub bt_asks: Option<crate::shell::bluetooth::Ask>,
    /// When keep awake was switched on; `None` while it is off.
    pub keep_awake: Option<Instant>,
}

/// The groups a drawer asks for, a bit each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// CPU load, memory, storage, uptime, battery, power mode.
    System = 1,
    /// GPU load, temperature and name; CPU temperature.
    Sensors = 2,
    /// OS name, user name, account picture (read once).
    Identity = 4,
    Weather = 8,
    /// Radio, connected name, visible networks.
    Wifi = 16,
    /// Radio, paired devices.
    Bluetooth = 32,
}

const GROUPS: [Group; 6] = [Group::System, Group::Sensors, Group::Identity, Group::Weather, Group::Wifi, Group::Bluetooth];

static DATA: Mutex<Option<FrameData>> = Mutex::new(None);
static WANTED: AtomicU32 = AtomicU32::new(0);
static WAKE: Mutex<Option<fn()>> = Mutex::new(None);

/// The readings as they stand: a lock and a clone, never a wait on a source.
pub fn current() -> FrameData {
    let mut d = lock(&DATA).clone().unwrap_or_default();
    d.keep_awake = lock(&AWAKE).as_ref().map(|(t, _)| *t);
    d
}

/// Test seam (golden frames): the readings as they stand, set by hand.
pub fn freeze(d: FrameData) {
    *lock(&DATA) = Some(d);
}

/// What is shown now, as a set of [`Group`] bits, and what to call when a shown value
/// changes (it runs on a worker thread: post, do not paint). Zero puts the collector to sleep.
pub fn want(groups: u32, wake: fn()) {
    *lock(&WAKE) = Some(wake);
    let before = WANTED.swap(groups, Ordering::Relaxed);
    if before != groups && groups != 0 {
        send(Job::Poke);
    }
}

/// Everything shown is read again, now; nothing is while the collector has not been needed.
pub(crate) fn poke() {
    if let Some(tx) = COLLECTOR.get() {
        let _ = lock(tx).send(Job::Poke);
    }
}

fn wanted(g: Group) -> bool {
    WANTED.load(Ordering::Relaxed) & g as u32 != 0
}

/// Writes into the readings and wakes the drawers when a value changed.
pub(crate) fn update(f: impl FnOnce(&mut FrameData)) {
    let changed = {
        let mut d = lock(&DATA);
        let before = d.clone().unwrap_or_default();
        let mut after = before.clone();
        f(&mut after);
        let changed = after != before;
        *d = Some(after);
        changed
    };
    if changed {
        if let Some(w) = *lock(&WAKE) {
            w();
        }
    }
}

// ------------------------------------------------------------------------------ commands

/// Moves Windows 11's power mode slider. The power service keeps the choice after we exit,
/// as it does when the person moves the Settings slider.
pub fn set_power_mode(m: PowerMode) {
    command(Group::System, move || {
        let g = match m {
            PowerMode::Saver => SAVER,
            PowerMode::Balanced => BALANCED,
            PowerMode::Performance => PERFORMANCE,
        };
        type Set = unsafe extern "system" fn(GUID) -> u32;
        if let Some(f) = unsafe { proc::<Set>(windows::core::w!("powrprof.dll"), windows::core::s!("PowerSetActiveOverlayScheme")) } {
            unsafe { f(GUID::from_u128(g)) };
        }
    });
}

/// Joins a network that has a saved profile, and says so if it does not let us in.
pub fn wifi_connect(ssid: &str) {
    let ssid = ssid.to_string();
    update(|d| d.wifi_busy = Some(ssid.clone()));
    let _ = std::thread::Builder::new().name("wifi-connect".into()).spawn(move || {
        if !joins(&ssid) {
            crate::shell::frame::tell("wifi", &format!("Could not join {ssid}"), "It may be out of range.");
        }
        joined(&ssid);
    });
}

/// Windows is told to join by the profile of `ssid`. Whether we are on it in fifteen seconds.
fn joins(ssid: &str) -> bool {
    use windows::Win32::NetworkManagement::WiFi::{dot11_BSS_type_infrastructure, wlan_connection_mode_profile, WlanConnect, WLAN_CONNECTION_PARAMETERS};
    let asked = s::wlan(|h, iface| unsafe {
        let seen = available(h, iface).unwrap_or_default().into_iter().find(|n| ssid_of(n) == ssid && n.dwFlags & 2 != 0);
        let (name, kind) = match &seen {
            Some(n) => (wide(&n.strProfileName), n.dot11BssType),
            // Not in sight, or nothing is: the profile of that name.
            None => (saved(h, iface).into_iter().find(|n| n == ssid)?, dot11_BSS_type_infrastructure),
        };
        let name = windows::core::HSTRING::from(name);
        let p = WLAN_CONNECTION_PARAMETERS { wlanConnectionMode: wlan_connection_mode_profile, strProfile: PCWSTR(name.as_ptr()), dot11BssType: kind, ..Default::default() };
        (WlanConnect(h, iface, &p, None) == 0).then_some(())
    });
    asked.is_some()
        && (0..15).any(|_| {
            std::thread::sleep(Duration::from_secs(1));
            s::network_name().flatten().as_deref() == Some(ssid)
        })
}

/// A try to join `ssid` is over: this thread's session is closed, and everything is read anew.
fn joined(ssid: &str) {
    update(|d| {
        d.wifi_busy.take_if(|b| b == ssid);
    });
    s::wlan_done();
    poke();
    crate::shell::bar_data::want_refresh();
}

/// Leaves the network we are on.
pub fn wifi_leave() {
    command(Group::Wifi, || {
        let _ = s::wlan(|h, iface| unsafe {
            windows::Win32::NetworkManagement::WiFi::WlanDisconnect(h, iface, None);
            None::<()>
        });
    });
}

/// **Joins a network for the first time**: Windows is given its profile with `key` (empty: an open one), and
/// keeps it if the network lets us in. One that does not is forgotten again, so the password can be asked for
/// anew.
pub fn wifi_join(ssid: &str, key: &str) {
    use crate::model::wifi::{profile, Security};
    let (ssid, key) = (ssid.to_string(), key.to_string());
    update(|d| d.wifi_busy = Some(ssid.clone()));
    let _ = std::thread::Builder::new().name("wifi-join".into()).spawn(move || {
        use windows::Win32::NetworkManagement::WiFi::{WlanDeleteProfile, WlanSetProfile};
        let name = windows::core::HSTRING::from(ssid.as_str());
        let kept = s::wlan(|h, iface| unsafe {
            let n = available(h, iface).ok()?.into_iter().find(|n| ssid_of(n) == ssid)?;
            let xml = windows::core::HSTRING::from(profile(&ssid, &key, Security { auth: n.dot11DefaultAuthAlgorithm.0, cipher: n.dot11DefaultCipherAlgorithm.0 }));
            let mut reason = 0u32;
            (WlanSetProfile(h, iface, 0, PCWSTR(xml.as_ptr()), None, true, None, &mut reason) == 0).then_some(())
        });
        drop(key);
        if kept.is_none() || !joins(&ssid) {
            if kept.is_some() {
                let _ = s::wlan(|h, iface| unsafe {
                    WlanDeleteProfile(h, iface, PCWSTR(name.as_ptr()), None);
                    None::<()>
                });
            }
            crate::shell::frame::tell("wifi", &format!("Could not join {ssid}"), "Check the password.");
        }
        joined(&ssid);
    });
}

/// **Connects a paired device, or lets it go**: a headset or a speaker by its own driver, as Windows' sound
/// panel does. What makes no sound connects itself when it is used: Windows' settings say more.
pub fn bt_connect(d: &BtDevice, on: bool) {
    let d = d.clone();
    update(|f| f.bt_busy = Some(d.name.clone()));
    command(Group::Bluetooth, move || {
        if !crate::shell::mixer::bluetooth_audio(d.address, on) {
            crate::shell::sources::open("ms-settings:bluetooth");
        }
        update(|f| {
            f.bt_busy.take_if(|b| *b == d.name);
        });
    });
}

/// Asks every Wi-Fi interface to scan; the list refreshes as the scan lands.
pub fn wifi_scan() {
    command(Group::Wifi, || {
        let _ = s::wlan(|h, iface| unsafe {
            windows::Win32::NetworkManagement::WiFi::WlanScan(h, iface, None, None, None);
            None::<()>
        });
    });
}

/// The place for the weather; empty is wttr.in's own guess from the address. A new place is
/// fetched at once.
pub fn set_weather_location(place: &str) {
    let mut l = lock(&LOCATION);
    if *l != place {
        *l = place.to_string();
        drop(l);
        refresh_weather();
    }
}

/// Fetches the weather now rather than at the next half hour.
pub fn refresh_weather() {
    send(Job::Weather);
}

static LOCATION: Mutex<String> = Mutex::new(String::new());

/// Keeps the system and the display awake while on, from a thread of its own that holds the
/// execution state; off lets them sleep again.
pub fn keep_awake(on: bool) {
    let mut a = lock(&AWAKE);
    match (on, a.is_some()) {
        (true, false) => {
            let (tx, rx) = channel::<()>();
            let _ = std::thread::Builder::new().name("keep-awake".into()).spawn(move || unsafe {
                use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED};
                SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
                let _ = rx.recv();
                SetThreadExecutionState(ES_CONTINUOUS);
            });
            *a = Some((Instant::now(), tx));
        }
        (false, true) => *a = None, // dropping the sender ends the thread
        _ => return,
    }
    drop(a);
    if let Some(w) = *lock(&WAKE) {
        w();
    }
}

static AWAKE: Mutex<Option<(Instant, Sender<()>)>> = Mutex::new(None);

// ----------------------------------------------------------------------------- collector

enum Job {
    Poke,
    Weather,
    Command(Group, Box<dyn FnOnce() + Send>),
}

static COLLECTOR: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();

fn send(job: Job) {
    let tx = COLLECTOR.get_or_init(|| {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new().name("frame-data".into()).spawn(move || collect(rx));
        Mutex::new(tx)
    });
    let _ = lock(tx).send(job);
}

pub(crate) fn command(g: Group, f: impl FnOnce() + Send + 'static) {
    if bar_data::frozen() {
        return;
    }
    send(Job::Command(g, Box::new(f)));
}

/// How often a shown reading is refreshed (`bar_data::due`: one nobody sees, seldom), and the weather.
const PERIOD: Duration = Duration::from_millis(2000);
const WEATHER_PERIOD: Duration = Duration::from_secs(30 * 60);
const WEATHER_RETRY: Duration = Duration::from_secs(2 * 60);
/// How long one reading may take before it is "no data". The weather's HTTP call has 10 s
/// for each of its phases.
const TIMEOUT: Duration = Duration::from_millis(1500);
const WEATHER_TIMEOUT: Duration = Duration::from_secs(45);

struct Worker {
    group: Group,
    tx: Sender<Box<dyn FnOnce() + Send>>,
    busy: Arc<AtomicBool>,
    since: Option<Instant>,
    read: Option<Instant>,
}

impl Worker {
    fn new(group: Group) -> Worker {
        let (tx, rx) = channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new().name(format!("frame-data-{group:?}")).spawn(move || {
            s::thread_init();
            crate::shell::quiet_thread();
            while let Ok(job) = rx.recv() {
                job();
            }
        });
        Worker { group, tx, busy: Default::default(), since: None, read: None }
    }

    /// Runs `job` unless the last one is still running; one that outlives its timeout has
    /// `stale` mark its readings as "no data".
    fn run(&mut self, job: impl FnOnce() + Send + 'static, stale: impl FnOnce(&mut FrameData)) {
        if self.busy.load(Ordering::Acquire) {
            let limit = if self.group == Group::Weather { WEATHER_TIMEOUT } else { TIMEOUT };
            if self.since.is_some_and(|t| t.elapsed() > limit) {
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

fn collect(rx: Receiver<Job>) {
    crate::shell::quiet_thread();
    let mut workers: Vec<Worker> = GROUPS.into_iter().map(Worker::new).collect();
    let mut weather_at: Option<Instant> = None;
    let weather_ok = Arc::new(AtomicBool::new(false));
    let mut identity_read = false;
    loop {
        let job = if WANTED.load(Ordering::Relaxed) == 0 {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(if WANTED.load(Ordering::Relaxed) & bar_data::watched_sys() != 0 { PERIOD } else { bar_data::KEPT })
        };
        let asked = matches!(job, Ok(_));
        match job {
            Err(RecvTimeoutError::Disconnected) => return,
            Ok(Job::Command(g, f)) => {
                if let Some(w) = workers.iter().find(|w| w.group == g) {
                    // Queued even behind a busy reading: it is a person's act. Read back after.
                    let _ = w.tx.send(f);
                }
            }
            Ok(Job::Weather) => weather_at = None,
            Ok(Job::Poke) | Err(RecvTimeoutError::Timeout) => {}
        }
        for w in workers.iter_mut() {
            if !wanted(w.group) || !bar_data::due(asked, bar_data::watched_sys() & w.group as u32 != 0, &mut w.read) {
                continue;
            }
            match w.group {
                Group::System => w.run(
                    || {
                        let r = (cpu(), memory(), storage(), uptime(), s::battery(), power_mode());
                        update(|d| (d.cpu, d.memory, d.storage, d.uptime, d.battery, d.power_mode) = r);
                    },
                    |d| (d.cpu, d.memory, d.storage, d.uptime, d.battery, d.power_mode) = (None, None, None, None, None, None),
                ),
                Group::Sensors => w.run(
                    || {
                        let r = sensors();
                        update(|d| (d.gpu, d.cpu_temp) = r);
                    },
                    |d| (d.gpu, d.cpu_temp) = (None, None),
                ),
                Group::Identity if !identity_read => {
                    identity_read = true;
                    w.run(
                        || {
                            let r = (os(), user(), picture());
                            update(|d| (d.os, d.user, d.picture) = r);
                        },
                        |d| (d.os, d.user, d.picture) = (None, None, None),
                    )
                }
                Group::Identity => {}
                Group::Weather => {
                    let due = if weather_ok.load(Ordering::Relaxed) { WEATHER_PERIOD } else { WEATHER_RETRY };
                    if weather_at.is_some_and(|t| t.elapsed() < due) {
                        continue;
                    }
                    weather_at = Some(Instant::now());
                    let ok = weather_ok.clone();
                    let place = lock(&LOCATION).clone();
                    w.run(
                        move || {
                            let r = fetch_weather(&place);
                            ok.store(r.is_some(), Ordering::Relaxed);
                            update(|d| d.weather = r);
                        },
                        |d| d.weather = None,
                    );
                }
                Group::Wifi => w.run(
                    || {
                        let (wifi, ssid, (nets, hidden)) = (s::radio(true), s::network_name(), networks());
                        update(|d| (d.wifi, d.ssid, d.networks, d.wifi_hidden) = (wifi, ssid, nets, hidden));
                    },
                    |d| (d.wifi, d.ssid, d.networks) = (None, None, None),
                ),
                Group::Bluetooth => w.run(
                    || {
                        let (on, devices, seen) = (s::radio(false), bt_devices(), crate::shell::bluetooth::seen());
                        update(|d| (d.bluetooth, d.bt_devices) = (on, devices.map(|v| crate::shell::bluetooth::with_low_energy(v, &seen))));
                    },
                    |d| (d.bluetooth, d.bt_devices) = (None, None),
                ),
            }
        }
    }
}

/// Every reading at once, on this thread, ignoring [`want`]: for `examples/sysinfo_probe.rs`.
/// Two sensor samples a second apart, since GPU and CPU load are rates.
pub fn read_all_now() -> FrameData {
    s::thread_init();
    let _ = (cpu(), sensors());
    std::thread::sleep(Duration::from_secs(1));
    let (gpu, cpu_temp) = sensors();
    let (networks, wifi_hidden) = networks();
    FrameData {
        gpu,
        cpu: cpu(),
        cpu_temp,
        memory: memory(),
        storage: storage(),
        uptime: uptime(),
        os: os(),
        user: user(),
        picture: picture(),
        weather: fetch_weather(&lock(&LOCATION).clone()),
        power_mode: power_mode(),
        battery: s::battery(),
        wifi: s::radio(true),
        ssid: s::network_name(),
        networks,
        wifi_hidden,
        bluetooth: s::radio(false),
        bt_devices: bt_devices(),
        keep_awake: current().keep_awake,
        ..Default::default()
    }
}

// ------------------------------------------------------------------------- pure helpers

/// GPU load from `\GPU Engine(*)\Utilization Percentage` samples (instance name, percent):
/// summed per engine type over every process, the busiest type, at most 100.
pub fn gpu_usage(samples: &[(String, f64)]) -> f32 {
    let mut per: Vec<(&str, f64)> = Vec::new();
    for (name, v) in samples {
        let kind = name.rsplit_once("engtype_").map_or("", |(_, t)| t);
        match per.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, sum)) => *sum += v,
            None => per.push((kind, *v)),
        }
    }
    per.iter().map(|(_, v)| *v).fold(0.0, f64::max).min(100.0) as f32
}

/// "Windows 11 Pro" from the build number and `GetProductInfo`'s product type.
pub fn os_name(build: u32, product: u32) -> String {
    let edition = match product {
        0x30 => "Pro",
        0x31 => "Pro N",
        0x65 => "Home",
        0x62 => "Home N",
        0x63 => "Home China",
        0x64 => "Home Single Language",
        0x04 => "Enterprise",
        0x1B => "Enterprise N",
        0x48 => "Enterprise Evaluation",
        0x7D => "Enterprise LTSC",
        0x79 => "Education",
        0x7A => "Education N",
        0xA1 => "Pro for Workstations",
        0xA4 => "Pro Education",
        0xBC => "IoT Enterprise",
        0xB4 => "SE",
        _ => "",
    };
    let version = if build >= 22000 { "Windows 11" } else { "Windows 10" };
    if edition.is_empty() { version.to_string() } else { format!("{version} {edition}") }
}

const SAVER: u128 = 0x961cc777_2547_4f9d_8174_7d86181b8a7a;
const BALANCED: u128 = 0x3af9b8d9_7c97_431d_ad78_34a8bfea439f;
const PERFORMANCE: u128 = 0xded574b5_45a0_4f42_8737_46345c09c238;

/// An overlay scheme GUID as a power mode; the blank GUID and anything unknown are Balanced.
pub fn power_mode_of(guid: u128) -> PowerMode {
    match guid {
        SAVER => PowerMode::Saver,
        PERFORMANCE => PowerMode::Performance,
        _ => PowerMode::Balanced,
    }
}

// ------------------------------------------------------------------------------- system

/// A function from a system DLL, looked up by name or (`PCSTR(n as _)`) ordinal.
unsafe fn proc<F: Copy>(dll: PCWSTR, name: PCSTR) -> Option<F> {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
    unsafe {
        let m = LoadLibraryExW(dll, None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let f = GetProcAddress(m, name)?;
        Some(std::mem::transmute_copy::<_, F>(&f))
    }
}

thread_local! {
    static CPU: std::cell::RefCell<s::CpuMeter> = std::cell::RefCell::new(s::CpuMeter::default());
}

fn cpu() -> Option<f32> {
    CPU.with(|c| c.borrow_mut().sample())
}

const GIB: f32 = (1u64 << 30) as f32;

fn memory() -> Option<(f32, f32)> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some(((m.ullTotalPhys - m.ullAvailPhys) as f32 / GIB, m.ullTotalPhys as f32 / GIB))
}

fn storage() -> Option<(f32, f32)> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
    let mut dir = [0u16; 260];
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut dir)) } as usize;
    if n < 3 || n >= dir.len() {
        return None;
    }
    let root = [dir[0], dir[1], dir[2], 0]; // "C:\"
    let (mut total, mut free) = (0u64, 0u64);
    unsafe { GetDiskFreeSpaceExW(PCWSTR(root.as_ptr()), None, Some(&mut total), Some(&mut free)) }.ok()?;
    Some(((total - free) as f32 / GIB, total as f32 / GIB))
}

fn uptime() -> Option<String> {
    Some(weather::uptime(unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 1000))
}

/// The power mode as it is this moment, 0 saver to 2 performance.
pub fn power_mode_now() -> Option<u8> {
    power_mode().map(|m| m as u8)
}

fn power_mode() -> Option<PowerMode> {
    type Get = unsafe extern "system" fn(*mut GUID) -> u32;
    let f = unsafe { proc::<Get>(windows::core::w!("powrprof.dll"), windows::core::s!("PowerGetEffectiveOverlayScheme")) }?;
    let mut g = GUID::zeroed();
    (unsafe { f(&mut g) } == 0).then(|| power_mode_of(g.to_u128()))
}

// ------------------------------------------------------------------------------ sensors

/// The adapter with the most dedicated memory: its name and LUID.
fn adapter() -> Option<(String, windows::Win32::Foundation::LUID)> {
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};
    let f: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.ok()?;
    let mut best: Option<(usize, String, windows::Win32::Foundation::LUID)> = None;
    for i in 0.. {
        let Ok(a) = (unsafe { f.EnumAdapters1(i) }) else { break };
        let Ok(d) = (unsafe { a.GetDesc1() }) else { continue };
        if d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        if best.as_ref().is_none_or(|b| d.DedicatedVideoMemory > b.0) {
            let n = d.Description.iter().position(|c| *c == 0).unwrap_or(d.Description.len());
            best = Some((d.DedicatedVideoMemory, String::from_utf16_lossy(&d.Description[..n]).trim().to_string(), d.AdapterLuid));
        }
    }
    best.map(|(_, n, l)| (n, l))
}

/// °C from the kernel thunk Task Manager reads; `None` where the driver reports 0.
fn gpu_temp(luid: windows::Win32::Foundation::LUID) -> Option<f32> {
    use windows::Wdk::Graphics::Direct3D::*;
    unsafe {
        let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: luid, hAdapter: 0 };
        if D3DKMTOpenAdapterFromLuid(&mut open).is_err() {
            return None;
        }
        let mut perf = D3DKMT_ADAPTER_PERFDATA::default();
        let mut q = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: &mut perf as *mut _ as *mut _,
            PrivateDriverDataSize: std::mem::size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        };
        let ok = D3DKMTQueryAdapterInfo(&mut q).is_ok();
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter });
        (ok && perf.Temperature > 0).then(|| perf.Temperature as f32 / 10.0)
    }
}

/// One PDH query kept open on the sensors worker: GPU engines are a rate, read between two
/// collections.
struct Pdh {
    query: windows::Win32::System::Performance::PDH_HQUERY,
    gpu: Option<windows::Win32::System::Performance::PDH_HCOUNTER>,
    thermal: Option<windows::Win32::System::Performance::PDH_HCOUNTER>,
}

impl Pdh {
    fn open() -> Option<Pdh> {
        use windows::Win32::System::Performance::*;
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let add = |path: PCWSTR| {
                let mut c = PDH_HCOUNTER::default();
                (PdhAddEnglishCounterW(query, path, 0, &mut c) == 0).then_some(c)
            };
            let gpu = add(windows::core::w!("\\GPU Engine(*)\\Utilization Percentage"));
            let thermal = add(windows::core::w!("\\Thermal Zone Information(*)\\Temperature"));
            Some(Pdh { query, gpu, thermal })
        }
    }

    /// Every instance's value as a double.
    fn read(&self, c: windows::Win32::System::Performance::PDH_HCOUNTER) -> Option<Vec<(String, f64)>> {
        use windows::Win32::System::Performance::*;
        unsafe {
            // PDH_FMT_NOCAP100: a per-engine sum may pass 100 before the cap in `gpu_usage`.
            let fmt = PDH_FMT(PDH_FMT_DOUBLE.0 | 0x8000);
            let (mut bytes, mut count) = (0u32, 0u32);
            if PdhGetFormattedCounterArrayW(c, fmt, &mut bytes, &mut count, None) != PDH_MORE_DATA {
                return None;
            }
            let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(c, fmt, &mut bytes, &mut count, Some(items)) != 0 {
                return None;
            }
            let items = std::slice::from_raw_parts(items, count as usize);
            Some(
                items
                    .iter()
                    .filter(|i| i.FmtValue.CStatus <= 1)
                    .map(|i| (i.szName.to_string().unwrap_or_default(), i.FmtValue.Anonymous.doubleValue))
                    .collect(),
            )
        }
    }
}

impl Drop for Pdh {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Performance::PdhCloseQuery(self.query) };
    }
}

thread_local! {
    static PDH: Option<Pdh> = Pdh::open();
    // shortcut: the adapter is found once per thread; an external GPU plugged in later is
    // not seen until restart.
    static ADAPTER: Option<(String, windows::Win32::Foundation::LUID)> = adapter();
}

fn sensors() -> (Option<Gpu>, Option<Option<f32>>) {
    PDH.with(|pdh| {
        let collected = pdh.as_ref().is_some_and(|p| unsafe { windows::Win32::System::Performance::PdhCollectQueryData(p.query) } == 0);
        let gpu = ADAPTER.with(|a| {
            let (name, luid) = a.clone()?;
            let tag = format!("luid_0x{:08x}_0x{:08x}", luid.HighPart as u32, luid.LowPart).to_lowercase();
            let usage = collected
                .then(|| pdh.as_ref()?.gpu.and_then(|c| pdh.as_ref()?.read(c)))
                .flatten()
                .map(|v| v.into_iter().filter(|(n, _)| n.to_lowercase().contains(&tag)).collect::<Vec<_>>())
                .map(|v| gpu_usage(&v));
            Some(Gpu { name, usage, temp: gpu_temp(luid) })
        });
        let cpu_temp = match pdh {
            Some(p) if collected => match p.thermal {
                None => Some(None),
                // Kelvin; the hottest zone.
                Some(c) => p.read(c).map(|v| v.iter().map(|(_, k)| *k).filter(|k| *k > 0.0).reduce(f64::max).map(|k| (k - 273.15) as f32)),
            },
            _ => None,
        };
        (gpu, cpu_temp)
    })
}

// ----------------------------------------------------------------------------- identity

fn os() -> Option<String> {
    use windows::Win32::System::SystemInformation::{GetProductInfo, OSVERSIONINFOW, OS_PRODUCT_TYPE};
    type RtlGetVersion = unsafe extern "system" fn(*mut OSVERSIONINFOW) -> i32;
    let get = unsafe { proc::<RtlGetVersion>(windows::core::w!("ntdll.dll"), windows::core::s!("RtlGetVersion")) }?;
    let mut v = OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    if unsafe { get(&mut v) } != 0 {
        return None;
    }
    let mut product = OS_PRODUCT_TYPE::default();
    let _ = unsafe { GetProductInfo(v.dwMajorVersion, v.dwMinorVersion, 0, 0, &mut product) };
    Some(os_name(v.dwBuildNumber, product.0))
}

/// The display name ("Ada Lovelace"), or the logon name where there is none (a local account).
fn user() -> Option<String> {
    type Ex = unsafe extern "system" fn(u32, *mut u16, *mut u32) -> i32;
    type Plain = unsafe extern "system" fn(*mut u16, *mut u32) -> i32;
    let mut buf = [0u16; 512];
    let text = |buf: &[u16], n: u32| {
        let s = String::from_utf16_lossy(&buf[..(n as usize).min(buf.len())]);
        let s = s.trim_end_matches('\0').trim().to_string();
        (!s.is_empty()).then_some(s)
    };
    unsafe {
        if let Some(f) = proc::<Ex>(windows::core::w!("secur32.dll"), windows::core::s!("GetUserNameExW")) {
            let mut n = buf.len() as u32;
            // NameDisplay = 3.
            if f(3, buf.as_mut_ptr(), &mut n) != 0 {
                if let Some(s) = text(&buf, n) {
                    return Some(s);
                }
            }
        }
        let f = proc::<Plain>(windows::core::w!("advapi32.dll"), windows::core::s!("GetUserNameW"))?;
        let mut n = buf.len() as u32;
        if f(buf.as_mut_ptr(), &mut n) == 0 {
            return None;
        }
        text(&buf, n)
    }
}

/// Where each picture inside an `.accountpicture-ms` starts (a JPEG or PNG signature), the
/// last first: the file holds a small and a 448 px copy, the large one second.
pub fn embedded_images(bytes: &[u8]) -> Vec<usize> {
    const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF];
    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut at: Vec<usize> = (0..bytes.len()).filter(|i| bytes[*i..].starts_with(JPEG) || bytes[*i..].starts_with(PNG)).collect();
    at.reverse();
    at
}

/// The account picture the person chose: the newest `.accountpicture-ms` under the roaming
/// AppData's `Microsoft\Windows\AccountPictures`, read only. `Some(None)` when there is none
/// (Windows shows its default silhouette).
///
/// Not shell32's `SHGetUserPicturePathW` (ordinal 261): measured on the owner's machine, every
/// call writes a copy of the picture to `<local AppData>\Temp\<user>.bmp` - a write into the
/// user profile.
fn picture() -> Option<Option<Picture>> {
    let dir = std::path::Path::new(&std::env::var_os("APPDATA")?).join("Microsoft").join("Windows").join("AccountPictures");
    let newest = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("accountpicture-ms")))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok());
    let Some(file) = newest else { return Some(None) };
    let bytes = std::fs::read(file.path()).ok()?;
    Some(embedded_images(&bytes).into_iter().find_map(|at| decode(&bytes[at..])))
}

/// An encoded picture in memory, decoded by WIC to premultiplied BGRA.
fn decode(bytes: &[u8]) -> Option<Picture> {
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = wic.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = decoder.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).ok()?;
        let converter = wic.CreateFormatConverter().ok()?;
        converter
            .Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        Some(Picture { width: w, height: h, bgra: Arc::new(px) })
    }
}

// ------------------------------------------------------------------------------ weather

/// `https://wttr.in/<place>?format=j1`, 10 s for each phase of the call.
fn fetch_weather(place: &str) -> Option<Weather> {
    let mut path = String::from("/");
    for b in place.trim().bytes() {
        match b {
            b' ' => path.push('+'),
            b if b.is_ascii_alphanumeric() || b"-_.,~".contains(&b) => path.push(b as char),
            b => path.push_str(&format!("%{b:02X}")),
        }
    }
    path.push_str("?format=j1");
    weather::parse(&String::from_utf8_lossy(&https_get("wttr.in", &path)?))
}

/// The body of a 200 reply, or `None`.
fn https_get(host: &str, path: &str) -> Option<Vec<u8>> {
    use windows::Win32::Networking::WinHttp::*;
    struct H(*mut std::ffi::c_void);
    impl Drop for H {
        fn drop(&mut self) {
            if !self.0.is_null() {
                let _ = unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }
    let (host, path): (Vec<u16>, Vec<u16>) = (host.encode_utf16().chain([0]).collect(), path.encode_utf16().chain([0]).collect());
    unsafe {
        let session = H(WinHttpOpen(windows::core::w!("NiriWin"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0));
        if session.0.is_null() {
            return None;
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000).ok()?;
        let connect = H(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if connect.0.is_null() {
            return None;
        }
        let request = H(WinHttpOpenRequest(
            connect.0,
            windows::core::w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return None;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let (mut status, mut size, mut index) = (0u32, 4u32, 0u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some(&mut status as *mut _ as *mut _),
            &mut size,
            &mut index,
        )
        .ok()?;
        if status != 200 {
            return None;
        }
        let mut body = Vec::new();
        loop {
            let mut avail = 0u32;
            WinHttpQueryDataAvailable(request.0, &mut avail).ok()?;
            if avail == 0 || body.len() > 4 << 20 {
                break;
            }
            let start = body.len();
            body.resize(start + avail as usize, 0);
            let mut read = 0u32;
            WinHttpReadData(request.0, body[start..].as_mut_ptr() as *mut _, avail, &mut read).ok()?;
            body.truncate(start + read as usize);
            if read == 0 {
                break;
            }
        }
        Some(body)
    }
}

// --------------------------------------------------------------------------- Wi-Fi, BT

/// The networks in range, or why WLAN does not say ([`DENIED`]: location is off, on Windows 11 24H2 and later).
unsafe fn available(h: HANDLE, iface: &GUID) -> Result<Vec<windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK>, u32> {
    use windows::Win32::NetworkManagement::WiFi::*;
    unsafe {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        let why = WlanGetAvailableNetworkList(h, iface, 0, None, &mut list);
        if why != 0 || list.is_null() {
            return Err(why);
        }
        let out = std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize).to_vec();
        WlanFreeMemory(list as *const _);
        Ok(out)
    }
}

/// `ERROR_ACCESS_DENIED`.
const DENIED: u32 = 5;

fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

/// The names of the saved profiles, which Windows tells whatever location is set to.
unsafe fn saved(h: HANDLE, iface: &GUID) -> Vec<String> {
    use windows::Win32::NetworkManagement::WiFi::*;
    unsafe {
        let mut list: *mut WLAN_PROFILE_INFO_LIST = std::ptr::null_mut();
        if WlanGetProfileList(h, iface, None, &mut list) != 0 || list.is_null() {
            return Vec::new();
        }
        let out = std::slice::from_raw_parts((*list).ProfileInfo.as_ptr(), (*list).dwNumberOfItems as usize).iter().map(|p| wide(&p.strProfileName)).collect();
        WlanFreeMemory(list as *const _);
        out
    }
}

/// The saved networks as rows, the one we are on first and there even without a profile.
pub fn saved_rows(saved: Vec<String>, on: Option<(String, u8)>) -> Vec<WifiNetwork> {
    let row = |ssid: String, signal, connected| WifiNetwork { ssid, signal, secured: false, connected, has_profile: true };
    let rest: Vec<_> = saved.into_iter().filter(|s| on.as_ref().is_none_or(|o| o.0 != *s)).map(|s| row(s, 0, false)).collect();
    on.into_iter().map(|(s, signal)| row(s, signal, true)).chain(rest).collect()
}

fn ssid_of(n: &windows::Win32::NetworkManagement::WiFi::WLAN_AVAILABLE_NETWORK) -> String {
    let s = &n.dot11Ssid;
    String::from_utf8_lossy(&s.ucSSID[..(s.uSSIDLength as usize).min(s.ucSSID.len())]).into_owned()
}

/// The networks in range, one row per name (a saved profile and the open network of the
/// same name merge), the connected one first, then by signal. Empty with no Wi-Fi. Where Windows keeps
/// them to itself: the saved ones, and `true`.
fn networks() -> (Option<Vec<WifiNetwork>>, bool) {
    let mut out: Vec<WifiNetwork> = Vec::new();
    let (mut refused, mut hidden, mut known) = (false, false, Vec::new());
    s::wlan(|h, iface| {
        let list = match unsafe { available(h, iface) } {
            Ok(l) => l,
            Err(why) => {
                refused = true;
                if why == DENIED {
                    hidden = true;
                    known.extend(unsafe { saved(h, iface) });
                }
                return None::<()>;
            }
        };
        for n in list {
            let ssid = ssid_of(&n);
            if ssid.is_empty() {
                continue;
            }
            let row = WifiNetwork {
                ssid,
                signal: n.wlanSignalQuality.min(100) as u8,
                secured: n.bSecurityEnabled.as_bool(),
                connected: n.dwFlags & 1 != 0,
                has_profile: n.dwFlags & 2 != 0,
            };
            match out.iter_mut().find(|o| o.ssid == row.ssid) {
                Some(o) => {
                    o.signal = o.signal.max(row.signal);
                    o.connected |= row.connected;
                    o.has_profile |= row.has_profile;
                    o.secured |= row.secured;
                }
                None => out.push(row),
            }
        }
        None::<()>
    });
    if hidden {
        return (Some(saved_rows(known, s::connected_wifi())), true);
    }
    if refused && out.is_empty() {
        return (None, false);
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(b.signal.cmp(&a.signal)));
    (Some(out), false)
}

/// Paired (remembered) and connected devices, by name. Empty with no Bluetooth.
fn bt_devices() -> Option<Vec<BtDevice>> {
    use windows::Win32::Devices::Bluetooth::*;
    let params = BLUETOOTH_DEVICE_SEARCH_PARAMS {
        dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
        fReturnRemembered: true.into(),
        fReturnConnected: true.into(),
        fReturnAuthenticated: true.into(),
        ..Default::default()
    };
    let mut info = BLUETOOTH_DEVICE_INFO { dwSize: std::mem::size_of::<BLUETOOTH_DEVICE_INFO>() as u32, ..Default::default() };
    let mut out = Vec::new();
    unsafe {
        let Ok(find) = BluetoothFindFirstDevice(&params, &mut info) else { return Some(out) };
        loop {
            let n = info.szName.iter().position(|c| *c == 0).unwrap_or(info.szName.len());
            out.push(BtDevice { name: String::from_utf16_lossy(&info.szName[..n]), connected: info.fConnected.as_bool(), address: info.Address.Anonymous.ullLong });
            info = BLUETOOTH_DEVICE_INFO { dwSize: info.dwSize, ..Default::default() };
            if BluetoothFindNextDevice(find, &mut info).is_err() {
                break;
            }
        }
        let _ = BluetoothFindDeviceClose(find);
    }
    out.sort_by(|a, b| b.connected.cmp(&a.connected).then(a.name.cmp(&b.name)));
    Some(out)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
