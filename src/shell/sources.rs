//! **The system calls behind the bar's readouts and panels** (ADR 0008). Every function here
//! is called on a worker of [`crate::shell::bar_data`], never on a thread that draws or
//! decides; each answers `None` for "no data" rather than an error, because the only thing a
//! caller does with a failure is show dashes.
//!
//! Nothing here reads the registry. What has no public API - Night light, Do not disturb,
//! switching the default audio device - is not here at all (ADR 0008, decision 8).

use std::cell::RefCell;
use std::time::Instant;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{FILETIME, HANDLE, HLOCAL, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};

use crate::shell::bar_data::{Battery, Command, Media};

/// Each worker joins the multi-threaded apartment once: Core Audio, WMI-free COM and WinRT
/// all work from it, and no worker owns a window that would need a single-threaded one.
pub fn thread_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

// ------------------------------------------------------------------- processor, memory

fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}

/// Processor load between two samples.
#[derive(Default)]
pub struct CpuMeter {
    last: Option<(u64, u64)>,
}

impl CpuMeter {
    pub fn sample(&mut self) -> Option<f32> {
        use windows::Win32::System::Threading::GetSystemTimes;
        let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
        unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
        // Kernel time includes idle time.
        let (idle, total) = (ticks(idle), ticks(kernel) + ticks(user));
        let out = self.last.and_then(|(i0, t0)| {
            let dt = total.saturating_sub(t0);
            (dt > 0).then(|| 100.0 * (1.0 - idle.saturating_sub(i0) as f32 / dt as f32))
        });
        self.last = Some((idle, total));
        out
    }
}

pub fn memory() -> Option<f32> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    Some(m.dwMemoryLoad as f32)
}

/// Bytes a second over every hardware interface that is up, between two samples.
#[derive(Default)]
pub struct NetMeter {
    last: Option<(u64, u64, Instant)>,
}

impl NetMeter {
    pub fn sample(&mut self) -> (Option<f64>, Option<f64>) {
        use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
        use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if unsafe { GetIfTable2(&mut table) }.0 != 0 || table.is_null() {
            return (None, None);
        }
        let (mut down, mut up) = (0u64, 0u64);
        unsafe {
            let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
            for r in rows {
                // Hardware interfaces only: every filter and virtual layer above one counts
                // the same bytes again.
                let hardware = r.InterfaceAndOperStatusFlags._bitfield & 1 != 0;
                if hardware && r.OperStatus == IfOperStatusUp && r.Type != 24 {
                    down += r.InOctets;
                    up += r.OutOctets;
                }
            }
            FreeMibTable(table as *const _);
        }
        let now = Instant::now();
        let out = match self.last {
            Some((d0, u0, t0)) => {
                let s = now.duration_since(t0).as_secs_f64().max(0.001);
                (Some(down.saturating_sub(d0) as f64 / s), Some(up.saturating_sub(u0) as f64 / s))
            }
            None => (None, None),
        };
        self.last = Some((down, up, now));
        out
    }
}

pub fn battery() -> Option<Option<Battery>> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s) }.ok()?;
    if s.BatteryFlag & 128 != 0 || s.BatteryFlag == 255 {
        return Some(None);
    }
    if s.BatteryLifePercent > 100 {
        return None;
    }
    Some(Some(Battery {
        percent: s.BatteryLifePercent,
        charging: s.ACLineStatus == 1,
        minutes_left: (s.BatteryLifeTime != u32::MAX && s.ACLineStatus != 1).then_some(s.BatteryLifeTime / 60),
    }))
}

// ------------------------------------------------------------------------------ audio

pub(crate) fn endpoint(capture: bool) -> Option<windows::Win32::Media::Audio::IMMDevice> {
    use windows::Win32::Media::Audio::{eCapture, eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        e.GetDefaultAudioEndpoint(if capture { eCapture } else { eRender }, eConsole).ok()
    }
}

pub fn endpoint_volume(capture: bool) -> Option<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
    unsafe { endpoint(capture)?.Activate(CLSCTX_ALL, None).ok() }
}

fn level(capture: bool) -> Option<(u32, bool)> {
    let v = endpoint_volume(capture)?;
    unsafe {
        let l = v.GetMasterVolumeLevelScalar().ok()?;
        let m = v.GetMute().ok()?.as_bool();
        Some(((l * 100.0).round() as u32, m))
    }
}

pub fn volume() -> Option<(u32, bool)> {
    level(false)
}

pub fn mic() -> Option<(u32, bool)> {
    level(true)
}

pub fn output_name() -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    unsafe {
        let store = endpoint(false)?.OpenPropertyStore(STGM_READ).ok()?;
        let v = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let s = v.to_string();
        (!s.is_empty()).then_some(s)
    }
}

fn set_level(capture: bool, percent: Option<u32>, mute: Option<bool>) {
    let Some(v) = endpoint_volume(capture) else { return };
    unsafe {
        if let Some(p) = percent {
            let _ = v.SetMasterVolumeLevelScalar(p.min(100) as f32 / 100.0, std::ptr::null());
        }
        if let Some(m) = mute {
            let _ = v.SetMute(m, std::ptr::null());
        }
    }
}

// ----------------------------------------------------------------------------- radios

/// How long a list of the radios is good for: a radio plugged in is seen by then.
const RADIOS_FOR: std::time::Duration = std::time::Duration::from_secs(300);

thread_local! {
    static RADIOS_ALLOWED: RefCell<Option<bool>> = const { RefCell::new(None) };
    static RADIOS: RefCell<Option<(Instant, Vec<windows::Devices::Radios::Radio>)>> = const { RefCell::new(None) };
}

