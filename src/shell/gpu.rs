//! Hardware Direct3D 11 plus DirectComposition, or nothing at all.
//!
//! Three facts here were each paid for by a measurement and none of them is negotiable:
//!
//! * **No WARP fallback.** `D3D_DRIVER_TYPE_HARDWARE` and no second attempt. A manager
//!   whose curtain runs on the software rasteriser is a manager that stutters on every
//!   scroll, and half-working is the one outcome the spec refuses (user story 53).
//!   Failure is a message box, a diagnostic file in `.\data\`, and exit.
//! * **`SystemRoot` must be in the environment.** Without it `D3D11CreateDevice` returns
//!   `DXGI_ERROR_UNSUPPORTED` for a hardware device - and `DCompositionCreateDevice`
//!   still returns `S_OK`, so "DirectComposition came up" proves nothing (issue 06).
//!   The check is here, before the call, so the diagnostic names the cause instead of
//!   an HRESULT.
//! * **The window is `WS_EX_NOREDIRECTIONBITMAP`.** The curtain has no redirection
//!   surface at all; everything it shows is either composed content or a DWM thumbnail.
//!
//! The overlay's *shape* - `WS_POPUP` - is load-bearing too, but that belongs to the
//! window, not the device, and lives in `src/shell/curtain.rs`.
//!
//! **Direct2D hangs off this same device and nothing else** (ticket 16). The `IDXGIDevice`
//! the composition device was already made from becomes an `ID2D1Device` and then one
//! device context, and the back buffer of each swap chain becomes an `ID2D1Bitmap1` on
//! it. There is no second device, no second swap chain and no second event loop: the
//! `BGRA_SUPPORT` flag five lines below is the whole of the prerequisite, and it was
//! already there. The drawing vocabulary that rides on the context is
//! [`crate::shell::paint`].

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED,
};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11Texture2D, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1,
    DXGI_CREATE_FACTORY_FLAGS, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG,
    DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

use crate::shell::paint::Kit;

/// Dropping this file into `.\data\` makes the next start behave as if the machine had
/// no hardware D3D11 at all. It is the only way to exercise the refusal path on a
/// machine whose GPU works, and it is how the acceptance for user story 53 is taken.
pub const NO_GPU_SENTINEL: &str = "no-gpu";

/// Where the diagnostic goes when the device cannot be had.
pub const FAILURE_FILE: &str = "gpu-failure.txt";

/// The device, kept alive for the life of the process. Everything the curtain draws
/// hangs off it.
pub struct Gpu {
    device: ID3D11Device,
    factory: IDXGIFactory2,
    composition: IDCompositionDevice,
    /// **The one thing that draws.** Everything the program shows goes through this, and
    /// the D3D11 immediate context is not kept at all any more - it existed for the one
    /// `ClearRenderTargetView` that the kit replaced.
    pub kit: Kit,
    pub feature_level: D3D_FEATURE_LEVEL,
    /// What [`raise_gpu_priority`] was granted, for the start-up log line.
    pub priority: String,
}

