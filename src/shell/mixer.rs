//! **How loud each program is, and where the sound goes**: the audio sessions of the default output, one
//! voice to a program (its helper processes are the same executable), and the outputs there are to choose
//! from. On the caller's thread, which has COM ([`crate::shell::sources::thread_init`]).

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::model::automation::Hushed;
use windows::core::{Interface, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eConsole, eRender, AudioSessionStateExpired, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};

/// One program's sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Voice {
    /// Its executable's path.
    pub exe: String,
    /// 0 to 100, of the output's own level.
    pub level: u32,
    pub muted: bool,
    /// Heard within the last seconds.
    pub sounding: bool,
    /// The output it was sent to by itself, by its id; read while a menu is up.
    pub sent: Option<String>,
}

impl Voice {
    pub fn is(&self, exe: &str) -> bool {
        self.exe.eq_ignore_ascii_case(exe)
    }
}

/// An output: what the system names it by, what a person does, whether the sound goes there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub chosen: bool,
}

/// A pause between two words is not silence: a mark that blinks says less than one that stays.
const HOLD: Duration = Duration::from_secs(5);

thread_local! {
    static HEARD: RefCell<HashMap<String, Instant>> = RefCell::default();
}

/// One session of a program: its volume, how loud it is now, its process, and the name the system has for it.
struct Session<'a> {
    volume: &'a ISimpleAudioVolume,
    peak: f32,
    pid: u32,
    control: &'a IAudioSessionControl2,
}

/// `f` for every live session, with its program, of every output there is: a program may have been sent to one
/// that is not everyone's.
fn each(mut f: impl FnMut(String, &Session)) -> Option<()> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let all = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
        for i in 0..all.GetCount().ok()? {
            let _ = all.Item(i).ok().and_then(|d| each_on(&d, &mut f));
        }
    }
    Some(())
}

fn each_on(output: &windows::Win32::Media::Audio::IMMDevice, f: &mut impl FnMut(String, &Session)) -> Option<()> {
    let own = std::process::id();
    unsafe {
        let manager: IAudioSessionManager2 = output.Activate(CLSCTX_ALL, None).ok()?;
        let list = manager.GetSessionEnumerator().ok()?;
        for i in 0..list.GetCount().ok()? {
            let Ok(c) = list.GetSession(i) else { continue };
            let Ok(control) = c.cast::<IAudioSessionControl2>() else { continue };
            let pid = control.GetProcessId().unwrap_or(0);
            // The system's own sounds are process 0.
            if pid == 0 || pid == own || c.GetState().is_ok_and(|s| s == AudioSessionStateExpired) {
                continue;
            }
            let (Ok(v), Some(exe)) = (c.cast::<ISimpleAudioVolume>(), crate::shell::sources::exe_of_pid(pid)) else { continue };
            f(exe, &Session { volume: &v, peak: c.cast::<IAudioMeterInformation>().and_then(|m| m.GetPeakValue()).unwrap_or(0.0), pid, control: &control });
        }
    }
    Some(())
}

/// The programs with a sound of their own; of a program with several sessions the loudest setting, muted
/// when all are.
pub fn voices() -> Vec<Voice> {
    let mut out: Vec<Voice> = Vec::new();
    let policy = crate::shell::menu::is_open().then(policy).flatten();
    let _ = each(|exe, &Session { volume: v, peak, pid, .. }| {
        let sent = || policy.as_ref().and_then(|p| p.sent(pid));
        let level = (unsafe { v.GetMasterVolume() }.unwrap_or(1.0) * 100.0).round() as u32;
        let muted = unsafe { v.GetMute() }.is_ok_and(|m| m.as_bool());
        let sounding = HEARD.with(|h| {
            let mut h = h.borrow_mut();
            if peak > 1e-4 {
                h.insert(exe.clone(), Instant::now());
            }
            h.get(&exe).is_some_and(|t| t.elapsed() < HOLD)
        });
        match out.iter_mut().find(|o| o.exe == exe) {
            Some(o) => (o.level, o.muted, o.sounding) = (o.level.max(level), o.muted && muted, o.sounding || sounding),
            None => out.push(Voice { exe, level, muted, sounding, sent: sent() }),
        }
    });
    out.sort_by(|a, b| a.exe.cmp(&b.exe));
    out
}