/// The machine's radios, each of which says its own state as it is now: the list is asked for once in
/// [`RADIOS_FOR`]. Asked for at every reading, Windows started four threads each time, and NVIDIA's driver
/// keeps a record of every thread a process ever had: 440 000 of them, 84 MB, in a day (docs/performance.md, 9).
fn radios() -> Option<Vec<windows::Devices::Radios::Radio>> {
    use windows::Devices::Radios::{Radio, RadioAccessStatus};
    let allowed = RADIOS_ALLOWED.with(|a| {
        *a.borrow_mut().get_or_insert_with(|| {
            Radio::RequestAccessAsync().and_then(|op| op.join()).map(|s| s == RadioAccessStatus::Allowed).unwrap_or(false)
        })
    });
    if !allowed {
        return None;
    }
    if let Some(list) = RADIOS.with_borrow(|r| r.as_ref().filter(|r| r.0.elapsed() < RADIOS_FOR).map(|r| r.1.clone())) {
        return Some(list);
    }
    let list: Vec<Radio> = Radio::GetRadiosAsync().ok()?.join().ok()?.into_iter().collect();
    RADIOS.set(Some((Instant::now(), list.clone())));
    Some(list)
}

fn kind_of(wifi: bool) -> windows::Devices::Radios::RadioKind {
    use windows::Devices::Radios::RadioKind;
    if wifi { RadioKind::WiFi } else { RadioKind::Bluetooth }
}

/// Whether the machine's Wi-Fi (or Bluetooth) radio is on; `Some(None)` when it has none.
pub fn radio(wifi: bool) -> Option<Option<bool>> {
    use windows::Devices::Radios::RadioState;
    let want = kind_of(wifi);
    let r = radios()?.into_iter().find(|r| r.Kind().is_ok_and(|k| k == want));
    Some(r.and_then(|r| r.State().ok()).map(|s| s == RadioState::On))
}

fn set_radio(wifi: bool, on: bool) {
    use windows::Devices::Radios::RadioState;
    let want = kind_of(wifi);
    if let Some(r) = radios().and_then(|v| v.into_iter().find(|r| r.Kind().is_ok_and(|k| k == want))) {
        let _ = r.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|op| op.join());
    }
}

thread_local! {
    static SESSION: std::cell::Cell<Option<HANDLE>> = const { std::cell::Cell::new(None) };
}

/// Closes this thread's [`wlan`] session: a thread that ends takes no handle along.
pub(crate) fn wlan_done() {
    if let Some(h) = SESSION.take() {
        unsafe { windows::Win32::NetworkManagement::WiFi::WlanCloseHandle(h, None) };
    }
}

/// Runs `f` on each WLAN interface until it answers `Some`.
///
/// One session a thread, kept: opening one starts a thread of `wlanapi.dll` ([`radios`] says what each costs).
pub(crate) fn wlan<T>(mut f: impl FnMut(HANDLE, &windows::core::GUID) -> Option<T>) -> Option<T> {
    use windows::Win32::NetworkManagement::WiFi::{WlanCloseHandle, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WLAN_INTERFACE_INFO_LIST};
    unsafe {
        let h = match SESSION.get() {
            Some(h) => h,
            None => {
                let (mut version, mut h) = (0u32, HANDLE::default());
                if WlanOpenHandle(2, None, &mut version, &mut h) != 0 {
                    // No WLAN service: a wired machine. Not a failure.
                    return None;
                }
                SESSION.set(Some(h));
                h
            }
        };
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) != 0 || list.is_null() {
            // The service went (or was started again): the next call asks for a new session.
            WlanCloseHandle(h, None);
            SESSION.set(None);
            return None;
        }
        let items = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
        let out = items.iter().find_map(|i| f(h, &i.InterfaceGuid));
        WlanFreeMemory(list as *const _);
        out
    }
}

/// The Wi-Fi network we are on and its signal, 0 to 100, as the network list tells it: with location off
/// WLAN does not.
pub(crate) fn connected_wifi() -> Option<(String, u8)> {
    use windows::Networking::Connectivity::{NetworkConnectivityLevel, NetworkInformation};
    NetworkInformation::GetConnectionProfiles().ok()?.into_iter().find_map(|p| {
        if !p.IsWlanConnectionProfile().ok()? || p.GetNetworkConnectivityLevel().ok()? == NetworkConnectivityLevel::None {
            return None;
        }
        let name = p.WlanConnectionProfileDetails().ok()?.GetConnectedSsid().ok()?.to_string();
        let bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(0);
        (!name.is_empty()).then_some((name, bars.min(5) * 20))
    })
}

/// The connected Wi-Fi network's name, through WLAN; `Some(None)` when not connected.
pub fn network_name() -> Option<Option<String>> {
    use windows::Win32::NetworkManagement::WiFi::{wlan_intf_opcode_current_connection, WlanFreeMemory, WlanQueryInterface, WLAN_CONNECTION_ATTRIBUTES};
    // An interface with no connection refuses the question.
    Some(wlan(|h, iface| unsafe {
        let (mut size, mut data) = (0u32, std::ptr::null_mut());
        let why = WlanQueryInterface(h, iface, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None);
        // ERROR_ACCESS_DENIED: location is off.
        if why == 5 {
            return connected_wifi().map(|c| c.0);
        }
        if why != 0 || data.is_null() {
            return None;
        }
        let ssid = &(*(data as *const WLAN_CONNECTION_ATTRIBUTES)).wlanAssociationAttributes.dot11Ssid;
        let n = (ssid.uSSIDLength as usize).min(ssid.ucSSID.len());
        let name = String::from_utf8_lossy(&ssid.ucSSID[..n]).into_owned();
        WlanFreeMemory(data);
        Some(name)
    }))
}