/// **The renderer jumps the GPU queue of a foreground game.** Windows boosts the
/// foreground process on the GPU; with CS2 in front, every curtain frame of ours waited
/// 0.6-2.4 s behind the game's work (beat `avg work 654460`, `max 2415315` us, log
/// 2026-12-10) while the game itself ran smooth. OBS answers the same starvation the same
/// way: the process class first (realtime needs the elevation NiriWin usually runs
/// with, so high is the fallback), then the device's own priority on top of it.
fn raise_gpu_priority(dxgi: &IDXGIDevice) -> String {
    use windows::Wdk::Graphics::Direct3D::{
        D3DKMTSetProcessSchedulingPriorityClass, D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH,
        D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    let set = |class| unsafe { D3DKMTSetProcessSchedulingPriorityClass(GetCurrentProcess(), class) }.is_ok();
    let class = match () {
        _ if set(D3DKMT_SCHEDULINGPRIORITYCLASS_REALTIME) => "realtime",
        _ if set(D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH) => "high",
        _ => "normal (refused)",
    };
    let thread = match unsafe { dxgi.SetGPUThreadPriority(7) } {
        Ok(()) => "7".to_string(),
        Err(e) => format!("0 ({e})"),
    };
    format!("gpu priority class {class}, device {thread}")
}

impl Gpu {
    /// Hardware or an error. There is deliberately no second attempt with any other
    /// driver type: see the module comment.
    pub fn create(dir: &Path) -> Result<Gpu, String> {
        if dir.join(NO_GPU_SENTINEL).exists() {
            let _ = std::fs::remove_file(dir.join(NO_GPU_SENTINEL));
            return Err("simulated by the no-gpu sentinel in .\\data\\".into());
        }
        // Checked before the call so the diagnostic can name the cause. A stripped
        // environment fails hardware device creation while DirectComposition still
        // reports success, which is the one failure that looks like a working stack.
        if std::env::var_os("SystemRoot").is_none() {
            return Err(
                "SystemRoot is missing from this process's environment - hardware D3D11 \
                 cannot be created without it (issue 06). Whatever launched NiriWin \
                 built a cut-down environment; it must inherit the normal one."
                    .into(),
            );
        }
        unsafe {
            let mut device: Option<ID3D11Device> = None;
            let mut feature_level = D3D_FEATURE_LEVEL::default();
            // **No worker threads of the driver's**: NVIDIA's keeps one a logical processor (50 here) and hands
            // them every command list. Frames this small cost less drawn where they are made: a third fewer
            // cycles a frame, 10 MB and 170 handles less (`examples/soak.rs`, docs/performance.md section 9).
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                Some(&mut feature_level),
                None,
            )
            .map_err(|e| format!("D3D11CreateDevice(HARDWARE) failed: {e}"))?;
            let device = device.ok_or("D3D11CreateDevice returned no device")?;

            let dxgi: IDXGIDevice = device.cast().map_err(|e| format!("no IDXGIDevice: {e}"))?;
            let priority = raise_gpu_priority(&dxgi);
            let factory: IDXGIFactory2 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))
                .map_err(|e| format!("CreateDXGIFactory2 failed: {e}"))?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)
                .map_err(|e| format!("DCompositionCreateDevice failed: {e}"))?;

            // **The same device, seen as a 2D one.** Single-threaded, because every
            // surface of this program draws from the one renderer thread and the
            // multi-threaded factory buys a lock per call for nothing.
            let d2d: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;
            let d2d_device = d2d
                .CreateDevice(&dxgi)
                .map_err(|e| format!("ID2D1Factory1::CreateDevice failed: {e}"))?;
            let dc = d2d_device
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(|e| format!("CreateDeviceContext failed: {e}"))?;

            Ok(Gpu {
                device,
                factory,
                composition,
                kit: Kit::new(dc)?,
                feature_level,
                priority,
            })
        }
    }

    /// One composed surface bound to one overlay window. `what` is the surface's name in
    /// the rest census ([`rest_census`]) and nowhere else - it is a label, not an
    /// identity, and two windows of the same kind share it deliberately.
    pub fn surface(&self, what: Kind, hwnd: HWND, w: i32, h: i32) -> Result<Surface, String> {
        unsafe {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: w.max(1) as u32,
                Height: h.max(1) as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: BUFFERS as u32,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let swap = self
                .factory
                .CreateSwapChainForComposition(&self.device, &desc, None)
                .map_err(|e| format!("CreateSwapChainForComposition failed: {e}"))?;
            let target = self
                .composition
                .CreateTargetForHwnd(hwnd, true)
                .map_err(|e| format!("CreateTargetForHwnd failed: {e}"))?;
            let visual = self
                .composition
                .CreateVisual()
                .map_err(|e| format!("CreateVisual failed: {e}"))?;
            visual
                .SetContent(&swap)
                .map_err(|e| format!("SetContent failed: {e}"))?;
            target
                .SetRoot(&visual)
                .map_err(|e| format!("SetRoot failed: {e}"))?;
            self.composition
                .Commit()
                .map_err(|e| format!("Commit failed: {e}"))?;
            Ok(Surface {
                swap,
                what,
                fresh: std::sync::atomic::AtomicU8::new(BUFFERS),
                _target: target,
                visual,
            })
        }
    }

    /// **One frame on one surface, drawn and presented.** The surface starts as nothing -
    /// premultiplied alpha of zero, which on a DirectComposition swap chain is a hole -
    /// and `draw` puts on it whatever that surface is. A surface that is nothing but a
    /// hole passes a closure that draws nothing, which is the curtain, and which is
    /// exactly the `ClearRenderTargetView` this replaced.
    ///
    /// `dpi` is the **window's**, and it is the only place a physical number enters: from
    /// here on every number the kit takes is logical.
    ///
    /// The `Present(1, ...)` wait is what paces the whole animation loop at the monitor's
    /// refresh rate - measured at 125-129 fps on the issue `09` bench - so there is no
    /// frame timer anywhere.
    pub fn draw(
        &self,
        surface: &Surface,
        dpi: u32,
        draw: impl FnOnce(&Kit),
    ) -> Result<(), String> {
        unsafe {
            // Once per frame and not once per surface: a flip-model chain hands out a
            // different back buffer after every present, so a bitmap kept across frames
            // would be drawing on the one being scanned out.
            let back: IDXGISurface = surface
                .swap
                .GetBuffer(0)
                .map_err(|e| format!("GetBuffer failed: {e}"))?;
            let target = self.kit.bitmap_for(&back, dpi)?;
            self.kit.frame(&target, dpi, draw)?;
            surface
                .swap
                .Present(1, Default::default())
                .ok()
                .map_err(|e| format!("Present failed: {e}"))?;
            count_present(surface.what);
            self.composition
                .Commit()
                .map_err(|e| format!("Commit failed: {e}"))?;
        }
        Ok(())
    }

    /// [`Gpu::draw`] for a surface that is mostly nothing: clears only what its buffer still
    /// holds (`fp`), and presents only what moved. `draw` returns the rectangles it painted in.
    pub fn draw_partial(
        &self,
        surface: &Surface,
        dpi: u32,
        fp: &mut crate::model::repaint::Footprints,
        draw: impl FnOnce(&Kit) -> Vec<crate::model::frame::Box2>,
    ) -> Result<(), String> {
        unsafe {
            let back: IDXGISurface = surface
                .swap
                .GetBuffer(0)
                .map_err(|e| format!("GetBuffer failed: {e}"))?;
            let target = self.kit.bitmap_for(&back, dpi)?;
            // A buffer not yet drawn since the chain was made or resized holds nothing known:
            // it is cleared and presented whole - DXGI refuses dirty rects on a chain's first
            // present.
            let fresh = surface.fresh.load(std::sync::atomic::Ordering::Relaxed);
            let stale = fp.stale().to_vec();
            let now = self.kit.frame_in(&target, dpi, (fresh == 0).then_some(&stale[..]), draw)?;
            self.present_dirty(surface, fp, now)
        }
    }

    /// The D3D11 device, for the skins' painter ([`crate::shell::skin`]).
    pub fn device(&self) -> &ID3D11Device {
        &self.device
    }

    /// [`Gpu::draw_partial`] for a frame a shader makes: `draw` is given the back buffer and the
    /// rectangles to empty (`None`: all of it), and returns the rectangles it painted in.
    pub fn draw_shaded(
        &self,
        surface: &Surface,
        fp: &mut crate::model::repaint::Footprints,
        draw: impl FnOnce(&ID3D11Texture2D, Option<&[crate::model::frame::Box2]>) -> Result<Vec<crate::model::frame::Box2>, String>,
    ) -> Result<(), String> {
        let back: ID3D11Texture2D = unsafe { surface.swap.GetBuffer(0) }.map_err(|e| format!("GetBuffer failed: {e}"))?;
        let fresh = surface.fresh.load(Ordering::Relaxed);
        let stale = fp.stale().to_vec();
        let now = draw(&back, (fresh == 0).then_some(&stale[..]))?;
        self.present_dirty(surface, fp, now)
    }

    /// [`Gpu::draw_shaded`] where nothing but `on` changes, and the buffer about to be drawn holds the rest
    /// already: what `draw` makes there is all that is presented. Whole pixels, inside the surface.
    pub fn draw_shaded_in(&self, surface: &Surface, on: &[crate::model::frame::Box2], draw: impl FnOnce(&ID3D11Texture2D) -> Result<(), String>) -> Result<(), String> {
        let back: ID3D11Texture2D = unsafe { surface.swap.GetBuffer(0) }.map_err(|e| format!("GetBuffer failed: {e}"))?;
        draw(&back)?;
        self.present(surface, on.iter().map(|on| windows::Win32::Foundation::RECT { left: on.l as i32, top: on.t as i32, right: on.r as i32, bottom: on.b as i32 }).collect())
    }

    /// Present what was just painted in `now`, and what the buffer before it held, as the dirty part.
    fn present_dirty(&self, surface: &Surface, fp: &mut crate::model::repaint::Footprints, now: Vec<crate::model::frame::Box2>) -> Result<(), String> {
        use windows::Win32::Foundation::RECT;
        let fresh = surface.fresh.load(Ordering::Relaxed);
        unsafe {
            let desc = surface.swap.GetDesc1().map_err(|e| format!("GetDesc1 failed: {e}"))?;
            let (bw, bh) = (desc.Width as i32, desc.Height as i32);
            // A footprint grown past the buffer's edge is cut to it: DXGI refuses a rect outside.
            let dirty: Vec<RECT> = fp
                .done(now)
                .iter()
                .map(|b| RECT {
                    left: (b.l.floor() as i32).clamp(0, bw),
                    top: (b.t.floor() as i32).clamp(0, bh),
                    right: (b.r.ceil() as i32).clamp(0, bw),
                    bottom: (b.b.ceil() as i32).clamp(0, bh),
                })
                .filter(|r| r.right > r.left && r.bottom > r.top && fresh == 0)
                .collect();
            if fresh > 0 {
                surface.fresh.store(fresh - 1, std::sync::atomic::Ordering::Relaxed);
            }
            self.present(surface, dirty)
        }
    }

    fn present(&self, surface: &Surface, mut dirty: Vec<windows::Win32::Foundation::RECT>) -> Result<(), String> {
        use windows::Win32::Graphics::Dxgi::DXGI_PRESENT_PARAMETERS;
        unsafe {
            // Nothing painted, or a fresh buffer: present it whole rather than as an empty list.
            let params = DXGI_PRESENT_PARAMETERS {
                DirtyRectsCount: dirty.len() as u32,
                pDirtyRects: if dirty.is_empty() { std::ptr::null_mut() } else { dirty.as_mut_ptr() },
                ..Default::default()
            };
            surface
                .swap
                .Present1(1, Default::default(), &params)
                .ok()
                .map_err(|e| format!("Present failed: {e}"))?;
            count_present(surface.what);
            self.composition
                .Commit()
                .map_err(|e| format!("Commit failed: {e}"))?;
        }
        Ok(())
    }
}