/// Every session of the program at `exe` set to `level`, muted or not.
pub fn set(exe: &str, level: Option<u32>, muted: Option<bool>) {
    let _ = each(|e, &Session { volume: v, .. }| {
        if e.eq_ignore_ascii_case(exe) {
            unsafe {
                if let Some(l) = level {
                    let _ = v.SetMasterVolume(l.min(100) as f32 / 100.0, std::ptr::null());
                }
                if let Some(m) = muted {
                    let _ = v.SetMute(m, std::ptr::null());
                }
            }
        }
    });
}

/// **The programs heard only in front** (names as [`crate::model::automation::name_of`] has them, and whether
/// each is behind now): what [`Hushed`] says of each of their sessions is done. One in `state` that is not among
/// `held` is let go: it gets its voice back.
pub fn hush(held: &[(String, bool)], state: &mut HashMap<String, Hushed>) {
    for (n, _) in held {
        state.entry(n.clone()).or_default();
    }
    let behind = |n: &str| held.iter().any(|(e, b)| e == n && *b);
    let mut there = Vec::new();
    let _ = each(|exe, s| {
        let name = crate::model::automation::name_of(&exe);
        let Some(h) = state.get_mut(&name) else { return };
        let Ok(id) = (unsafe { s.control.GetSessionInstanceIdentifier() }) else { return };
        let session = unsafe { id.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(id.0 as *const _)) };
        let muted = unsafe { s.volume.GetMute() }.is_ok_and(|m| m.as_bool());
        if let Some(m) = h.see(&session, muted, behind(&name)) {
            let _ = unsafe { s.volume.SetMute(m, std::ptr::null()) };
        }
        there.push(name);
    });
    state.retain(|n, h| {
        let any = there.contains(n);
        h.settle(any, behind(n)) && !(any && !held.iter().any(|(e, _)| e == n))
    });
}

/// The system's own door to where one program's sound goes, documented for nobody: what Windows' volume mixer
/// itself goes through. Only the two methods used are spelled out; the twenty-two before them hold their place
/// (three are `IInspectable`'s).
#[windows::core::interface("ab3d4648-e242-459f-b02f-541c70306324")]
unsafe trait IAudioPolicyConfig: windows::core::IUnknown {
    unsafe fn i0(&self) -> HRESULT;
    unsafe fn i1(&self) -> HRESULT;
    unsafe fn i2(&self) -> HRESULT;
    unsafe fn m0(&self) -> HRESULT;
    unsafe fn m1(&self) -> HRESULT;
    unsafe fn m2(&self) -> HRESULT;
    unsafe fn m3(&self) -> HRESULT;
    unsafe fn m4(&self) -> HRESULT;
    unsafe fn m5(&self) -> HRESULT;
    unsafe fn m6(&self) -> HRESULT;
    unsafe fn m7(&self) -> HRESULT;
    unsafe fn m8(&self) -> HRESULT;
    unsafe fn m9(&self) -> HRESULT;
    unsafe fn m10(&self) -> HRESULT;
    unsafe fn m11(&self) -> HRESULT;
    unsafe fn m12(&self) -> HRESULT;
    unsafe fn m13(&self) -> HRESULT;
    unsafe fn m14(&self) -> HRESULT;
    unsafe fn m15(&self) -> HRESULT;
    unsafe fn m16(&self) -> HRESULT;
    unsafe fn m17(&self) -> HRESULT;
    unsafe fn m18(&self) -> HRESULT;
    unsafe fn set_persisted(&self, pid: u32, flow: i32, role: i32, id: *mut core::ffi::c_void) -> HRESULT;
    unsafe fn get_persisted(&self, pid: u32, flow: i32, role: i32, id: *mut *mut core::ffi::c_void) -> HRESULT;
}

struct Policy(IAudioPolicyConfig);

/// How the door spells an output: its id between these.
const SPELLED: (&str, &str) = ("\\\\?\\SWD#MMDEVAPI#", "#{e6327cad-dcec-4949-ae8a-991e976a79d2}");