// ------------------------------------------------------------------------ power plans

fn plan_name(guid: &windows::core::GUID) -> Option<String> {
    use windows::Win32::System::Power::PowerReadFriendlyName;
    unsafe {
        let mut size = 0u32;
        let _ = PowerReadFriendlyName(None, Some(guid), None, None, None, &mut size);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        if PowerReadFriendlyName(None, Some(guid), None, None, Some(buf.as_mut_ptr()), &mut size).0 != 0 {
            return None;
        }
        let wide: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        Some(String::from_utf16_lossy(&wide))
    }
}

fn plan_guids() -> Vec<windows::core::GUID> {
    use windows::Win32::System::Power::{PowerEnumerate, ACCESS_SCHEME};
    let mut out = Vec::new();
    for i in 0..32 {
        let mut g = windows::core::GUID::zeroed();
        let mut size = std::mem::size_of::<windows::core::GUID>() as u32;
        let r = unsafe { PowerEnumerate(None, None, None, ACCESS_SCHEME, i, Some(&mut g as *mut _ as *mut u8), &mut size) };
        if r.0 != 0 {
            break;
        }
        out.push(g);
    }
    out
}

/// The active plan's name and every plan's.
pub fn plans() -> Option<(String, Vec<String>)> {
    use windows::Win32::Foundation::LocalFree;
    use windows::Win32::System::Power::PowerGetActiveScheme;
    let active = unsafe {
        let mut p: *mut windows::core::GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(None, &mut p).0 != 0 || p.is_null() {
            return None;
        }
        let g = *p;
        let _ = LocalFree(Some(HLOCAL(p as *mut _)));
        g
    };
    let names: Vec<String> = plan_guids().iter().filter_map(plan_name).collect();
    Some((plan_name(&active)?, names))
}

fn set_plan(name: &str) {
    use windows::Win32::System::Power::PowerSetActiveScheme;
    if let Some(g) = plan_guids().into_iter().find(|g| plan_name(g).as_deref() == Some(name)) {
        unsafe {
            let _ = PowerSetActiveScheme(None, Some(&g));
        }
    }
}

// ---------------------------------------------------------------------- media (SMTC)

thread_local! {
    static SMTC: RefCell<Option<windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager>> =
        const { RefCell::new(None) };
}

fn session() -> Option<Option<windows::Media::Control::GlobalSystemMediaTransportControlsSession>> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    thread_local! {
        static REFUSED: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }
    let manager = SMTC.with(|m| {
        let mut m = m.borrow_mut();
        // Asked again now and then: the service may be started later.
        if m.is_none() && REFUSED.get().is_none_or(|t| t.elapsed().as_secs() >= 10) {
            *m = Manager::RequestAsync().and_then(|op| op.join()).ok();
            REFUSED.set(Some(Instant::now()));
        }
        m.clone()
    })?;
    // No current session is "nothing is playing", not a failure.
    Some(manager.GetCurrentSession().ok())
}

pub fn media() -> Option<Option<Media>> {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status;
    // No media session service (NPSMSvc disabled): what is sounding, from Core Audio.
    let s = match session() {
        None => return Some(sounding()),
        Some(None) => return Some(None),
        Some(Some(s)) => s,
    };
    let props = s.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
    let info = s.GetPlaybackInfo().ok()?;
    let timeline = s.GetTimelineProperties().ok();
    let secs = |t: windows::Foundation::TimeSpan| t.Duration as f64 / 10_000_000.0;
    let playing = info.PlaybackStatus().is_ok_and(|p| p == Status::Playing);
    let length = timeline.as_ref().and_then(|t| t.EndTime().ok()).map(secs).filter(|l| *l > 0.0);
    let position = timeline.as_ref().and_then(|t| {
        let age = (filetime_now() - t.LastUpdatedTime().ok()?.UniversalTime) as f64 / 10_000_000.0;
        let rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
        Some(played_by_now(secs(t.Position().ok()?), age, if playing { rate } else { 0.0 }, length))
    });
    let title = props.Title().map(|h| h.to_string()).unwrap_or_default();
    if title.is_empty() {
        return Some(None);
    }
    Some(Some(Media {
        title,
        artist: props.Artist().map(|h| h.to_string()).unwrap_or_default(),
        album: props.AlbumTitle().map(|h| h.to_string()).unwrap_or_default(),
        playing,
        position,
        length,
    }))
}

/// Now, in 100 ns since 1601.
fn filetime_now() -> i64 {
    let t = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    ticks(t) as i64
}

/// **How far a track has played now**: a player says it once, at a start or a jump, and when it said so
/// (`age` seconds ago). One that never said when is taken at its word.
pub fn played_by_now(said: f64, age: f64, rate: f64, length: Option<f64>) -> f64 {
    let now = if (0.0..86_400.0).contains(&age) { said + age * rate } else { said };
    now.clamp(0.0, length.unwrap_or(f64::MAX))
}

/// No session service to ask ([`MEDIA_SERVICE`] is switched off): what sounds is seen, and cannot be worked.
pub fn no_sessions() -> bool {
    session().is_none()
}

