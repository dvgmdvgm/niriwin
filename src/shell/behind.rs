//! **What moves behind the glass** (ADR 0019, decision 5): the windows under a panel, or under a band a
//! float was pulled beneath, live. Each window is captured by itself (`Windows.Graphics.Capture`), on the
//! card and never through memory: the shell is not in the picture it is made of, and need not be hidden
//! from recordings for it.
//!
//! It costs what changes. No glass over a window: no capture, no thread awake. A window that stands still
//! sends one frame. One that moves sends 60 a second at most, cut to the part the glass covers, and the
//! renderer makes the glass alone again ([`crate::shell::frame::behind_moved`]).
//!
//! One thread keeps the list - which windows, in what order - and looks at it four times a second while
//! there is glass over a window. Whatever Windows refuses here leaves the picture taken as the panel came
//! out ([`crate::shell::skin::look_under`]).

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

use windows::core::{Interface, BOOL};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::{Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D11::{ID3D11Multithread, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetLayeredWindowAttributes, GetShellWindow, GetWindowDisplayAffinity, GetWindowLongW, GetWindowThreadProcessId, IsWindowVisible,
    GWL_EXSTYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

use crate::model::frame::Box2;
use crate::model::ids::MonitorId;
use crate::shell::win;

/// How often the list is looked at while there is glass over a window.
const LOOK: Duration = Duration::from_millis(250);
/// The least between two frames of one window, 100 ns units: 60 a second, as all that is merely live.
const EVERY: i64 = 160_000;
/// More windows than this are never seen through one piece of glass.
const MOST: usize = 6;

/// The glass of one monitor, on the screen.
struct Want {
    monitor: MonitorId,
    glass: Vec<RECT>,
}

/// One window being captured. Its session ends with it.
struct Eye {
    monitor: MonitorId,
    hwnd: isize,
    /// How much of the window is captured, from its corner.
    size: SizeInt32,
    /// Where it stood when the list was last looked at, and how opaque it is.
    at: RECT,
    alpha: u8,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    last: Option<Direct3D11CaptureFrame>,
}

impl Drop for Eye {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// A window's newest picture, for the renderer. The frame is held while it is drawn from.
#[derive(Clone)]
pub struct Pane {
    pub key: isize,
    pub texture: ID3D11Texture2D,
    /// The window's corner on the monitor, px.
    pub at: (f32, f32),
    pub alpha: f32,
    _frame: Option<Direct3D11CaptureFrame>,
}

impl Pane {
    /// A picture made by hand (tests).
    pub fn of(key: isize, texture: ID3D11Texture2D, at: (f32, f32), alpha: f32) -> Pane {
        Pane { key, texture, at, alpha, _frame: None }
    }
}

/// WinRT's face of our device, an agile object: any thread may hold it.
#[derive(Clone)]
struct Device(IDirect3DDevice);
unsafe impl Send for Device {}

struct Door {
    wants: Vec<Want>,
    device: Option<Device>,
    started: bool,
}

static DOOR: Mutex<Door> = Mutex::new(Door { wants: Vec::new(), device: None, started: false });
static BELL: Condvar = Condvar::new();
/// Bottom first within a monitor. Never locked together with [`DOOR`].
static EYES: Mutex<Vec<Eye>> = Mutex::new(Vec::new());
static FIXED: Mutex<Option<Vec<Pane>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What [`panes`] answers instead of the screen's windows (tests).
pub fn fix(panes: Option<Vec<Pane>>) {
    *lock(&FIXED) = panes;
}

/// **The glass of `monitor`, whose corner is `origin`, stands at `glass`** (its px); none: nothing is watched
/// there. The render thread's, after each paint that moved it.
pub fn want(gpu: &crate::shell::gpu::Gpu, monitor: MonitorId, origin: (i32, i32), glass: &[Box2]) {
    let glass: Vec<RECT> = glass
        .iter()
        .map(|b| RECT { left: origin.0 + b.l.floor() as i32, top: origin.1 + b.t.floor() as i32, right: origin.0 + b.r.ceil() as i32, bottom: origin.1 + b.b.ceil() as i32 })
        .collect();
    let mut d = lock(&DOOR);
    if d.wants.iter().find(|w| w.monitor == monitor).map_or(glass.is_empty(), |w| w.glass == glass) {
        return;
    }
    d.wants.retain(|w| w.monitor != monitor);
    if !glass.is_empty() {
        if d.device.is_none() {
            // Refused: the picture taken as the panel came out is all there will be.
            let Ok(device) = device_of(gpu) else { return };
            d.device = Some(Device(device));
        }
        d.wants.push(Want { monitor, glass });
        if !std::mem::replace(&mut d.started, true) {
            let _ = std::thread::Builder::new().name("glass".into()).spawn(watch);
        }
    }
    BELL.notify_one();
}

/// A monitor went away, or its glass did.
pub fn forget(monitor: MonitorId) {
    lock(&DOOR).wants.retain(|w| w.monitor != monitor);
    BELL.notify_one();
}

fn device_of(gpu: &crate::shell::gpu::Gpu) -> windows::core::Result<IDirect3DDevice> {
    if !GraphicsCaptureSession::IsSupported()? {
        return Err(windows::core::Error::empty());
    }
    unsafe {
        // The frames come on threads of the system's.
        let _ = gpu.device().GetImmediateContext()?.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
        CreateDirect3D11DeviceFromDXGIDevice(&gpu.device().cast::<IDXGIDevice>()?)?.cast()
    }
}

/// **The newest picture of every window under `monitor`'s glass**, bottom first, each where it is now.
pub fn panes(monitor: MonitorId, origin: (i32, i32)) -> Vec<Pane> {
    if let Some(p) = lock(&FIXED).as_ref() {
        return p.clone();
    }
    lock(&EYES)
        .iter()
        .filter(|e| e.monitor == monitor)
        .filter_map(|e| {
            let frame = e.last.clone()?;
            let texture = unsafe { frame.Surface().ok()?.cast::<IDirect3DDxgiInterfaceAccess>().ok()?.GetInterface::<ID3D11Texture2D>().ok()? };
            let r = win::frame_bounds(hwnd(e.hwnd))?;
            Some(Pane { key: e.hwnd, texture, at: ((r.left - origin.0) as f32, (r.top - origin.1) as f32), alpha: e.alpha as f32 / 255.0, _frame: Some(frame) })
        })
        .collect()
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

/// The list's thread: asleep while no glass lies over anything.
fn watch() {
    crate::shell::quiet_thread();
    crate::shell::sources::thread_init();
    loop {
        let (wants, device) = {
            let mut d = lock(&DOOR);
            if d.wants.is_empty() {
                drop(d);
                // Out of the lock's reach: a session that closes waits for its handler.
                let gone = std::mem::take(&mut *lock(&EYES));
                drop(gone);
                d = lock(&DOOR);
                while d.wants.is_empty() {
                    d = BELL.wait(d).unwrap_or_else(|e| e.into_inner());
                }
            }
            (d.wants.iter().map(|w| Want { monitor: w.monitor, glass: w.glass.clone() }).collect::<Vec<_>>(), d.device.clone())
        };
        if let Some(Device(device)) = device {
            for w in &wants {
                look(w, &device);
            }
        }
        let gone: Vec<Eye> = lock(&EYES).extract_if(.., |e| !wants.iter().any(|w| w.monitor == e.monitor)).collect();
        drop(gone);
        let d = lock(&DOOR);
        let same = d.wants.len() == wants.len() && d.wants.iter().zip(&wants).all(|(a, b)| a.monitor == b.monitor && a.glass == b.glass);
        if same {
            drop(BELL.wait_timeout(d, LOOK));
        }
    }
}

/// One look at the windows under one monitor's glass: those that came are captured, those that went are not.
fn look(want: &Want, device: &IDirect3DDevice) {
    let under = under(&want.glass);
    let known: Vec<isize> = lock(&EYES).iter().filter(|e| e.monitor == want.monitor).map(|e| e.hwnd).collect();
    // Made outside the lock: it takes milliseconds, and the renderer reads what is behind it.
    let mut new: Vec<Eye> = under.iter().filter(|u| !known.contains(&u.0)).filter_map(|&(h, at, alpha)| open(want.monitor, h, at, alpha, reach(&want.glass, &at), device).ok()).collect();
    let fresh: Vec<GraphicsCaptureSession> = new.iter().map(|e| e.session.clone()).collect();
    let mut eyes = lock(&EYES);
    let before: Vec<(isize, RECT, u8)> = eyes.iter().filter(|e| e.monitor == want.monitor).map(|e| (e.hwnd, e.at, e.alpha)).collect();
    let mut old: Vec<Eye> = eyes.extract_if(.., |e| e.monitor == want.monitor).collect();
    old.append(&mut new);
    for &(h, at, alpha) in under.iter().rev() {
        let Some(i) = old.iter().position(|e| e.hwnd == h) else { continue };
        let mut e = old.swap_remove(i);
        (e.at, e.alpha) = (at, alpha);
        let size = reach(&want.glass, &at);
        if size.Width > e.size.Width || size.Height > e.size.Height {
            let size = SizeInt32 { Width: size.Width.max(e.size.Width), Height: size.Height.max(e.size.Height) };
            if e.pool.Recreate(device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).is_ok() {
                e.size = size;
            }
        }
        eyes.push(e);
    }
    let after: Vec<(isize, RECT, u8)> = eyes.iter().filter(|e| e.monitor == want.monitor).map(|e| (e.hwnd, e.at, e.alpha)).collect();
    drop(eyes);
    drop(old);
    // Outside the lock: the first frame's handler takes it.
    for s in fresh {
        let _ = s.StartCapture();
    }
    if before != after {
        crate::shell::frame::behind_moved(want.monitor);
    }
}

fn open(monitor: MonitorId, h: isize, at: RECT, alpha: u8, size: SizeInt32, device: &IDirect3DDevice) -> windows::core::Result<Eye> {
    let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(hwnd(h)) }?;
    let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)?;
    let session = pool.CreateCaptureSession(&item)?;
    // Each is of a newer Windows than the last, and none is needed: without the first there is a line round
    // the window, which no glass is worth.
    session.SetIsBorderRequired(false)?;
    let _ = session.SetIsCursorCaptureEnabled(false);
    let _ = session.SetMinUpdateInterval(TimeSpan { Duration: EVERY });
    pool.FrameArrived(&TypedEventHandler::<Direct3D11CaptureFramePool, windows::core::IInspectable>::new(move |pool, _| {
        let Some(pool) = pool.as_ref() else { return Ok(()) };
        {
            let mut eyes = lock(&EYES);
            let Some(e) = eyes.iter_mut().find(|e| e.hwnd == h && e.monitor == monitor && e.pool == *pool) else { return Ok(()) };
            // Given back before the next is taken: there are two.
            e.last = None;
            while let Ok(f) = pool.TryGetNextFrame() {
                e.last = Some(f);
            }
        }
        crate::shell::frame::behind_moved(monitor);
        Ok(())
    }))?;
    Ok(Eye { monitor, hwnd: h, size, at, alpha, pool, session, last: None })
}

fn meet(a: &RECT, b: &RECT) -> Option<RECT> {
    let r = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

/// How much of a window at `at` has to be captured, from its corner, for all of it that is under `glass`: a
/// capture is cut on the right and below, and what is cut is not copied.
fn reach(glass: &[RECT], at: &RECT) -> SizeInt32 {
    let (w, h) = glass.iter().filter_map(|g| meet(g, at)).fold((1, 1), |s, m| (s.0.max(m.right - at.left), s.1.max(m.bottom - at.top)));
    // In steps: a panel that grows on its spring is not a new pool each time.
    let up = |v: i32, most: i32| ((v + 63) / 64 * 64).min(most.max(1));
    SizeInt32 { Width: up(w, at.right - at.left), Height: up(h, at.bottom - at.top) }
}

/// Whether nothing of a window at `at` is to be seen through `glass` for one of the `solid` ones over it. Those
/// under a column's neighbours, its own hidden tabs, another program's leftovers: a frame of any is for nothing.
fn hidden(glass: &[RECT], at: &RECT, solid: &[RECT]) -> bool {
    glass.iter().filter_map(|g| meet(g, at)).all(|part| solid.iter().any(|s| meet(&part, s) == Some(part)))
}

/// The windows seen through `glass`, topmost first.
fn under(glass: &[RECT]) -> Vec<(isize, RECT, u8)> {
    struct Walk<'a> {
        glass: &'a [RECT],
        out: Vec<(isize, RECT, u8)>,
        solid: Vec<RECT>,
    }
    unsafe extern "system" fn visit(h: HWND, l: LPARAM) -> BOOL {
        let w = unsafe { &mut *(l.0 as *mut Walk) };
        if let Some((at, alpha, whole)) = seen(h) {
            if !hidden(w.glass, &at, &w.solid) {
                w.out.push((h.0 as isize, at, alpha));
                if whole {
                    w.solid.push(at);
                }
                if w.out.len() >= MOST || w.glass.iter().all(|g| w.solid.iter().any(|s| meet(g, s) == Some(*g))) {
                    return false.into();
                }
            }
        }
        true.into()
    }
    let mut w = Walk { glass, out: Vec::new(), solid: Vec::new() };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM(&mut w as *mut Walk as isize)) };
    w.out
}