/// `None`: this Windows has no such door, and nobody is sent anywhere.
fn policy() -> Option<Policy> {
    let class = windows::core::HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
    unsafe { windows::Win32::System::WinRT::RoGetActivationFactory(&class) }.ok().map(Policy)
}

impl Policy {
    fn sent(&self, pid: u32) -> Option<String> {
        let mut raw = std::ptr::null_mut();
        unsafe { self.0.get_persisted(pid, eRender.0, eConsole.0, &mut raw) }.ok().ok()?;
        // The string is ours now.
        let long = unsafe { std::mem::transmute::<*mut core::ffi::c_void, windows::core::HSTRING>(raw) }.to_string();
        long.strip_prefix(SPELLED.0)?.strip_suffix(SPELLED.1).map(String::from)
    }

    fn send(&self, pid: u32, id: Option<&str>) {
        let long = id.map_or_else(windows::core::HSTRING::new, |id| windows::core::HSTRING::from(format!("{}{id}{}", SPELLED.0, SPELLED.1)));
        // Lent for the call: an empty string is a null one.
        let raw = unsafe { std::mem::transmute_copy::<windows::core::HSTRING, *mut core::ffi::c_void>(&long) };
        // Console and multimedia; calls keep to the output they were given.
        for role in 0..2 {
            let _ = unsafe { self.0.set_persisted(pid, eRender.0, role, raw) };
        }
    }
}

/// The sound of the program at `exe` goes to the output `id` from now on; Windows remembers it. `None`: where
/// everyone's does.
pub fn send_to(exe: &str, id: Option<&str>) {
    let Some(p) = policy() else { return };
    let mut pids = Vec::new();
    let _ = each(|e, s| {
        if e.eq_ignore_ascii_case(exe) && !pids.contains(&s.pid) {
            pids.push(s.pid);
        }
    });
    pids.into_iter().for_each(|pid| p.send(pid, id));
}

/// The outputs that are there now.
pub fn outputs() -> Vec<Output> {
    let id_of = |d: &windows::Win32::Media::Audio::IMMDevice| unsafe {
        let p = d.GetId().ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s
    };
    let chosen = crate::shell::sources::endpoint(false).as_ref().and_then(id_of);
    let list = || unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let all = e.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE).ok()?;
        let one = |i| {
            let d = all.Item(i).ok()?;
            let name = d.OpenPropertyStore(STGM_READ).ok()?.GetValue(&PKEY_Device_FriendlyName).ok()?.to_string();
            let id = id_of(&d)?;
            Some(Output { chosen: Some(&id) == chosen.as_ref(), id, name })
        };
        Some((0..all.GetCount().ok()?).filter_map(one).collect())
    };
    list().unwrap_or_default()
}

/// The system's own door to the default output, which it documents for nobody: what every program that
/// switches outputs goes through. Only the method used is spelled out; the ten before it hold its place.
#[windows::core::interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: windows::core::IUnknown {
    unsafe fn m0(&self) -> HRESULT;
    unsafe fn m1(&self) -> HRESULT;
    unsafe fn m2(&self) -> HRESULT;
    unsafe fn m3(&self) -> HRESULT;
    unsafe fn m4(&self) -> HRESULT;
    unsafe fn m5(&self) -> HRESULT;
    unsafe fn m6(&self) -> HRESULT;
    unsafe fn m7(&self) -> HRESULT;
    unsafe fn m8(&self) -> HRESULT;
    unsafe fn m9(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}

/// The sound goes to the output `id`: music, calls and the system's own.
pub fn choose_output(id: &str) -> bool {
    const POLICY: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
    let id = windows::core::HSTRING::from(id);
    let Ok(p) = (unsafe { CoCreateInstance::<_, IPolicyConfig>(&POLICY, None, CLSCTX_ALL) }) else { return false };
    // Console, multimedia, communications.
    (eConsole.0..3).all(|role| unsafe { p.set_default_endpoint(PCWSTR(id.as_ptr()), role) }.is_ok())
}