/// The program that plays, by its path: whose volume a media panel moves.
pub fn player(voices: &[crate::shell::mixer::Voice]) -> Option<String> {
    thread_local! {
        /// By app id, the program once heard to play under it.
        static KNOWN: RefCell<std::collections::HashMap<String, String>> = RefCell::default();
    }
    let Some(s) = session() else { return LAST_SOUNDING.get().and_then(|(pid, _)| exe_of_pid(pid)) };
    let app = s?.SourceAppUserModelId().ok()?.to_string();
    KNOWN.with_borrow_mut(|k| {
        if let Some(exe) = player_of(&app, voices) {
            k.insert(app.clone(), exe);
        }
        k.get(&app).cloned()
    })
}

/// The voice of the app `id`: the program of its name, else the only one heard - a browser's id is a number.
pub fn player_of(id: &str, voices: &[crate::shell::mixer::Voice]) -> Option<String> {
    use crate::shell::media_art::app_name;
    let name = app_name(id);
    let named = voices.iter().find(|v| app_name(&v.exe).eq_ignore_ascii_case(&name));
    let mut heard = voices.iter().filter(|v| v.sounding);
    let alone = heard.next().filter(|_| heard.next().is_none());
    named.or(alone).map(|v| v.exe.clone())
}

/// Windows' "Now Playing Session Manager": without it no program is told of a pause or a place in the track.
const MEDIA_SERVICE: &str = "NPSMSvc";

/// **Switches the media session service on**, as its administrator: Windows asks first. It is the person's own
/// press that leads here, never the program's idea.
pub fn allow_sessions() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows::Win32::System::Threading::WaitForSingleObject;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    let mut dir = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(Some(&mut dir)) } as usize;
    // By its whole path: what runs as administrator is not looked up.
    let shell = HSTRING::from(format!("{}\\WindowsPowerShell\\v1.0\\powershell.exe", String::from_utf16_lossy(&dir[..n.min(dir.len())])));
    // The service has a template and a copy for each person signed in; the copy is the one that runs.
    let script = HSTRING::from(format!(
        "-NoProfile -NonInteractive -Command \"& sc.exe config {MEDIA_SERVICE} start= demand; Get-Service '{MEDIA_SERVICE}_*' | ForEach-Object {{ & sc.exe config $_.Name start= demand; & sc.exe start $_.Name }}\""
    ));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: windows::core::w!("runas"),
        lpFile: PCWSTR(shell.as_ptr()),
        lpParameters: PCWSTR(script.as_ptr()),
        nShow: 0,
        ..Default::default()
    };
    // Said no to: nothing to add.
    if unsafe { ShellExecuteExW(&mut info) }.is_err() {
        return;
    }
    unsafe {
        WaitForSingleObject(info.hProcess, 30_000);
        let _ = CloseHandle(info.hProcess);
    }
    thread_init();
    let on = (0..5).any(|_| {
        std::thread::sleep(std::time::Duration::from_secs(1));
        windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|op| op.join()).is_ok()
    });
    if on {
        crate::shell::frame::tell("music_note", "Players can be worked from here", "One that was open before may need to be started again.");
    } else {
        crate::shell::frame::tell("music_note", "One more step", "Sign out of Windows and in again, and players can be worked from here.");
    }
    crate::shell::bar_data::want_refresh();
}

thread_local! {
    static LAST_SOUNDING: std::cell::Cell<Option<(u32, Instant)>> = const { std::cell::Cell::new(None) };
    /// When each process's render session was first seen active, in ms since [`EPOCH`].
    static ACTIVE_SINCE: std::cell::RefCell<std::collections::BTreeMap<u32, u64>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    static EPOCH: Instant = Instant::now();
}

/// One active render session, as [`pick_player`] weighs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sounding {
    pub pid: u32,
    pub peak: f32,
    /// When the session was first seen active (any monotonic ms).
    pub active_since: u64,
    /// The session carries a display name - players set one, loopback captures do not.
    pub named: bool,
}

/// **Which sounding session is the player.** Not the loudest: a loopback capture (OBS's
/// desktop audio, a visualiser) is a render session too, and its peak is the whole mix - it
/// ties the real player, or beats it. A recorder keeps its stream open from its own start,
/// while a player opens one when the sound starts, so the newest stream wins; first seen
/// together, the named one; then the louder. `None` when nothing sounds.
pub fn pick_player(sessions: &[Sounding]) -> Option<u32> {
    sessions
        .iter()
        .filter(|s| s.peak > 1e-4)
        .max_by(|a, b| (a.active_since, a.named).cmp(&(b.active_since, b.named)).then(a.peak.total_cmp(&b.peak)))
        .map(|s| s.pid)
}