/// Where a window that can be seen stands, how opaque it is, and whether nothing shows through it.
fn seen(h: HWND) -> Option<(RECT, u8, bool)> {
    unsafe {
        if !IsWindowVisible(h).as_bool() || h == GetShellWindow() || win::is_minimized(h) {
            return None;
        }
        let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // Of this program's own only its settings window is a thing on the desktop.
        if pid == std::process::id() && ex & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        let r = win::frame_bounds(h)?;
        if r.right - r.left < 8 || r.bottom - r.top < 8 || crate::shell::desktop::cloak(h).unwrap_or(0) != 0 {
            return None;
        }
        let mut affinity = 0;
        if GetWindowDisplayAffinity(h, &mut affinity).is_ok() && affinity != 0 {
            return None;
        }
        let (mut alpha, mut flags) = (255u8, LAYERED_WINDOW_ATTRIBUTES_FLAGS(0));
        let layered = ex & WS_EX_LAYERED.0 != 0;
        let told = layered && GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut flags)).is_ok() && flags.contains(LWA_ALPHA);
        if !told {
            alpha = 255;
        }
        (alpha > 8).then_some((r, alpha, ex & WS_EX_TRANSPARENT.0 == 0 && (!layered || told && alpha == 255)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_captured_no_further_than_the_glass_over_it() {
        let win = RECT { left: 100, top: 50, right: 2100, bottom: 1350 };
        let panel = RECT { left: 900, top: 0, right: 1300, bottom: 400 };
        let s = reach(&[panel], &win);
        assert_eq!((s.Width, s.Height), (1216, 384), "to the panel's far corner, in steps of 64");
        let s = reach(&[RECT { left: 0, top: 0, right: 5000, bottom: 5000 }], &win);
        assert_eq!((s.Width, s.Height), (2000, 1300), "and never past the window");
        assert!(meet(&panel, &RECT { left: 1300, top: 0, right: 1400, bottom: 90 }).is_none(), "touching is not under");
        // The strip starts a margin below the glass: what is under a column is hidden all the same.
        let below = RECT { left: 0, top: 60, right: 1500, bottom: 900 };
        assert!(hidden(&[panel], &below, &[win]) && !hidden(&[panel], &win, &[]) && !hidden(&[panel], &RECT { top: 40, ..below }, &[win]));
        assert!(hidden(&[panel], &RECT { left: 1300, top: 0, right: 1400, bottom: 90 }, &[]), "nor is what no glass is over");
    }
}
