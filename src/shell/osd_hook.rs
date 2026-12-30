//! **What makes the Frame's OSD drawer appear** (`.scratch/caelestia-shell/research-windows-shell.md`
//! §5.4-5.5): the default output's volume and mute changing (Core Audio's endpoint callback,
//! moved to the new default when it changes), a laptop panel's brightness changing (WMI
//! `WmiMonitorBrightnessEvent`; external monitors raise no event), and hiding Windows 11's own
//! volume and brightness flyout while ours shows.
//!
//! Changes we make ourselves ([`set_volume`], [`set_mute`]) carry our own event-context GUID
//! and raise no event: the slider being dragged needs no OSD.
//!
//! The flyout is hidden by moving Explorer's XAML island offscreen. That is runtime state of
//! another process: [`restore`] undoes it and must run on exit ([`stop`] calls it).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::core::{implement, GUID, PCWSTR};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::{
    eConsole, eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE,
};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OsdEvent {
    /// The default output's level, 0..1, and mute.
    Volume { level: f32, muted: bool },
    /// A built-in panel's brightness, percent.
    Brightness(u8),
}

/// Tags the volume changes we make, so their callbacks are recognised as ours.
const OURS: GUID = GUID::from_u128(0x6e1f_2a4b_9c3d_4e5f_8a7b_0c1d_2e3f_4a5b);

enum Msg {
    /// The default output changed: listen to the new one.
    Rebind,
    /// A volume event arrived: look for Windows' flyout and hide it, if asked to.
    Hunt,
    Set(Option<f32>, Option<bool>),
    Quit,
}

/// The running listeners: the audio thread's mailbox and the flag both threads stop on.
static RUNNING: Mutex<Option<(Sender<Msg>, Arc<AtomicBool>)>> = Mutex::new(None);

/// Starts listening; `on_event` runs on a system worker thread (post, do not paint).
pub fn start(on_event: fn(OsdEvent)) {
    stop();
    let (tx, rx) = channel();
    let quit = Arc::new(AtomicBool::new(false));
    *lock(&RUNNING) = Some((tx.clone(), quit.clone()));
    let _ = std::thread::Builder::new().name("osd-audio".into()).spawn(move || audio(on_event, tx, rx));
    let _ = std::thread::Builder::new().name("osd-brightness".into()).spawn(move || brightness(on_event, &quit));
}

/// Stops listening and gives Windows its flyout back.
pub fn stop() {
    if let Some((tx, quit)) = lock(&RUNNING).take() {
        quit.store(true, Ordering::Relaxed);
        let _ = tx.send(Msg::Quit);
    }
    restore();
}

/// The default output's level, 0..1, without raising our own OSD.
pub fn set_volume(level: f32) {
    set(Some(level.clamp(0.0, 1.0)), None);
}

pub fn set_mute(muted: bool) {
    set(None, Some(muted));
}

fn set(level: Option<f32>, mute: Option<bool>) {
    if crate::shell::bar_data::frozen() {
        return;
    }
    match lock(&RUNNING).as_ref() {
        Some((tx, _)) => {
            let _ = tx.send(Msg::Set(level, mute));
        }
        None => {
            let _ = std::thread::Builder::new().name("osd-set".into()).spawn(move || {
                crate::shell::sources::thread_init();
                if let Some(v) = endpoint_volume() {
                    apply(&v, level, mute);
                }
            });
        }
    }
}

fn apply(v: &IAudioEndpointVolume, level: Option<f32>, mute: Option<bool>) {
    unsafe {
        if let Some(l) = level {
            let _ = v.SetMasterVolumeLevelScalar(l, &OURS);
        }
        if let Some(m) = mute {
            let _ = v.SetMute(m, &OURS);
        }
    }
}

fn endpoint_volume() -> Option<IAudioEndpointVolume> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        e.GetDefaultAudioEndpoint(eRender, eConsole).ok()?.Activate(CLSCTX_ALL, None).ok()
    }
}

// --------------------------------------------------------------------------------- audio