/// One overlay window's composed content.
/// The swap chain's buffer count; each is cleared and presented whole once after a (re)size.
const BUFFERS: u8 = 2;

pub struct Surface {
    swap: IDXGISwapChain1,
    what: Kind,
    /// Buffers not yet drawn whole since the chain was made or resized.
    fresh: std::sync::atomic::AtomicU8,
    _target: IDCompositionTarget,
    visual: IDCompositionVisual,
}

// ------------------------------------------------------------- the rest census
//
// **"Zero presents later than a second after the last event, minus one per minute
// for a visible bar"** (`spec.md` §8, live check 1 of ticket `look/32`). The
// invariant is about all six surfaces on one clock, so it is counted here - the one
// place a `Present` happens - rather than once per surface module, and the exception
// is identified **by its surface** rather than forgiven by a threshold: after a rest
// the bar's late count is the number of minutes and every other surface's is zero.
//
// This is the spike's bench counter, kept: two `u64`s per surface and one timestamp,
// read on demand through the refusal dump. There is no timer, no poll and no env
// switch, because a measurement that had to wake the thread would disturb the very
// thing it measures.

/// The five surfaces, and the whole of what the census distinguishes.
#[derive(Copy, Clone, PartialEq, Eq)]
pub enum Kind {
    Curtain,
    Ring,
    Bar,
    TabStrip,
    Overview,
    /// The Frame shell's picture (ADR 0009).
    Frame,
    /// The one menu window (ADR 0026).
    Menu,
}