/// What is sounding now, when there is no media session service to ask: the loudest active
/// audio session on the default output, named by its program's window. Pause, position and
/// cover are not known this way; "playing" is "making sound".
fn sounding() -> Option<Media> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    use windows::Win32::Media::Audio::{AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2};
    let own = std::process::id();
    let mut active: Vec<(f32, u32)> = Vec::new();
    let mut named: Vec<u32> = Vec::new();
    unsafe {
        let manager: IAudioSessionManager2 = endpoint(false)?.Activate(CLSCTX_ALL, None).ok()?;
        let list = manager.GetSessionEnumerator().ok()?;
        for i in 0..list.GetCount().ok()? {
            let Ok(c) = list.GetSession(i) else { continue };
            let Ok(c2) = c.cast::<IAudioSessionControl2>() else { continue };
            let pid = c2.GetProcessId().unwrap_or(0);
            // The system sounds session is pid 0; ours never plays media.
            if pid == 0 || pid == own || c.GetState().ok() != Some(AudioSessionStateActive) {
                continue;
            }
            let peak = c.cast::<IAudioMeterInformation>().ok().and_then(|m| m.GetPeakValue().ok()).unwrap_or(0.0);
            if c.GetDisplayName().is_ok_and(|n| !n.is_null() && !n.to_string().unwrap_or_default().is_empty()) {
                named.push(pid);
            }
            active.push((peak, pid));
        }
    }
    let now = EPOCH.with(|e| e.elapsed().as_millis() as u64);
    let sessions: Vec<Sounding> = ACTIVE_SINCE.with(|m| {
        let mut m = m.borrow_mut();
        // A stream that closed and opens again is a new start.
        m.retain(|pid, _| active.iter().any(|a| a.1 == *pid));
        active
            .iter()
            .map(|&(peak, pid)| Sounding { pid, peak, active_since: *m.entry(pid).or_insert(now), named: named.contains(&pid) })
            .collect()
    });
    // A silent open stream (OBS, a call app) is not media; the last one that sounded is
    // held "paused" a while, so a quiet passage or a pause does not empty the card.
    const HOLD: std::time::Duration = std::time::Duration::from_secs(30);
    let loud = pick_player(&sessions).and_then(|pid| active.iter().find(|a| a.1 == pid).copied());
    let (peak, pid) = match loud {
        Some(a) => {
            LAST_SOUNDING.with(|l| l.set(Some((a.1, Instant::now()))));
            a
        }
        None => {
            let (pid, at) = LAST_SOUNDING.with(|l| l.get())?;
            if at.elapsed() > HOLD || !active.iter().any(|a| a.1 == pid) {
                return None;
            }
            (0.0, pid)
        }
    };
    let exe = exe_of_pid(pid)?;
    // A browser plays from a helper process with no window: its program's window speaks for it.
    let window = crate::shell::win::top_level_windows().into_iter().find(|&h| {
        let mut p = 0u32;
        unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut p)) };
        let shown = unsafe {
            windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(h).as_bool()
                && windows::Win32::UI::WindowsAndMessaging::GetWindow(h, windows::Win32::UI::WindowsAndMessaging::GW_OWNER)
                    .map_or(true, |o| o.is_invalid())
        };
        shown && !crate::shell::win::title(h).is_empty() && (p == pid || crate::shell::win::exe_of(h).as_deref() == Some(exe.as_str()))
    });
    let player = crate::shell::media_art::app_name(&exe);
    let title = window.map(crate::shell::win::title).unwrap_or_else(|| player.clone());
    Some(Media { title, artist: player, album: String::new(), playing: peak > 0.0, position: None, length: None })
}

pub(crate) fn exe_of_pid(pid: u32) -> Option<String> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_FORMAT(0), windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(p);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// The `n` busiest programs of this session since the last call on this thread.
pub(crate) fn busiest(n: usize) -> Vec<crate::model::procs::Proc> {
    use crate::model::procs::Sample;
    use windows::Win32::System::RemoteDesktop::{WTSEnumerateProcessesExW, WTSFreeMemoryExW, WTSTypeProcessInfoLevel1, WTS_CURRENT_SESSION, WTS_PROCESS_INFO_EXW};
    thread_local! {
        static LAST: RefCell<Option<(Instant, Vec<Sample>)>> = const { RefCell::new(None) };
    }
    let read = || unsafe {
        let (mut level, mut list, mut count) = (1u32, windows::core::PWSTR::null(), 0u32);
        WTSEnumerateProcessesExW(None, &mut level, WTS_CURRENT_SESSION, &mut list, &mut count).ok()?;
        let all = std::slice::from_raw_parts(list.0 as *const WTS_PROCESS_INFO_EXW, count as usize);
        let out: Vec<Sample> = all
            .iter()
            .filter(|p| p.ProcessId > 4 && !p.pProcessName.is_null())
            .map(|p| Sample { pid: p.ProcessId, name: p.pProcessName.to_string().unwrap_or_default(), busy: (p.UserTime + p.KernelTime) as u64, memory: u64::from(p.WorkingSetSize) })
            .collect();
        let _ = WTSFreeMemoryExW(WTSTypeProcessInfoLevel1, list.0 as *const _, count);
        Some(out)
    };
    let now = read().unwrap_or_default();
    let cores = std::thread::available_parallelism().map_or(1, |c| c.get() as u32);
    LAST.with(|l| {
        let (at, before) = l.borrow_mut().replace((Instant::now(), now.clone())).unwrap_or((Instant::now(), Vec::new()));
        crate::model::procs::busiest(&before, &now, (at.elapsed().as_nanos() / 100) as u64, cores, n)
    })
}

/// A media key pressed for the whole system: what reaches a player with no media session.
fn press(vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP};
    let key = |flags| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } } };
    unsafe { SendInput(&[key(Default::default()), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32) };
}