#[implement(IAudioEndpointVolumeCallback)]
struct Volume {
    on_event: fn(OsdEvent),
    tx: Sender<Msg>,
}

impl IAudioEndpointVolumeCallback_Impl for Volume_Impl {
    fn OnNotify(&self, data: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let Some(d) = (unsafe { data.as_ref() }) else { return Ok(()) };
        if d.guidEventContext != OURS {
            (self.on_event)(OsdEvent::Volume { level: d.fMasterVolume, muted: d.bMuted.as_bool() });
            let _ = self.tx.send(Msg::Hunt);
        }
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct Devices {
    tx: Sender<Msg>,
}

impl IMMNotificationClient_Impl for Devices_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> windows::core::Result<()> {
        // Re-registering inside this callback is not allowed; the audio thread does it.
        if flow == eRender && role == eConsole {
            let _ = self.tx.send(Msg::Rebind);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &windows::Win32::Foundation::PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

fn audio(on_event: fn(OsdEvent), tx: Sender<Msg>, rx: Receiver<Msg>) {
    crate::shell::sources::thread_init();
    let Ok(e) = (unsafe { CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) }) else { return };
    let devices: IMMNotificationClient = Devices { tx: tx.clone() }.into();
    let callback: IAudioEndpointVolumeCallback = Volume { on_event, tx }.into();
    let _ = unsafe { e.RegisterEndpointNotificationCallback(&devices) };
    let bind = || {
        let v = endpoint_volume()?;
        unsafe { v.RegisterControlChangeNotify(&callback) }.ok()?;
        Some(v)
    };
    let mut bound = bind();
    // After a volume event Windows' flyout may take a moment to appear: look a few times.
    let mut hunts = 0;
    loop {
        let msg = if hunts > 0 { rx.recv_timeout(Duration::from_millis(150)) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match msg {
            Ok(Msg::Rebind) => {
                if let Some(v) = bound.take() {
                    let _ = unsafe { v.UnregisterControlChangeNotify(&callback) };
                }
                bound = bind();
            }
            Ok(Msg::Set(level, mute)) => {
                if let Some(v) = bound.as_ref() {
                    apply(v, level, mute);
                }
            }
            Ok(Msg::Hunt) => {
                hunts = 6;
                flyout::hide();
            }
            Err(RecvTimeoutError::Timeout) => {
                hunts -= 1;
                flyout::hide();
            }
            Ok(Msg::Quit) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    if let Some(v) = bound {
        let _ = unsafe { v.UnregisterControlChangeNotify(&callback) };
    }
    let _ = unsafe { e.UnregisterEndpointNotificationCallback(&devices) };
}

// ---------------------------------------------------------------------------- brightness

/// Waits on `WmiMonitorBrightnessEvent` (built-in panels only). Returns at once where the
/// class does not exist (a desktop with external monitors), which is "no brightness events".
fn brightness(on_event: fn(OsdEvent), quit: &AtomicBool) -> Option<()> {
    use windows::core::BSTR;
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Wmi::*;
    crate::shell::sources::thread_init();
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER).ok()?;
        let services = locator
            .ConnectServer(&BSTR::from("root\\wmi"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)
            .ok()?;
        let events = services
            .ExecNotificationQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
                WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY,
                None,
            )
            .ok()?;
        while !quit.load(Ordering::Relaxed) {
            let mut got = [None];
            let mut n = 0u32;
            // Half a second at a time, so `stop` is heard.
            let hr = events.Next(500, &mut got, &mut n);
            if hr.is_err() {
                return None;
            }
            if let (1, Some(obj)) = (n, got[0].take()) {
                let mut v = VARIANT::default();
                if obj.Get(windows::core::w!("Brightness"), 0, &mut v, None, None).is_ok() {
                    if let Ok(b) = u32::try_from(&v) {
                        (on_event)(OsdEvent::Brightness(b.min(100) as u8));
                        if let Some((tx, _)) = lock(&RUNNING).as_ref() {
                            let _ = tx.send(Msg::Hunt);
                        }
                    }
                }
            }
        }
        Some(())
    }
}

// -------------------------------------------------------------------------------- flyout

static SUPPRESS: AtomicBool = AtomicBool::new(false);

/// Hides Windows' own volume and brightness flyout from the next change on; off gives it
/// back at once.
pub fn suppress_system_osd(on: bool) {
    SUPPRESS.store(on, Ordering::Relaxed);
    if !on {
        restore();
    }
}

/// Gives Windows its flyout back exactly as it was. Safe to call any number of times; must
/// be called on exit.
pub fn restore() {
    flyout::restore();
}

mod flyout {
    use super::*;
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// The island we moved, and what to put back: its extended style, placement and visibility.
    struct Hidden {
        hwnd: isize,
        ex_style: isize,
        placement: WINDOWPLACEMENT,
        visible: bool,
    }

    static HIDDEN: Mutex<Option<Hidden>> = Mutex::new(None);

    /// Explorer's XAML island hosting the flyout: an island whose input site has a size. Not
    /// there until the flyout has shown once. Only a flyout-sized island qualifies, so Start or
    /// Quick Settings open at that moment are never taken for it.
    fn find() -> Option<HWND> {
        unsafe {
            let mut prev: Option<HWND> = None;
            loop {
                let island = FindWindowExW(None, prev, windows::core::w!("XamlExplorerHostIslandWindow"), PCWSTR::null()).ok()?;
                prev = Some(island);
                let Ok(bridge) = FindWindowExW(
                    Some(island),
                    None,
                    windows::core::w!("Windows.UI.Composition.DesktopWindowContentBridge"),
                    windows::core::w!("DesktopWindowXamlSource"),
                ) else {
                    continue;
                };
                let Ok(input) = FindWindowExW(Some(bridge), None, windows::core::w!("Windows.UI.Input.InputSite.WindowClass"), PCWSTR::null())
                else {
                    continue;
                };
                let mut r = RECT::default();
                if GetWindowRect(input, &mut r).is_err() || r == RECT::default() {
                    continue;
                }
                let mut ir = RECT::default();
                let _ = GetWindowRect(island, &mut ir);
                // The flyout is about 190 x 52 px at 100 %; Start and Quick Settings are far larger.
                let small = (ir.right - ir.left) < 800 && (ir.bottom - ir.top) < 300;
                if small {
                    return Some(island);
                }
            }
        }
    }

    pub(super) fn hide() {
        if !SUPPRESS.load(Ordering::Relaxed) {
            return;
        }
        let mut h = lock(&HIDDEN);
        unsafe {
            if h.as_ref().is_some_and(|x| !IsWindow(Some(HWND(x.hwnd as _))).as_bool()) {
                *h = None; // Explorer restarted
            }
            let hwnd = match h.as_ref() {
                Some(x) => HWND(x.hwnd as _),
                None => {
                    let Some(w) = find() else { return };
                    let mut placement = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                    let _ = GetWindowPlacement(w, &mut placement);
                    *h = Some(Hidden {
                        hwnd: w.0 as isize,
                        ex_style: GetWindowLongPtrW(w, GWL_EXSTYLE),
                        placement,
                        visible: IsWindowVisible(w).as_bool(),
                    });
                    w
                }
            };
            // Explorer may move it back each time it shows: applied again on every change.
            let ex = h.as_ref().map_or(0, |x| x.ex_style);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize);
            let _ = SetWindowPos(hwnd, None, -99999, -99999, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = ShowWindow(hwnd, SW_SHOWMINNOACTIVE);
        }
    }

    pub(super) fn restore() {
        let Some(x) = lock(&HIDDEN).take() else { return };
        let hwnd = HWND(x.hwnd as _);
        unsafe {
            if !IsWindow(Some(hwnd)).as_bool() {
                return;
            }
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, x.ex_style);
            let mut p = x.placement;
            p.showCmd = if x.visible { SW_SHOWNOACTIVATE.0 as u32 } else { SW_HIDE.0 as u32 };
            let _ = SetWindowPlacement(hwnd, &p);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