impl Kind {
    const ALL: [Kind; 7] = [
        Kind::Curtain,
        Kind::Ring,
        Kind::Bar,
        Kind::TabStrip,
        Kind::Overview,
        Kind::Frame,
        Kind::Menu,
    ];

    const fn name(self) -> &'static str {
        match self {
            Kind::Curtain => "curtain",
            Kind::Ring => "ring",
            Kind::Bar => "bar",
            Kind::TabStrip => "tab-strip",
            Kind::Overview => "overview",
            Kind::Frame => "frame",
            Kind::Menu => "menu",
        }
    }
}

/// Presents, and presents that happened more than a second after the last event, one
/// pair per [`Kind`] in `Kind::ALL` order.
static PRESENTS: [AtomicU64; 7] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];
static LATE: [AtomicU64; 7] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

/// Milliseconds of process uptime at the last event, and at the last present counted
/// as late. Uptime rather than wall time so a clock change cannot make a frame look
/// early, and a plain `u64` rather than an `Instant` so both live in an atomic.
static LAST_EVENT_MS: AtomicU64 = AtomicU64::new(0);
static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn uptime_ms() -> u64 {
    STARTED.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

/// **Something happened.** Called from the one door into the renderer
/// ([`crate::shell::curtain`]'s command queue), which is also the only way a present
/// can be asked for: everything else the renderer does is a spring already in flight,
/// the minute clock, or the caret.
pub fn note_event() {
    LAST_EVENT_MS.store(uptime_ms(), Ordering::Relaxed);
}

fn count_present(what: Kind) {
    let i = what as usize;
    PRESENTS[i].fetch_add(1, Ordering::Relaxed);
    if uptime_ms().saturating_sub(LAST_EVENT_MS.load(Ordering::Relaxed)) > 1_000 {
        LATE[i].fetch_add(1, Ordering::Relaxed);
    }
}

/// The census as text, for the on-demand diagnostic dump. Cumulative since start:
/// the run is "leave it alone for N minutes, then dump", and the reading is `late`.
pub fn rest_census() -> String {
    let quiet = uptime_ms().saturating_sub(LAST_EVENT_MS.load(Ordering::Relaxed));
    let mut out = format!(
        "# presents per surface, and presents later than 1 s after the last event\n\
         # up {} s, quiet for the last {} s; only the bar may be late, once a minute\n",
        uptime_ms() / 1000,
        quiet / 1000
    );
    for k in Kind::ALL {
        let i = k as usize;
        out.push_str(&format!(
            "{:>10}  {:>8} presents  {:>6} late\n",
            k.name(),
            PRESENTS[i].load(Ordering::Relaxed),
            LATE[i].load(Ordering::Relaxed),
        ));
    }
    out
}

impl Surface {
    /// Show this surface's picture over `w` by `h` pixels, whatever its own size: a flat colour
    /// needs one. Lands with the next draw's commit.
    pub fn stretch(&self, w: i32, h: i32) -> Result<(), String> {
        let d = unsafe { self.swap.GetDesc1() }.map_err(|e| format!("GetDesc1 failed: {e}"))?;
        let by = windows_numerics::Matrix3x2 { M11: w as f32 / d.Width as f32, M22: h as f32 / d.Height as f32, ..Default::default() };
        unsafe { self.visual.SetTransform2(&by) }.map_err(|e| format!("SetTransform failed: {e}"))
    }

    /// Whether a buffer of it was not drawn yet.
    pub fn is_fresh(&self) -> bool {
        self.fresh.load(std::sync::atomic::Ordering::Relaxed) > 0
    }

    /// Its buffers were drawn by another way than the next: they are cleared and presented whole.
    pub fn forget(&self) {
        self.fresh.store(BUFFERS, std::sync::atomic::Ordering::Relaxed);
    }

    /// The work area changed under us - a taskbar moved, a monitor rescaled.
    pub fn resize(&self, w: i32, h: i32) -> Result<(), String> {
        unsafe {
            self.swap
                .ResizeBuffers(
                    0,
                    w.max(1) as u32,
                    h.max(1) as u32,
                    DXGI_FORMAT_UNKNOWN,
                    DXGI_SWAP_CHAIN_FLAG(0),
                )
                .map_err(|e| format!("ResizeBuffers failed: {e}"))?;
        }
        self.fresh.store(BUFFERS, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

/// The one thing to do when there is no hardware device: say so where the user will see
/// it, write it down where it can be read later, and stop. No degraded mode exists.
pub fn refuse_to_start(dir: &Path, reason: &str) -> ! {
    let text = format!(
        "NiriWin needs a hardware Direct3D 11 device and did not get one.\r\n\
         There is no software fallback by design: a curtain on WARP stutters, and a\r\n\
         half-working window manager is worse than none.\r\n\r\n\
         reason: {reason}\r\n\
         SystemRoot: {}\r\n\
         exe: {}\r\n",
        std::env::var("SystemRoot").unwrap_or_else(|_| "<missing>".into()),
        std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "<unknown>".into()),
    );
    let path = dir.join(FAILURE_FILE);
    let _ = std::fs::write(&path, text.replace("\r\n", "\n"));

    let body: Vec<u16> = format!(
        "{text}\nWritten to {}\n\nNiriWin will now exit.",
        path.display()
    )
    .encode_utf16()
    .chain(std::iter::once(0))
    .collect();
    let title: Vec<u16> = "NiriWin - no hardware Direct3D 11"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(
            None,
            windows::core::PCWSTR(body.as_ptr()),
            windows::core::PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
    std::process::exit(2);
}