fn media_key(c: &Command) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK};
    let s = match session() {
        Some(Some(s)) => s,
        Some(None) => return,
        None => {
            // Some players hear the keyboard's own keys; most are told by the service alone.
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| crate::shell::frame::tell("music_note", "Windows' media service is off", "Turn it on in quick settings or the media panel to pause, skip and seek."));
            match c {
                Command::PlayPause => press(VK_MEDIA_PLAY_PAUSE),
                Command::Next => press(VK_MEDIA_NEXT_TRACK),
                Command::Previous => press(VK_MEDIA_PREV_TRACK),
                _ => {}
            }
            return;
        }
    };
    let op = match c {
        Command::PlayPause => s.TryTogglePlayPauseAsync(),
        Command::Next => s.TrySkipNextAsync(),
        Command::Previous => s.TrySkipPreviousAsync(),
        Command::Seek(share) => {
            let to = s.GetTimelineProperties().and_then(|t| Ok((t.StartTime()?.Duration, t.EndTime()?.Duration)));
            let Ok((from, end)) = to else { return };
            s.TryChangePlaybackPositionAsync(from + ((end - from) as f64 * f64::from(*share)) as i64)
        }
        _ => return,
    };
    let _ = op.and_then(|op| op.join());
    // Read back before the player has moved, the old place would be shown once more.
    std::thread::sleep(std::time::Duration::from_millis(250));
}

// ------------------------------------------------------------------- keyboard layouts

fn locale_of(hkl: isize) -> Option<(String, String)> {
    use windows::Win32::Globalization::{GetLocaleInfoEx, LCIDToLocaleName, LOCALE_SLOCALIZEDDISPLAYNAME};
    let lang = (hkl as usize & 0xFFFF) as u32;
    let mut buf = [0u16; 85];
    let n = unsafe { LCIDToLocaleName(lang, Some(&mut buf), 0) };
    if n <= 1 {
        return None;
    }
    let tag = String::from_utf16_lossy(&buf[..n as usize - 1]);
    let code = tag.split('-').next().unwrap_or(&tag).to_uppercase();
    let mut name = [0u16; 128];
    let m = unsafe { GetLocaleInfoEx(PCWSTR(buf.as_ptr()), LOCALE_SLOCALIZEDDISPLAYNAME, Some(&mut name)) };
    let full = if m > 1 { String::from_utf16_lossy(&name[..m as usize - 1]) } else { tag.clone() };
    Some((code, full))
}

fn foreground_hkl() -> Option<isize> {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe {
        let fg = GetForegroundWindow();
        let tid = GetWindowThreadProcessId(fg, None);
        let hkl = GetKeyboardLayout(tid);
        (!hkl.0.is_null()).then_some(hkl.0 as isize)
    }
}

pub fn layout() -> Option<String> {
    locale_of(foreground_hkl()?).map(|(c, _)| c)
}

pub fn layouts() -> Option<Vec<(String, String)>> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};
    let n = unsafe { GetKeyboardLayoutList(None) };
    if n <= 0 {
        return None;
    }
    let mut list = vec![HKL::default(); n as usize];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) };
    Some(list[..n.max(0) as usize].iter().filter_map(|h| locale_of(h.0 as isize)).collect())
}

/// Asks the foreground window to switch to the first installed layout with `code`.
fn set_layout(code: &str) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, HKL};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, PostMessageW, WM_INPUTLANGCHANGEREQUEST};
    let mut list = vec![HKL::default(); 32];
    let n = unsafe { GetKeyboardLayoutList(Some(&mut list)) }.max(0) as usize;
    if let Some(h) = list[..n].iter().find(|h| locale_of(h.0 as isize).is_some_and(|(c, _)| c == code)) {
        unsafe {
            let _ = PostMessageW(Some(GetForegroundWindow()), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(h.0 as isize));
        }
    }
}

// ------------------------------------------------------------------------- brightness

/// The brightness over DDC/CI of the first monitor that answers, in percent; `Some(None)`
/// where none does (a laptop panel, monitors with DDC/CI off).
pub fn brightness() -> Option<Option<u32>> {
    let mut out = None;
    each_physical(|h| {
        out = ddc_range(h).map(|(lo, cur, hi)| (cur - lo) * 100 / (hi - lo));
        out.is_none()
    });
    Some(out)
}

/// Every monitor that answers DDC/CI to `p` percent, each of its own range.
fn set_brightness(p: u32) {
    each_physical(|h| {
        if let Some((lo, _, hi)) = ddc_range(h) {
            unsafe { windows::Win32::Devices::Display::SetMonitorBrightness(h, lo + p.min(100) * (hi - lo) / 100) };
        }
        true
    });
}

/// A monitor's brightness range and value, `(min, now, max)`, when it answers.
pub fn ddc_range(h: HANDLE) -> Option<(u32, u32, u32)> {
    let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
    let ok = unsafe { windows::Win32::Devices::Display::GetMonitorBrightness(h, &mut lo, &mut cur, &mut hi) } != 0;
    (ok && hi > lo).then_some((lo, cur.clamp(lo, hi), hi))
}

/// Every physical monitor behind every display, handed to `f` while it says `true`.
pub fn each_physical(mut f: impl FnMut(HANDLE) -> bool) {
    use windows::core::BOOL;
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetNumberOfPhysicalMonitorsFromHMONITOR, GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    };
    use windows::Win32::Foundation::{RECT, TRUE};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    unsafe extern "system" fn add(hm: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        (*(list.0 as *mut Vec<HMONITOR>)).push(hm);
        TRUE
    }
    let mut displays: Vec<HMONITOR> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut displays as *mut Vec<HMONITOR> as isize));
    }
    for hm in displays {
        let mut n = 0u32;
        if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(hm, &mut n) }.is_err() || n == 0 {
            continue;
        }
        let mut list = vec![PHYSICAL_MONITOR::default(); n as usize];
        if unsafe { GetPhysicalMonitorsFromHMONITOR(hm, &mut list) }.is_err() {
            continue;
        }
        let go_on = list.iter().all(|m| f(m.hPhysicalMonitor));
        let _ = unsafe { DestroyPhysicalMonitors(&list) };
        if !go_on {
            return;
        }
    }
}