/// A kernel streaming filter's own controls (`ks.h`).
#[windows::core::interface("28f54685-06fd-11d2-b27a-00a0c9223196")]
unsafe trait IKsControl: windows::core::IUnknown {
    unsafe fn property(&self, property: *const KsProperty, len: u32, data: *mut core::ffi::c_void, data_len: u32, returned: *mut u32) -> HRESULT;
}

#[repr(C)]
struct KsProperty {
    set: GUID,
    id: u32,
    flags: u32,
}

/// The Bluetooth sound device at `address` connected, or let go. Whether there is one.
pub fn bluetooth_audio(address: u64, on: bool) -> bool {
    use windows::Win32::Media::Audio::{eAll, IDeviceTopology, IPart, DEVICE_STATE_DISABLED, DEVICE_STATE_UNPLUGGED};
    // `KSPROPSETID_BtAudio`: 0 connects once, 1 lets go once; both are "read".
    const BT_AUDIO: GUID = GUID::from_u128(0x7FA06C40_B8F6_4C7E_8556_E8C33A12E54D);
    let ask = KsProperty { set: BT_AUDIO, id: if on { 0 } else { 1 }, flags: 1 };
    // The filter's path has the device's address in it.
    let mark = format!("{address:012x}");
    let mut found = false;
    let _ = (|| unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let all = e.EnumAudioEndpoints(eAll, windows::Win32::Media::Audio::DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_DISABLED.0 | DEVICE_STATE_UNPLUGGED.0)).ok()?;
        for i in 0..all.GetCount().ok()? {
            let filter = || {
                let t: IDeviceTopology = all.Item(i).ok()?.Activate(CLSCTX_ALL, None).ok()?;
                let part: IPart = t.GetConnector(0).ok()?.GetConnectedTo().ok()?.cast().ok()?;
                let id = part.GetTopologyObject().ok()?.GetDeviceId().ok()?;
                let path = id.to_string().ok()?;
                let d = path.to_lowercase().contains(&mark).then(|| e.GetDevice(PCWSTR(id.0)).ok()).flatten();
                CoTaskMemFree(Some(id.0 as *const _));
                d?.Activate::<IKsControl>(CLSCTX_ALL, None).ok()
            };
            if let Some(f) = filter() {
                let mut n = 0u32;
                found |= f.property(&ask, std::mem::size_of::<KsProperty>() as u32, std::ptr::null_mut(), 0, &mut n).is_ok();
            }
        }
        Some(())
    })();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read off this very machine: whatever it has, it has to make sense.
    #[test]
    fn the_machines_outputs_and_voices_are_read() {
        crate::shell::sources::thread_init();
        let (o, v) = (outputs(), voices());
        println!("{} outputs, {} voices", o.len(), v.len());
        assert!(o.iter().filter(|o| o.chosen).count() <= 1, "one output at most is the default");
        assert_eq!(o.iter().any(|o| o.chosen), crate::shell::sources::endpoint(false).is_some());
        assert!(o.iter().all(|o| !o.id.is_empty() && !o.name.is_empty()));
        assert!(v.iter().all(|v| v.level <= 100 && v.exe.to_lowercase().ends_with(".exe")));
        assert!(!bluetooth_audio(0x0000_DEAD_BEEF, true), "no such device");
    }

    /// Reads only: nobody's sound is sent anywhere by a test.
    #[test]
    fn where_a_programs_sound_goes_is_read_through_the_mixers_own_door() {
        crate::shell::sources::thread_init();
        let p = policy().expect("Windows 11 has the door");
        assert_eq!(p.sent(std::process::id()), None, "this program was sent nowhere");
    }

    #[test]
    fn the_busiest_programs_of_the_session_are_read() {
        crate::shell::sources::busiest(5);
        std::thread::sleep(std::time::Duration::from_millis(120));
        let top = crate::shell::sources::busiest(5);
        println!("{:?}", top.iter().map(|p| (p.cpu.round(), p.memory >> 20)).collect::<Vec<_>>());
        assert!(!top.is_empty() && top.iter().all(|p| p.memory > 0 && p.cpu <= 101.0));
    }
}