// --------------------------------------------------------------------------- commands

/// One person's act, on the worker that owns its source.
pub fn perform(c: Command) {
    match c {
        Command::Volume(p) => set_level(false, Some(p), None),
        Command::Mute(m) => set_level(false, None, Some(m)),
        Command::Mic(p) => set_level(true, Some(p), None),
        Command::MicMute(m) => set_level(true, None, Some(m)),
        Command::Brightness(p) => set_brightness(p),
        Command::Wifi(on) => set_radio(true, on),
        Command::Bluetooth(on) => set_radio(false, on),
        Command::Plan(name) => set_plan(&name),
        Command::PlayPause | Command::Next | Command::Previous | Command::Seek(_) => media_key(&c),
        Command::Layout(code) => set_layout(&code),
        Command::VoiceLevel(exe, l) => crate::shell::mixer::set(&exe, Some(l), None),
        Command::VoiceMute(exe, m) => crate::shell::mixer::set(&exe, None, Some(m)),
        Command::VoiceOutput(exe, id) => crate::shell::mixer::send_to(&exe, id.as_deref()),
        Command::Output(id) => {
            if !crate::shell::mixer::choose_output(&id) {
                crate::shell::frame::tell("volume_up", "Windows did not change the output", "");
            }
        }
    }
    // Read back at once, so the slider and the bar agree with the system and not with the
    // person's hand.
    crate::shell::bar_data::want_refresh();
}

/// The four power verbs. The panel has already asked twice (`bar_widgets::Confirm`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerVerb {
    Lock,
    Sleep,
    Restart,
    SignOut,
    /// The Frame shell's session menu (ADR 0009).
    ShutDown,
    Hibernate,
}

pub fn power(v: PowerVerb) -> bool {
    use windows::Win32::System::Shutdown::{
        ExitWindowsEx, LockWorkStation, EWX_LOGOFF, EWX_REBOOT, SHTDN_REASON_FLAG_PLANNED, SHTDN_REASON_MAJOR_OTHER,
    };
    unsafe {
        match v {
            PowerVerb::Lock => LockWorkStation().is_ok(),
            PowerVerb::Sleep => windows::Win32::System::Power::SetSuspendState(false, false, false),
            PowerVerb::Restart => {
                enable_shutdown_privilege();
                ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED).is_ok()
            }
            PowerVerb::SignOut => ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED).is_ok(),
            PowerVerb::ShutDown => {
                enable_shutdown_privilege();
                ExitWindowsEx(
                    windows::Win32::System::Shutdown::EWX_SHUTDOWN | windows::Win32::System::Shutdown::EWX_POWEROFF,
                    SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED,
                )
                .is_ok()
            }
            PowerVerb::Hibernate => windows::Win32::System::Power::SetSuspendState(true, false, false),
        }
    }
}

fn enable_shutdown_privilege() {
    use windows::Win32::Security::{
        AdjustTokenPrivileges, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_PRIVILEGES, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token).is_err() {
            return;
        }
        let mut tp = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
        if LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut tp.Privileges[0].Luid).is_ok() {
            tp.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = AdjustTokenPrivileges(token, false, Some(&tp), 0, None, None);
        }
        let _ = windows::Win32::Foundation::CloseHandle(token);
    }
}

/// A custom button's command line: the first word (quoted or not) is the program, the rest
/// its arguments as written. `false` when it could not be started.
pub fn launch(command: &str) -> bool {
    use std::os::windows::process::CommandExt;
    let c = command.trim();
    if c.is_empty() {
        return false;
    }
    let (program, rest) = match c.strip_prefix('"') {
        Some(q) => match q.split_once('"') {
            Some((p, r)) => (p.to_string(), r.trim_start().to_string()),
            None => (q.to_string(), String::new()),
        },
        None => match c.split_once(char::is_whitespace) {
            Some((p, r)) => (p.to_string(), r.trim_start().to_string()),
            None => (c.to_string(), String::new()),
        },
    };
    let mut cmd = std::process::Command::new(program);
    if !rest.is_empty() {
        cmd.raw_arg(rest);
    }
    cmd.spawn().is_ok()
}

/// Today's date, local: year, month 1-12, day 1-31.
pub fn today() -> (i32, u32, u32) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (i32::from(t.wYear), u32::from(t.wMonth), u32::from(t.wDay))
}

/// Today as the user's locale writes a long date ("Monday, 16 November 2026").
pub fn long_date() -> String {
    use windows::Win32::Globalization::{GetDateFormatEx, DATE_LONGDATE};
    let mut buf = [0u16; 96];
    let n = unsafe { GetDateFormatEx(PCWSTR::null(), DATE_LONGDATE, None, PCWSTR::null(), Some(&mut buf), PCWSTR::null()) };
    if n > 1 { String::from_utf16_lossy(&buf[..n as usize - 1]) } else { String::new() }
}

/// A Settings page (`ms-settings:nightlight`) or any document, opened by the shell.
pub fn open(uri: &str) -> bool {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let target = HSTRING::from(uri);
    let r = unsafe { ShellExecuteW(None, windows::core::w!("open"), &target, None, None, SW_SHOWNORMAL) };
    r.0 as isize > 32
}

// ------------------------------------------------- system switches (game mode, night light, DND)
//
// Written where Windows itself keeps them: the program stores nothing of its own here.

const GAMEBAR: PCWSTR = windows::core::w!("Software\\Microsoft\\GameBar");
const NIGHT_LIGHT: PCWSTR = windows::core::w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\CloudStore\\Store\\DefaultAccount\\Current\\default$windows.data.bluelightreduction.bluelightreductionstate\\windows.data.bluelightreduction.bluelightreductionstate"
);

fn reg_get(key: PCWSTR, name: PCWSTR) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_ANY};
    let mut len = 0u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_ANY, None, None, Some(&mut len)) }.ok().ok()?;
    let mut buf = vec![0u8; len as usize];
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_ANY, None, Some(buf.as_mut_ptr().cast()), Some(&mut len)) }.ok().ok()?;
    buf.truncate(len as usize);
    Some(buf)
}

fn reg_set(key: PCWSTR, name: PCWSTR, kind: windows::Win32::System::Registry::REG_VALUE_TYPE, data: &[u8]) -> bool {
    use windows::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER};
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key, name, kind.0, Some(data.as_ptr().cast()), data.len() as u32) }.is_ok()
}

/// Whether Game Mode is on (Settings > Gaming > Game Mode).
pub fn game_mode() -> bool {
    reg_get(GAMEBAR, windows::core::w!("AutoGameModeEnabled")).is_none_or(|v| v.first().is_some_and(|b| *b != 0))
}

pub fn set_game_mode(on: bool) -> bool {
    use windows::Win32::System::Registry::REG_DWORD;
    reg_set(GAMEBAR, windows::core::w!("AutoGameModeEnabled"), REG_DWORD, &u32::from(on).to_le_bytes())
}

pub fn night_light() -> bool {
    reg_get(NIGHT_LIGHT, windows::core::w!("Data")).is_some_and(|b| crate::model::night_light::is_on(&b))
}

/// Night Light on or off now, as its own switch in Settings does it.
pub fn set_night_light(on: bool) -> bool {
    use windows::Win32::System::Registry::REG_BINARY;
    let before = reg_get(NIGHT_LIGHT, windows::core::w!("Data")).unwrap_or_default();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    // Windows reverts a value whose clock does not move on.
    let secs = now.as_secs().max(crate::model::night_light::stamp(&before) + 2);
    let filetime = now.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    reg_set(NIGHT_LIGHT, windows::core::w!("Data"), REG_BINARY, &crate::model::night_light::blob(on, true, secs, filetime))
}

/// `WNF_SHEL_QUIETHOURS_ACTIVE_PROFILE_CHANGED`: 0 off, 1 priority only, 2 alarms only.
const QUIET_HOURS: u64 = 0x0D83_063E_A3BF_1C75;

type WnfQuery = unsafe extern "system" fn(*const u64, *const u8, *const u8, *mut u32, *mut u8, *mut u32) -> i32;
type WnfUpdate = unsafe extern "system" fn(*const u64, *const u8, u32, *const u8, *const u8, u32, u32) -> i32;

fn ntdll<F: Copy>(name: windows::core::PCSTR) -> Option<F> {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    unsafe {
        let m = GetModuleHandleW(windows::core::w!("ntdll.dll")).ok()?;
        let f = GetProcAddress(m, name)?;
        Some(std::mem::transmute_copy::<_, F>(&f))
    }
}

/// Whether Do not disturb (Focus Assist) is on.
pub fn dnd() -> bool {
    let Some(q) = ntdll::<WnfQuery>(windows::core::s!("NtQueryWnfStateData")) else { return false };
    let (mut stamp, mut v, mut len) = (0u32, 0u32, 4u32);
    let st = unsafe { q(&QUIET_HOURS, std::ptr::null(), std::ptr::null(), &mut stamp, (&mut v as *mut u32).cast(), &mut len) };
    st == 0 && len == 4 && v != 0
}

// shortcut: the shell's own quiet-hours state, not the documented-less Focus API; if a
// Windows build stops listening to it, the switch shows on but toasts still come.
pub fn set_dnd(on: bool) -> bool {
    let Some(u) = ntdll::<WnfUpdate>(windows::core::s!("NtUpdateWnfStateData")) else { return false };
    let v: u32 = if on { 1 } else { 0 };
    unsafe { u(&QUIET_HOURS, (&v as *const u32).cast(), 4, std::ptr::null(), std::ptr::null(), 0, 0) == 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_goes_on_since_the_player_last_said_where_it_is() {
        assert_eq!(played_by_now(10.0, 5.0, 1.0, Some(200.0)), 15.0);
        assert_eq!(played_by_now(10.0, 5.0, 0.0, Some(200.0)), 10.0, "paused");
        assert_eq!(played_by_now(198.0, 5.0, 1.0, Some(200.0)), 200.0, "not past its end");
        assert_eq!(played_by_now(10.0, 1e10, 1.0, None), 10.0, "one that never said when");
    }

    #[test]
    fn the_player_is_known_by_its_name_or_by_being_the_only_one_heard() {
        let v = |exe: &str, sounding| crate::shell::mixer::Voice { exe: exe.into(), level: 100, muted: false, sounding, sent: None };
        let all = [v("C:\\g\\Game.exe", true), v("C:\\s\\Spotify.exe", false)];
        assert_eq!(player_of("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", &all).as_deref(), Some("C:\\s\\Spotify.exe"));
        assert_eq!(player_of("F0DC299D809B9700", &all).as_deref(), Some("C:\\g\\Game.exe"), "a browser's number: the one that is heard");
        assert_eq!(player_of("F0DC299D809B9700", &[all[0].clone(), v("C:\\z\\zen.exe", true)]), None, "two are heard: nobody's guess");
    }
}
