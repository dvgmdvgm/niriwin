//! The curtain, in pixels: a borderless popup per monitor, sized to the **work area** and our own
//! bands round it, composed on the GPU, carrying a live DWM thumbnail of every participant.
//!
//! Five facts are load-bearing here. Every one of them was measured, and none may be
//! tidied away:
//!
//! * **`WS_POPUP`.** Chromium's occlusion tracker (and Firefox's port of it) does not
//!   count a popup-shaped window as an occluder at all - measured in issue `21` as the
//!   *only* discriminator, with `WS_OVERLAPPEDWINDOW` blanking every window underneath
//!   to 0 fps and taking more than six seconds to recover afterwards. An overlapped
//!   curtain would put every covered window to sleep, which is precisely the content
//!   the curtain exists to show. Regions and layered alpha are proven fallbacks, not
//!   requirements.
//! * **The work area, never the monitor.** The taskbar is outside the curtain, so it
//!   cannot blink during a scroll. Our own bands are inside: they are drawn over the curtain, and one
//!   sees the desktop slide through them.
//! * **Live DWM thumbnails.** Chosen by the user over frozen snapshots and over the
//!   hybrid across seven runs of the issue `09` bench. The price is that nothing can be
//!   drawn *over* a thumbnail with z-order control, which is why the insertion seam
//!   lives in a second overlay above this one.
//! * **Thumbnails are unregistered the moment the curtain comes down.** The curtain
//!   goes up hundreds of times a session; one forgotten `DwmUnregisterThumbnail` is a
//!   program that dies overnight (GlazeWM has that bug open).
//! * **DWM's vblank paces the loop** (`crate::model::beat`). `Present(1, ...)` on a
//!   composition swap chain waits for nothing and `DwmFlush` over-waits, so the loop reads
//!   the compositor's timing and sleeps to half a refresh before the vblank it aims at.
//!
//! The thread is its own because the animation must not share a clock with placement:
//! a 1 s rescan on the main thread would otherwise be a visible stutter, and pushing
//! thumbnail properties at refresh rate would compete with the write path.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{mpsc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF};
use windows::Win32::Graphics::Dwm::{
    DwmFlush, DwmGetCompositionTimingInfo, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
    DwmUpdateThumbnailProperties, DWM_THUMBNAIL_PROPERTIES, DWM_TIMING_INFO, DWM_TNP_OPACITY,
    DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE, DWM_TNP_VISIBLE,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::GetCapture;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, GetShellWindow, SWP_NOZORDER, GetWindowRect, MsgWaitForMultipleObjectsEx, PeekMessageW,
    PostThreadMessageW, SetLayeredWindowAttributes, SetWindowPos,
    IsWindowVisible, ShowWindow, TranslateMessage, GetWindow, GW_HWNDNEXT, HWND_NOTOPMOST, LWA_ALPHA, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE,
    QS_ALLINPUT, SWP_NOACTIVATE, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART,
    OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
    SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SW_HIDE, SW_SHOWNA, WS_EX_NOREDIRECTIONBITMAP,
};

use crate::model::config::CornerShape;
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::{Motion, OverlayHint, Participant};
use crate::model::beat;
use crate::model::spring::{Fade, HintGlide, Spring, ThumbGlide, ThumbLeave};
use crate::shell::gpu::{Gpu, Kind, Surface};
use crate::shell::motion::{self, Language, Rider};
use crate::shell::overview_scene::SceneTile;
use crate::shell::overview_ui::{self, Label, Picture};
use crate::shell::paint::{VAlign, Weight};
use crate::shell::{corners, monitors, overlay, zorder};
use crate::model::frame::Box2;
use crate::model::repaint::Footprints;
use crate::model::skin::Skin;
use crate::shell::dress::{self, Dress};
use crate::shell::tab_strip::{strip_plan, Content, StripSpec};

/// The insert hint's border, in DIP.
const SEAM_BORDER: f32 = 2.0;


// **`animates` and `set_animations` moved to [`crate::shell::motion`]** (ticket `look/17`):
// the mirror rule and the accessibility predicate are one home now, consulted by every
// mirror rather than copied into each one. The curtain is that module's first tenant and
// its own motion is unchanged by the move - what was a private `tuning(Motion)` here is
// now `motion::tuning(Rider::Mirror(motion))`, byte-for-byte the same two numbers.

/// How wide a stand-in may sit outside the curtain before it stops being drawn at all.
/// A column leaving the viewport slides out through the edge; past the edge there is
/// nothing to show.
const OFFSCREEN_SLACK: i32 = 8;

/// The most a first step makes up for ([`Live::lead`]): a raise that waited longer than this for a
/// device or a busy card starts late rather than halfway there.
const LEAD: Duration = Duration::from_millis(32);

/// The shortest frame the renderer will produce - 125 Hz, above every common panel.
const FRAME_CAP: Duration = Duration::from_micros(8_000);

static COMMANDS: Mutex<Vec<Command>> = Mutex::new(Vec::new());
/// **The renderer's own thread id**, and the address of its doorbell. Zero until
/// [`render_thread`] takes it, and a command pushed before then needs no ring: the
/// thread's very first pass drains the queue before it ever waits.
static RENDER_TID: AtomicU32 = AtomicU32::new(0);
static SETTLED: Mutex<Vec<MonitorId>> = Mutex::new(Vec::new());
/// Drag thumbnails whose flight into a slot has landed, for the model's `DragFlightSettled`.
static FLIGHTS: Mutex<Vec<WindowId>> = Mutex::new(Vec::new());
/// **The handover between a window and its picture**, both ways. `PICTURED`: windows whose drag
/// picture DWM has composed at least once - the pump hides a window only then, or the lift showed
/// a frame of bare desktop. `HIDDEN`: windows the pump holds at alpha 0 - a withdrawn picture stays
/// until its window is back, or the drop onto the layer left nothing on screen till the move loop ended.
static PICTURED: Mutex<Vec<WindowId>> = Mutex::new(Vec::new());
static HIDDEN: Mutex<Vec<WindowId>> = Mutex::new(Vec::new());
/// **The window the user is dragging right now**, or 0. While it is set the ring reads
/// that window's frame itself, every frame, instead of waiting for the model: a move
/// travels the whole observation and relayout before it becomes a hint, and during a
/// drag those arrive faster than they are answered - the ring trailed its window.
static FOLLOW: AtomicU64 = AtomicU64::new(0);

/// Registered and unregistered thumbnails since start. The difference is the leak, and
/// it is logged rather than asserted: the acceptance is "run N raise/lower cycles and
/// read the two numbers".
static REGISTERED: AtomicU64 = AtomicU64::new(0);
static UNREGISTERED: AtomicU64 = AtomicU64::new(0);
/// Frames presented, and stand-in updates DWM refused. A stand-in that is never pushed
/// is a hole in the curtain, and swallowing that error would make the hole unexplainable
/// - a refusal is normal only for a source window that has just died.
static FRAMES: AtomicU64 = AtomicU64::new(0);
static PUSH_FAILED: AtomicU64 = AtomicU64::new(0);

/// What the main thread asks the renderer for. Nothing here is a decision - every one
/// of these is a placement intent the model already emitted.
enum Command {
    Raise {
        monitor: MonitorId,
        /// Work area in device coordinates: x, y, w, h.
        work: (i32, i32, i32, i32),
        participants: Vec<Participant>,
        /// Whose stand-in the focus ring rides on for the length of this episode.
        focused: Option<WindowId>,
        /// Which movement this is, and therefore which pair of knobs the stand-ins
        /// spring on. Per episode, so a workspace switch landing on top of a scroll
        /// re-tunes the springs the pictures are already flying on.
        motion: Motion,
        /// When it was asked for: a first picture starts from there and not from its first frame.
        asked: Instant,
    },
    Lower {
        monitor: MonitorId,
    },
    Hints {
        monitor: MonitorId,
        hints: Vec<OverlayHint>,
    },
    /// **The monitor is gone.** A [`Live`] is keyed by `HMONITOR`, and a display
    /// switched off and back on comes back as a *different* one - so without this the
    /// old entry outlives the monitor with its focus ring still on screen, and every
    /// off/on cycle hangs one more phantom ring over the desktop, at whatever size the
    /// column it was drawn around had at the time. The bar has held this line since
    /// ticket 19 ([`Command::BarClose`], from `bar::sync`'s orphan loop); the curtain's
    /// three windows join it here.
    Close {
        monitor: MonitorId,
    },
    /// Repaint one monitor's bar from whatever the shell last told it - a snapshot, a
    /// palette edit, the clock, the deafness glyph: the band is on the monitor's picture.
    BarPaint {
        monitor: MonitorId,
    },
    /// **The Frame shell's picture window, opened or resized** (ADR 0009): its composed
    /// surface is made here, on the one device context's thread, and painted.
    FrameSync {
        monitor: MonitorId,
        /// The layer under the windows, not the picture over them.
        under: bool,
        hwnd: isize,
        w: i32,
        h: i32,
    },
    /// Something the frame shows changed. The frame keeps its own dirty marks; this only
    /// wakes the loop, which paints every marked or moving frame once a pass.
    FramePaint,
    /// The configurator's monitor mock: draw it offscreen and hand the pixels to `done`.
    Mock {
        request: Box<crate::shell::mock::Request>,
        done: Box<dyn FnOnce(Result<(Vec<u8>, Vec<crate::shell::mock::MockHit>), String>) + Send>,
    },
    FrameClose {
        monitor: MonitorId,
        only_under: bool,
    },
    /// **One monitor's tab strips, the whole set it now publishes** (`spec.md` §8/§9,
    /// ticket `look/21`): each the same [`OverlayHint::TabStrip`] rectangle the model
    /// resolves a click against, already in device pixels, keyed by its column. Windows
    /// are made for a column that appeared, moved for one kept and destroyed for one that
    /// is gone ([`crate::shell::tab_strip::strip_plan`]); an empty set withdraws them all.
    StripPlace {
        monitor: MonitorId,
        strips: Vec<StripSpec>,
    },
    /// Repaint the strip's content - a tab switching, a palette edit. A no-op before
    /// the first [`Command::StripPlace`] opened a window; it repaints every strip window.
    StripPaint,
    /// **One monitor's overview picture: its window, its chrome and its tiles** (ticket
    /// `look/22`, one-scene-6). `crate::shell::overview_ui` opens and moves the window
    /// itself, on the pump thread, and builds the scene there; the one Direct2D device
    /// context there is lives here, so the composed surface is made (or resized) here, and
    /// the tiles become this thread's overview set of stand-ins: newcomers registered,
    /// leavers released, survivors sprung. Always followed by a paint.
    OverviewScene {
        monitor: MonitorId,
        hwnd: isize,
        w: i32,
        h: i32,
        picture: Picture,
        /// In the scene's z-order: column tiles, then floats.
        tiles: Vec<(SceneTile, Label)>,
    },
    /// Repaint one monitor's overview - a palette edit. A no-op before the first
    /// [`Command::OverviewScene`] made a surface for that monitor.
    OverviewPaint {
        monitor: MonitorId,
    },
    /// Overview went down on this monitor, its window already hidden: the overview set is
    /// released and the composed surface dropped; there is nothing left to paint.
    OverviewClose {
        monitor: MonitorId,
    },
    /// A hot corner fired: play its effects ([`crate::shell::corner_flash`]).
    CornerFlash {
        monitor: MonitorId,
        bounds: Rect,
        corner: usize,
        effects: crate::model::config::CornerEffects,
    },
}

/// Bring the GPU up and start the renderer. Blocks until the device is known to exist,
/// because a manager that cannot animate must fail at startup and not at the first
/// scroll (user story 53).
pub fn start(dir: PathBuf) -> Result<String, String> {
    overlay::note_main_thread();
    let (tx, rx) = mpsc::channel::<Result<String, String>>();
    std::thread::spawn(move || render_thread(dir, tx));
    rx.recv()
        .unwrap_or_else(|_| Err("the renderer thread died during start-up".into()))
}

/// Monitors whose curtain the pump has asked up and not yet down.
static ASKED_UP: Mutex<Vec<MonitorId>> = Mutex::new(Vec::new());
/// Raises the renderer has put on screen; the pump waits on it once per episode.
static SHOWN: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
/// The longest the pump waits for a curtain to reach the screen before placing anyway.
const SHOW_WAIT: Duration = Duration::from_millis(50);

/// **The first raise of an episode returns once the curtain is on screen.** The batch
/// that moves the real windows follows it on this same thread; placed first, they were
/// composed before the curtain covered them - a frame of bare desktop, its icons and the
/// windows already on their targets (recording 2026-11-14 21:40, at an episode's start
/// and at a raise 30 ms after a lowering). The white sheets once blamed on this wait were
/// windows parked past the desktop's edge, which `place::hold_for` now keeps back.
pub fn raise(
    monitor: MonitorId,
    work: (i32, i32, i32, i32),
    participants: Vec<Participant>,
    focused: Option<WindowId>,
    motion: Motion,
) {
    let first = ASKED_UP.lock().is_ok_and(|mut up| {
        let first = !up.contains(&monitor);
        if first {
            up.push(monitor);
        }
        first
    });
    let seen = SHOWN.0.lock().map_or(0, |n| *n);
    push(Command::Raise {
        monitor,
        work,
        participants,
        focused,
        motion,
        asked: Instant::now(),
    });
    if first {
        if let Ok(n) = SHOWN.0.lock() {
            let _ = SHOWN.1.wait_timeout_while(n, SHOW_WAIT, |n| *n <= seen);
        }
    }
}

fn tell_shown() {
    if let Ok(mut n) = SHOWN.0.lock() {
        *n += 1;
    }
    SHOWN.1.notify_all();
}

/// **On screen, not merely shown**: [`tell_shown`] once DWM has composed what was just put up. Waited
/// for on a thread of its own - a composition or two, in which the renderer draws the first step and
/// the pump keeps its [`SHOW_WAIT`].
fn tell_when_composed() {
    static WAITER: OnceLock<Mutex<mpsc::Sender<()>>> = OnceLock::new();
    let tx = WAITER.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        let _ = std::thread::Builder::new().name("composed".into()).spawn(move || {
            crate::shell::swift_thread();
            while rx.recv().is_ok() {
                let _ = unsafe { DwmFlush() };
                tell_shown();
            }
        });
        Mutex::new(tx)
    });
    let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(());
}

pub fn lower(monitor: MonitorId) {
    asked_down(monitor);
    push(Command::Lower { monitor });
}

fn asked_down(monitor: MonitorId) {
    if let Ok(mut up) = ASKED_UP.lock() {
        up.retain(|m| *m != monitor);
    }
}

/// **`MOVESIZESTART/END`, heard on this thread and not the pump's.** The pump answers
/// the click that starts a drag first - foreground, observation, the floating layer's
/// restack - and a start queued behind that left the ring standing still for the first
/// frames of every drag. Out-of-context, so it arrives through this thread's own message
/// loop: `wait` wakes on it and `pump_own_messages` delivers it.
unsafe extern "system" fn on_move_size(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if id_object != OBJID_WINDOW.0 || id_child != 0 {
        return;
    }
    let id = if event == EVENT_SYSTEM_MOVESIZESTART {
        crate::shell::win::window_id(hwnd).0
    } else {
        0
    };
    FOLLOW.store(id, Ordering::Relaxed);
}

pub fn hints(monitor: MonitorId, hints: Vec<OverlayHint>) {
    push(Command::Hints { monitor, hints });
}

/// **The monitor left.** Its curtain, seam and ring are destroyed and its stand-ins
/// released - see [`Command::Close`]. Called from the one place that knows a monitor is
/// gone rather than merely quiet: the pump's topology pass.
pub fn close(monitor: MonitorId) {
    asked_down(monitor);
    push(Command::Close { monitor });
}

/// **Repaint one monitor's bar.** Called from `crate::shell::bar` whenever what it would
/// draw changed - a snapshot, a palette edit, the clock, the deafness glyph - and never
/// otherwise: there is no per-frame loop behind this ticket, only an event and a redraw.
pub fn bar_paint(monitor: MonitorId) {
    push(Command::BarPaint { monitor });
}

/// The Frame shell's picture window for `monitor`, opened or moved (ADR 0009).
pub fn frame_sync(monitor: MonitorId, under: bool, hwnd: isize, w: i32, h: i32) {
    push(Command::FrameSync { monitor, under, hwnd, w, h });
}

/// Wake the loop to paint whichever frames are marked (`shell::frame` marks them).
pub fn frame_paint(_monitor: MonitorId) {
    push(Command::FramePaint);
}

/// **Draw the configurator's monitor mock** on this thread, the only one that may touch the device
/// context; `done` gets the premultiplied BGRA rows and the widgets' boxes from here.
pub fn mock(request: crate::shell::mock::Request, done: impl FnOnce(Result<(Vec<u8>, Vec<crate::shell::mock::MockHit>), String>) + Send + 'static) {
    push(Command::Mock { request: Box::new(request), done: Box::new(done) });
}

/// The pictures of `monitor` go: both, or only the one under the windows.
pub fn frame_close(monitor: MonitorId, only_under: bool) {
    push(Command::FrameClose { monitor, only_under });
}

thread_local! {
    /// The Frame shell's composed surfaces, on this thread only: one per monitor over the windows, and
    /// (`true`) one under them where the skin dresses an empty desk.
    static FRAME_SURFACES: std::cell::RefCell<HashMap<(MonitorId, bool), (Surface, i32, i32)>> =
        std::cell::RefCell::new(HashMap::new());
}

fn paint_frames(gpu: &Gpu, which: &[MonitorId]) {
    FRAME_SURFACES.with(|f| {
        let f = f.borrow();
        for m in which {
            if let Some((surface, _, _)) = f.get(&(*m, false)) {
                // (Said on stderr where it happened; the next pass paints again.)
                let _ = timed("frame paint", || crate::shell::frame::paint(gpu, surface, f.get(&(*m, true)).map(|u| &u.0), *m));
            }
        }
    });
}

/// **The tab strip's rectangle, published or withdrawn.** Called from
/// `crate::shell::tab_strip::show` on every hint list, exactly as the ring's own
/// rectangle reaches this file through [`Command::Hints`] - the difference is only that
/// the strip has a window of its own to move and to hide.
pub(crate) fn strip_place(monitor: MonitorId, strips: Vec<StripSpec>) {
    push(Command::StripPlace { monitor, strips });
}

/// **Repaint the tab strip.** Called from `crate::shell::tab_strip` whenever its content
/// changed - a tab set, the active index, a palette edit - and never on a bare move: a
/// position change alone is this file's own `SetWindowPos`, and the composed surface
/// keeps showing the same buffer through it.
pub fn strip_paint() {
    push(Command::StripPaint);
}

/// **One monitor's overview picture** (ticket `look/22`, one-scene-6) - `hwnd` is the
/// overlay's own, `w` and `h` its client size in that monitor's device pixels, `tiles` the
/// scene's in its z-order with their labels. Called from `crate::shell::overview_ui::show`
/// on every picture and camera frame, so the surface this makes is always the size the
/// overlay was actually given.
pub(crate) fn overview_scene(monitor: MonitorId, hwnd: isize, w: i32, h: i32, picture: Picture, tiles: Vec<(SceneTile, Label)>) {
    push(Command::OverviewScene { monitor, hwnd, w, h, picture, tiles });
}

/// **Wake the render thread with nothing to apply**: the pan cadence was armed and this
/// thread is its clock ([`crate::shell::observe::pan_frame`]).
pub fn nudge() {
    let tid = RENDER_TID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, crate::shell::observe::WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

/// **Repaint one monitor's overview.** Called from `crate::shell::overview_ui` on a palette
/// edit, and never on its own account: the tiles' and the chrome's springs are stepped and
/// repainted by this thread's own frame loop instead, exactly as the bar's are.
pub fn overview_paint(monitor: MonitorId) {
    push(Command::OverviewPaint { monitor });
}

/// The overview is gone from this monitor - lowered, or the monitor itself left.
pub fn corner_flash(monitor: MonitorId, bounds: Rect, corner: usize, effects: crate::model::config::CornerEffects) {
    push(Command::CornerFlash { monitor, bounds, corner, effects });
}

pub fn overview_close(monitor: MonitorId) {
    push(Command::OverviewClose { monitor });
}

/// Monitors whose stand-ins have come to rest since the last call. The main thread
/// stamps the resulting event with its own clock: the model's time has one source.
pub fn drain_settled() -> Vec<MonitorId> {
    match SETTLED.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => Vec::new(),
    }
}

/// Windows whose drag thumbnail has landed in its slot since the last call.
pub fn drain_flights() -> Vec<WindowId> {
    FLIGHTS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Whether the drag picture of `id` is on screen (composed), so the window under it may go.
pub fn picture_shown(id: WindowId) -> bool {
    PICTURED.lock().is_ok_and(|q| q.contains(&id))
}

/// The pump's record of a window it holds hidden (`true`) or let back (`false`).
pub fn window_hidden(id: WindowId, hidden: bool) {
    if let Ok(mut q) = HIDDEN.lock() {
        q.retain(|w| *w != id);
        if hidden {
            q.push(id);
        }
    }
}

fn is_hidden(id: WindowId) -> bool {
    HIDDEN.lock().is_ok_and(|q| q.contains(&id))
}

fn report_flight(id: WindowId) {
    if let Ok(mut q) = FLIGHTS.lock() {
        q.push(id);
    }
    overlay::wake();
}

/// Registered / unregistered thumbnail handles, and frames pushed / refused by DWM.
pub fn thumbnail_counters() -> (u64, u64, u64, u64) {
    (
        REGISTERED.load(Ordering::Relaxed),
        UNREGISTERED.load(Ordering::Relaxed),
        FRAMES.load(Ordering::Relaxed),
        PUSH_FAILED.load(Ordering::Relaxed),
    )
}

fn push(cmd: Command) {
    // **The one door in, and therefore where "the last event" is stamped** for the rest
    // census (`spec.md` §8, [`crate::shell::gpu::note_event`]). Everything else this
    // thread does without being told is a spring already in flight, the minute clock or
    // the caret - which is exactly what the census is there to tell apart.
    crate::shell::gpu::note_event();
    if let Ok(mut q) = COMMANDS.lock() {
        q.push(cmd);
    }
    // **The doorbell, and it is a message rather than a condvar** - see [`wait`]. The
    // same one `crate::shell::overlay::wake` rings for the pump, one thread over.
    let tid = RENDER_TID.load(Ordering::Relaxed);
    if tid != 0 {
        unsafe {
            let _ = PostThreadMessageW(tid, crate::shell::observe::WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

// -------------------------------------------------------------------------------------
// The renderer
// -------------------------------------------------------------------------------------

/// What lies under a ring of glass: its window's corner, the wallpaper, whether it is over other windows.
type Under = Option<(i32, i32, u32, bool)>;

/// One monitor's overlays and their stand-ins.
struct Live {
    monitor: MonitorId,
    curtain: HWND,
    /// The second overlay: above the curtain, below foreign topmost, and on screen only
    /// while there is a hint to draw. In v0 it has no at-rest content and therefore no
    /// at-rest existence.
    ///
    /// ponytail: hidden between gestures rather than destroyed. Zero pixels, no input,
    /// no thumbnail held - the difference from destroying it is one `HWND` nobody can
    /// see, against a window creation on every drag. It goes if the handle ever matters.
    seam: HWND,
    seam_surface: Surface,
    /// What the hint last drew: its size, the accent and the corner radius.
    seam_painted: Option<(i32, i32, u32, u32, Dress)>,
    hint: HintGlide,
    /// The window alpha last set on the hint, so a steady hint sets nothing.
    seam_alpha: u8,
    /// Overview is up on this monitor: the hint is drawn above its surface, not just above the curtain.
    over_overview: bool,
    /// **The focus ring**: an antialiased stroke on a transparent surface spanning its
    /// whole rectangle. It was a hollow popup - an outer round-rect region minus an inner
    /// one, installed as the window's region - and a region is one bit deep, so its
    /// corners could not be antialiased *in principle*. They were ragged. With per-pixel
    /// alpha the hole is a hole because nothing was drawn there, and the corner is a
    /// curve because Direct2D drew one.
    ring: HWND,
    /// The ring's own composed surface, and the second one this monitor owns. It is
    /// resized to the ring's rectangle, so what it presents is exactly the window.
    ring_surface: Surface,
    /// What was last drawn on it: width, height, thickness in device pixels, and the
    /// accent. Equal means nothing to do - which is what keeps a ring travelling with a
    /// stand-in from re-presenting a picture it already shows.
    ring_painted: Option<(i32, i32, i32, u32, u32, u32, u32, Dress, Under)>,
    ring_fp: Footprints,
    /// How much of a dressed ring has come round the window it last arrived at, in 256ths; it may pass it once.
    ring_came: Spring<1>,
    /// A ring that appears for the window whose picture just left fades in: at rest on 255.
    ring_fade: Fade,
    /// The window the ring at rest last sat around; its corners are read by [`corners::ring_moved`].
    ring_seen: Option<WindowId>,
    /// **The ring while the curtain is up**: a click-through layer the size of the work
    /// area, above the curtain, the ring stroked wherever the focused stand-in is. Never
    /// resized in flight - a resized swap chain shows a frame of undrawn buffer, the grey
    /// sheet of 2026-11-14 - and cut by its own edges where the monitor ends, as niri's
    /// output cuts a tile scrolling in.
    flight: HWND,
    flight_surface: Surface,
    /// What it last drew: the outer rectangle relative to the work area, thickness,
    /// accent and radius; `None` drawn nothing.
    flight_painted: Option<(i32, i32, i32, i32, i32, u32, u32, Dress)>,
    flight_fp: Footprints,
    /// The stand-ins cut out of that ring as last painted, curtain-local device pixels.
    flight_covers: Vec<(i32, i32, i32, i32)>,
    /// **The drag thumbnail's window**: a click-through layer the size of the work area, directly
    /// above the curtain and below the seam, hidden unless a window is in hand. Never moved or
    /// resized in flight: the thumbnail's rectangle inside it is what moves, as with the curtain.
    drag: HWND,
    _drag_surface: Surface,
    drag_thumb: Option<DragThumb>,
    /// **The carried picture's dress**: a click-through layer just above `drag`, a margin larger
    /// than the picture on every side, holding the soft shadow, the frame in the target's colour
    /// and the target's glyph. Moved with the picture, redrawn only when its look changes.
    mark: HWND,
    mark_surface: Surface,
    /// What it last drew: the picture's size, its target's look, and that look's colour.
    mark_painted: Option<(i32, i32, Look, u32)>,
    /// Where it was last placed, to place it only when it moved.
    mark_at: Option<(i32, i32)>,
    /// The focused window's corner shape: the ring's radius is [`CornerShape::radius`] of it.
    ring_corners: CornerShape,
    /// The ring at rest, as the model published it: whose ring it is, the focused
    /// window's own rectangle in screen coordinates, and the thickness to draw outside
    /// it - **logical**, as the file spells it, turned into this monitor's pixels at the
    /// one place that needs a window rectangle.
    /// **The second publisher is the frame loop below**, which overrides the
    /// rectangle - and only the rectangle - while the curtain is up.
    ring_hint: Option<(WindowId, Rect, f64, bool, bool)>,
    /// Whose stand-in the ring rides on while the curtain is up.
    focused: Option<WindowId>,
    surface: Surface,
    /// This monitor's effective DPI, the scale every logical number here is turned by.
    dpi: u32,
    work: (i32, i32, i32, i32),
    /// Where the curtain and the ring in flight stand: the work area and our own bands round it
    /// ([`crate::shell::appbars::with_bands`]). A desktop that slid in the work area alone was torn
    /// along every band one sees through.
    area: (i32, i32, i32, i32),
    up: bool,
    /// When the raise that brought this curtain up was asked for, until its first step.
    lead: Option<Instant>,
    /// The settle has already been reported; do not report it again until the next
    /// raise. The curtain keeps painting its final frame until the model lowers it.
    reported: bool,
    /// The composed surface is a flat backdrop, so it is painted **once per raise** and
    /// not once per frame. Presenting and committing every frame measured 19 fps with
    /// nothing changing between them; the animation is entirely DWM's thumbnails, and
    /// the swap chain has no moving content to carry.
    needs_paint: bool,
    /// **The desktop under the stand-ins**: a live thumbnail of the shell's desktop
    /// window, registered first so DWM composes it beneath every stand-in. It hides the
    /// real windows, which are already on their targets while the pictures still fly;
    /// 0 when the register failed.
    desk: isize,
    /// The empty desk's shell on it, live (`frame::under`): over the desks, under the stand-ins, and
    /// standing still while they slide. 0 where the skin has none.
    dress: isize,
    /// The wallpaper sliding with a workspace switch, while one is up.
    slide: Option<Slide>,
    stand_ins: Vec<StandIn>,
}

/// **The desktop sliding with a workspace switch**: a second desk, registered under the
/// stand-ins like the first, for the arriving workspace. The departing copy (`Live::desk`)
/// rides `offset` from 0 to `dy` on the switch's own spring and the arriving one stands `dy`
/// behind it, so the two travel with the windows, overview's gap apart - and that gap shows
/// the curtain's surface, painted overview's backdrop for it.
struct Slide {
    desk: isize,
    dy: f32,
    offset: Spring<1>,
    /// The departing copy's top as last pushed, so a still frame pushes nothing.
    pushed: Option<i32>,
}

/// A live thumbnail of the window in hand, riding the cursor (`niri-drag-thumbnail`): the model
/// says which window, how big and held by which point; this thread says where, every frame.
struct DragThumb {
    id: WindowId,
    /// One live picture per window named, with its place in the whole as fractions of it (a window
    /// fills it; a column's visible windows lie as the column lays them out).
    thumbs: Vec<(isize, Rect)>,
    /// Width and height on screen, springing from the window's own size to the hinted one, and
    /// the opacity easing from opaque to the hinted one.
    motion: ThumbGlide,
    grip: (f64, f64),
    /// The target the dress names.
    look: Look,
    /// What DWM was last told, as for [`StandIn::pushed`].
    pushed: Option<(RECT, u8)>,
    /// After a drop into the strip: the rectangle (local to the drag window) flying from the last
    /// pushed one to the slot, on the strip's springs. The cursor no longer holds the thumbnail.
    flight: Option<Spring<4>>,
    /// Withdrawn, and held where it was until its window is back on screen.
    leave: Option<ThumbLeave>,
    /// `PICTURED` has been told: a frame has passed since the first push.
    told: bool,
}

/// **The target a ring or a carried picture names**: the strip, the floating layer, or a sticky
/// float - one mapping to its colour and its glyph.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    floating: bool,
    sticky: bool,
}

impl Look {
    /// The colour as Direct2D wants it, and the glyph from the icon font.
    fn paint(self) -> (u32, &'static str) {
        // **Transposed back, deliberately.** The overlay colours keep the byte order Win32's
        // brushes want; Direct2D wants it the way the file spells it, and [`overlay::bgr`] is
        // its own inverse - so one call undoes the one `set_accent` made.
        let own = dress::now();
        if own.skin.own() {
            return match (self.floating, self.sticky) {
                (_, true) => (own.c.third, "\u{E718}"),
                (true, false) => (own.c.second, "\u{E8A7}"),
                (false, false) => (own.c.accent, "\u{E80A}"),
            };
        }
        let (rgb, glyph) = match (self.floating, self.sticky) {
            (_, true) => (overlay::sticky_ring(), "\u{E718}"),
            (true, false) => (overlay::floating_ring(), "\u{E8A7}"),
            (false, false) => (overlay::accent(), "\u{E80A}"),
        };
        (overlay::bgr(rgb), glyph)
    }
}

/// The strip's springs as the hint and the carried picture ride them this frame, asked of
/// `motion` once.
#[derive(Clone, Copy)]
struct Tunings {
    animate: bool,
    glide: (f32, f32),
    fade: (f32, f32),
}

impl Tunings {
    fn now() -> Self {
        Tunings {
            animate: motion::animates(Motion::Strip),
            glide: motion::tuning(Rider::Mirror(Motion::Strip)),
            fade: motion::tuning(Rider::Control(Language::Fast)),
        }
    }
}

struct StandIn {
    id: WindowId,
    thumb: isize,
    spring: Spring<4>,
    /// What DWM was last told. Pushing a property set it already holds is a cross-process
    /// call for nothing, and those calls are the frame budget: at 15 participants,
    /// pushing all of them every frame measured 45 ms a frame - 21 fps - while only two
    /// of the fifteen were moving.
    pushed: Option<(RECT, bool, u8)>,
    /// **A newcomer's fade-in** (`window-opening` spec), 0 to 255 on the episode's own
    /// tuning, or a tab being hidden fading out, 255 to 0 (`Participant::tucking`); `None`
    /// for every other stand-in. Never retargeted, so a
    /// scroll landing on top of an opening keeps the picture rising instead of resetting.
    fade: Option<Spring<1>>,
    /// The window's own opacity in percent, multiplied into the thumbnail's with the fade.
    percent: u8,
    /// The part of the source to show, in its pixels, sent with the first push: a float of
    /// overview hanging off its row's view is cut, not squeezed. `None`: the whole window.
    source: Option<RECT>,
}

/// **One monitor's overview, as this thread draws it**: the composed surface of overview's
/// own window, the chrome it was last handed, and the **overview set** - the stand-ins
/// drawn into that window at the overview camera, in its local pixels. Never shares a
/// stand-in with the strip set ([`Live::stand_ins`]).
struct Overview {
    surface: Surface,
    w: i32,
    h: i32,
    hwnd: HWND,
    picture: Picture,
    tiles: Vec<OverTile>,
    /// Windows DWM has shown an image for since this set was made: their icon is no longer
    /// drawn, even if one leaves the set and comes back (a drop's flight).
    imaged: Vec<WindowId>,
    /// A scene or a paint arrived this pass: the frame loop draws it, once, with whatever
    /// its own step moves - never a second paint of the same surface in one pass.
    dirty: bool,
}

/// One stand-in of the overview set, and what the under-layer paints beneath it.
struct OverTile {
    s: StandIn,
    /// How far the thumbnail steps down out of a tabbed column's spine band.
    step: i32,
    label: Label,
}

/// **One tab strip's own composed window**, one per published strip, kept in a map keyed
/// by (monitor, the column's identity). Its content - the tabs, the active index, the
/// icons - is [`Content`], handed over with every publication and kept here for repaints;
/// what else this struct remembers is where the window stands.
type Strips = HashMap<(MonitorId, WindowId), StripWin>;

struct StripWin {
    hwnd: HWND,
    content: Content,
    /// Withdrawn while it held a press's capture: parked out of sight, still catching,
    /// destroyed by the first set that finds the capture gone.
    gone: bool,
    surface: Surface,
    size: (i32, i32),
    /// The strip's own rectangle from the model, in device pixels - where the window snaps
    /// back the moment its ride settles ([`Command::Lower`]) and what a hint arriving while
    /// nothing is flying places it at directly.
    rest: (i32, i32, i32, i32),
    /// Where the window was last put (`x, y, w, h`), so a frame that changes nothing writes
    /// nothing; `None` until first placed.
    at: Option<(i32, i32, i32, i32)>,
    /// The window region last set: what of the window shows (window-local `left, right`), less what
    /// lies over it. `None` for no region: a ride cut by the curtain keeps the window as wide as its
    /// column and clips it with this.
    cut: Option<StripCut>,
    /// It stands over the curtain, in the topmost band, and not under its window.
    up: bool,
    /// The monitor's effective DPI, last read - the scale the one constant of the language
    /// this surface carries (the 8 DIP corner, `spec.md` §9) is converted by. Kept here
    /// rather than re-read on every [`Command::StripPaint`], which names no monitor.
    dpi: u32,
    /// **Whether the window currently catches the mouse.** `true` at rest, `false`
    /// while it rides a stand-in - the one overlay with a deliberate absence of the
    /// click-through pair that grows one anyway, for exactly the length of a flight
    /// (`spec.md` §9). Compared before every `crate::shell::tab_strip::set_catching`,
    /// so the style is written only on the frame the state actually flips.
    catching: bool,
    /// **Shown by this ride rather than before it**: a column just turned tabbed. Its strip
    /// then fades in as the tab being hidden fades out ([`strip_alpha`]) instead of
    /// popping in over a column still mid-flight; a strip already up does not blink.
    fresh: bool,
}

fn render_thread(dir: PathBuf, tx: mpsc::Sender<Result<String, String>>) {
    crate::shell::swift_thread();
    // The queue first, then the address of it - `PostThreadMessageW` fails on a thread
    // that has never called a message function, so a doorbell published before the
    // queue exists is a doorbell that rings into nothing (the watchdog's own prologue,
    // one process over). Before the device, so a command pushed while it is still being
    // created finds a thread it can reach.
    pump_own_messages();
    RENDER_TID.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    let gpu = match Gpu::create(&dir) {
        Ok(g) => {
            let _ = tx.send(Ok(g.priority.clone()));
            g
        }
        Err(e) => {
            let _ = tx.send(Err(e));
            return;
        }
    };
    // Never unhooked: it lives exactly as long as this thread, which is the process.
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_MOVESIZESTART,
            EVENT_SYSTEM_MOVESIZEEND,
            None,
            Some(on_move_size),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
    }
    let mut live: HashMap<MonitorId, Live> = HashMap::new();
    // The tab strip windows, surfaces and geometry - one per published strip (ticket `look/21`,
    // ADR 0017).
    let mut strips: Strips = HashMap::new();
    // Per monitor's overview: its composed surface, the chrome it was handed and its
    // overview set of stand-ins ([`Overview`]).
    let mut overviews: HashMap<MonitorId, Overview> = HashMap::new();
    let mut last = Instant::now();
    // The previous frame's presentation time on the compositor's grid, and when the loop
    // last woke for one - both in QPC ticks.
    let mut present: Option<i64> = None;
    let mut woke: Option<i64> = None;
    let mut accent = (overlay::accent(), overlay::floating_ring(), overlay::sticky_ring(), dress::now(), overview_ui::wallpaper_turn());
    // The hot corner's flash, while one plays: its own window, dropped when it runs out.
    let mut flash: Option<crate::shell::corner_flash::Flash> = None;
    let mut menu = crate::shell::menu::Painted::default();
    loop {
        let (cmds, was_moving) = take_commands(&live, &overviews, crate::shell::bar::visible(), flash.is_some() || crate::shell::menu::restless());
        let had_commands = !cmds.is_empty();
        for cmd in once_a_frame(cmds) {
            if let Command::CornerFlash { monitor, bounds, corner, effects } = cmd {
                flash = crate::shell::corner_flash::start(&gpu, monitor, bounds, corner, effects);
                continue;
            }
            let name = match &cmd {
                Command::Raise { .. } => "raise",
                Command::Hints { .. } => "hints",
                // Their steps are named one by one.
                Command::Lower { .. } | Command::BarPaint { .. } | Command::FrameSync { .. } => {
                    apply(&gpu, &mut live, &mut overviews, &mut strips, cmd);
                    continue;
                }
                Command::StripPlace { .. } | Command::StripPaint => "strips",
                Command::OverviewScene { .. } | Command::OverviewPaint { .. } | Command::OverviewClose { .. } => "overview scene",
                _ => "other command",
            };
            timed(name, || apply(&gpu, &mut live, &mut overviews, &mut strips, cmd));
        }
        timed("messages", pump_own_messages);

        // **A live palette edit reaches the ring here**, and only here. Every other
        // accent-wearing surface is a class brush, which Windows repaints for us; the
        // ring draws itself, so it has to be told. One integer compare per pass - zero
        // repaints at rest, which is the invariant this could have cost.
        let wears = (overlay::accent(), overlay::floating_ring(), overlay::sticky_ring(), dress::now(), overview_ui::wallpaper_turn());
        if wears != accent {
            accent = wears;
            for l in live.values_mut() {
                let hint = l.ring_hint;
                show_ring(&gpu, l, hint);
            }
        }

        // The frame clock is below the ring's follow: `Present(1, ...)` on a composition
        // swap chain waits for nothing (252 fps on a 60 Hz panel) and `DwmFlush` over-waits
        // (16 fps), so the loop sleeps to DWM's own vblank grid. A cap alone landed updates
        // off that grid: some refreshes took two, some none - a frozen frame, then a jump.
        // The dragged window's ring, at rest: `show_ring` reads the live frame for it.
        let follow = FOLLOW.load(Ordering::Relaxed);
        if follow != 0 {
            for l in live.values_mut() {
                if !l.up && l.ring_hint.is_some_and(|(id, ..)| id.0 == follow) {
                    let hint = l.ring_hint;
                    show_ring(&gpu, l, hint);
                }
            }
        }

        // The corners are read off this thread; what a read changed is drawn here. A dragged
        // window is left alone: it never stands still under a read.
        corners::set_covered(follow != 0 || live.values().any(|l| l.up || l.drag_thumb.is_some()));
        if corners::take_changed() {
            for l in live.values_mut().filter(|l| !l.up) {
                let hint = l.ring_hint;
                show_ring(&gpu, l, hint);
            }
        }

        // On the compositor's grid when it answers (`crate::model::beat`), on the old cap
        // when it does not. Either way a pass that starts from rest steps one frame: `last`
        // is from the previous episode, and stepping the whole gap put the first visible
        // frame of every scroll three quarters of the way there.
        let before_clock = qpc_now();
        let dt = match compositor_clock() {
            Some((vblank, period, freq)) => {
                let stride = beat::stride(period, freq);
                let prev = present.filter(|_| was_moving);
                let now = qpc_now();
                let next = beat::next_frame(now, vblank, period, stride, prev);
                let us = |ticks: i64| (ticks.max(0) as u64 * 1_000_000) / freq as u64;
                note_beat(|b| {
                    b[4] = b[4].max(us(now - before_clock));
                    if let Some(w) = woke.filter(|_| was_moving) {
                        let work = us(before_clock - w);
                        b[5] = b[5].max(work);
                        b[8] += work;
                        b[9] += 1;
                        if had_commands {
                            b[10] = b[10].max(work);
                        }
                    }
                    if let Some(p) = prev {
                        // Rounded: two vblank reads are a few ticks apart even on one grid.
                        let refreshes = ((next - p) as f64 / period as f64).round() as i64;
                        b[(refreshes.clamp(1, 4) - 1) as usize] += 1;
                    }
                });
                let wake = next - period / 2;
                let ahead = wake - qpc_now();
                if ahead > 0 {
                    std::thread::sleep(Duration::from_secs_f64(ahead as f64 / freq as f64));
                    let late = qpc_now() - wake;
                    note_beat(|b| b[6] = b[6].max(us(late)));
                }
                woke = Some(qpc_now());
                present = Some(next);
                let frame = prev.map_or(stride * period, |p| next - p);
                (frame as f64 / freq as f64).min(0.1) as f32
            }
            None => {
                present = None;
                let elapsed = last.elapsed();
                if elapsed < FRAME_CAP {
                    std::thread::sleep(FRAME_CAP - elapsed);
                }
                match was_moving {
                    true => (Instant::now() - last).as_secs_f32().min(0.1),
                    false => FRAME_CAP.as_secs_f32(),
                }
            }
        };
        last = Instant::now();
        // Overview's glides, zooms and camera moves are stepped by the pump, on this beat.
        timed("pan", crate::shell::observe::pan_frame);

        for l in live.values_mut().filter(|l| !l.ring_fade.settled()) {
            l.ring_fade.step(dt);
            if !l.up {
                let hint = l.ring_hint;
                show_ring(&gpu, l, hint);
            }
        }
        for l in live.values_mut().filter(|l| !l.ring_came.settled()) {
            l.ring_came.step(dt);
            if !l.up {
                let hint = l.ring_hint;
                show_ring(&gpu, l, hint);
            }
        }
        for l in live.values_mut().filter(|l| l.hint.moving()) {
            l.hint.step(dt);
            place_hint(&gpu, l);
        }
        // The drag thumbnail follows the live cursor on this beat, never through the model.
        for l in live.values_mut() {
            travel_drag_thumb(&gpu, l, dt);
        }
        for (monitor, l) in live.iter_mut() {
            if !l.up {
                continue;
            }
            let follow = FOLLOW.load(Ordering::Relaxed);
            // **The way starts at the press**: covering the windows took a composition or two, and a
            // first step of one frame would show the hand waiting for it.
            // Never past the longest step the springs are sound for.
            let dt = (dt + l.lead.take().map_or(0.0, |asked| asked.elapsed().min(LEAD).as_secs_f32())).min(0.1);
            for s in l.stand_ins.iter_mut() {
                s.spring.step(dt);
                if let Some(f) = s.fade.as_mut() {
                    f.step(dt);
                }
                // The window in hand stands in where it is now, not where the model last
                // heard it was: a still stand-in froze it until the neighbours landed.
                if s.id.0 == follow {
                    if let Some(r) = crate::shell::win::frame_bounds(crate::shell::win::hwnd_of(s.id)) {
                        let live = Rect::from_edges(r.left as f64, r.top as f64, r.right as f64, r.bottom as f64);
                        s.spring.snap(stage(l.work, live));
                    }
                }
            }
            if let Some(s) = l.slide.as_mut() {
                s.offset.step(dt);
            }
            push_slide(l);
            let before_push = qpc_now();
            timed("push", || push_thumbnails(l));
            let took = qpc_now() - before_push;
            note_beat(|b| b[7] = b[7].max(took.max(0) as u64 * 1_000_000 / qpc_freq().max(1) as u64));
            timed("flight ring", || travel_ring(&gpu, l));
            // **The strip rides the same stand-in as the ring** (`spec.md` §8, ticket
            // `look/21`): no spring of its own and no tuning of its own, only a read of
            // wherever its own column's stand-in has got to this frame. The mechanism is
            // the ring's, for every strip.
            travel_strips(*monitor, l, &mut strips);
            if l.needs_paint {
                paint_curtain(&gpu, l);
            }
            FRAMES.fetch_add(1, Ordering::Relaxed);
            if !l.reported
                && l.stand_ins.iter().all(|s| s.spring.settled() && s.fade.is_none_or(|f| f.settled()))
                && l.slide.as_ref().is_none_or(|s| s.offset.settled())
            {
                l.reported = true;
                // The rest ring takes its landing size now, under the curtain: resized as
                // the curtain came down, it showed a frame of undrawn buffer - a grey sheet.
                let hint = l.ring_hint;
                timed("settle: ring", || show_ring(&gpu, l, hint));
                report_settled(*monitor);
            }
        }

        // **The bar's own springs, stepped by the same clock** (`spec.md` §8, ticket
        // `look/20`): a pill's birth and death, a shrink by the ladder, the accent
        // stripe's move and every hover tone. [`crate::shell::bar::step`] is a tenant of
        // the one contract - one clock, one predicate, and a thread that blocks the
        // instant every one of them is settled.
        //
        // Whichever bars exist are all repainted together rather than tracking which
        // monitor actually moved: there are at most a handful of them, and a per-monitor
        // dirty bit would be a second bookkeeping scheme for a cost this small.
        let minute = {
            let t = crate::shell::frame::local_time();
            MINUTE.lock().unwrap_or_else(|e| e.into_inner()).crossed((t.hour * 60 + t.minute) as u64)
        };
        // The bar's band is on its monitor's picture, so its step and the shell's drawers
        // (ADR 0009: timed runs, not springs) ask for the same paint: one per monitor per pass.
        let bars = if crate::shell::widgets::preset::step(dt) { crate::shell::bar::hosted_monitors() } else { Vec::new() };
        crate::shell::frame::mark_dirty(&bars);
        let frames = timed("frame step", || crate::shell::frame::step(minute));
        let pass = crate::model::repaint::one_pass(&[&bars, &frames]);
        if !pass.is_empty() {
            paint_frames(&gpu, &pass);
        }
        // **Overview's springs, stepped by the same clock** (`spec.md` §8, ticket
        // `look/22`): the overview set's tiles settling into their slots, and the chrome's
        // own ([`crate::shell::overview_ui::step`], the other tenant of the one contract
        // [`crate::shell::bar::step`] already is). A surface is drawn when either moved or
        // a command asked this pass - once ([`overview_frame`]).
        if flash.as_ref().is_some_and(|f| !crate::shell::corner_flash::draw(&gpu, f)) {
            flash = None;
        }
        timed("menu", || crate::shell::menu::pass(&gpu, &mut menu, dt));
        let chrome = overview_ui::step(dt);
        for (monitor, o) in overviews.iter_mut() {
            if overview_frame(&mut o.tiles, std::mem::take(&mut o.dirty), chrome, dt) {
                draw_overview(&gpu, o, *monitor);
            }
        }
        // **The clock, off this thread's own pass rather than the pump's rescan**
        // (`spec.md` §8, closing ticket `look/17`'s named debt): the minute wake below is
        // the promise that this thread - not the pump's separate 1 s timer - is the one
        // that wakes for it, so the fact and the wake belong to the same clock.
        if crate::shell::bar::visible() {
            crate::shell::bar::tick(minute);
        }
    }
}

/// The shell's one minute detector, read once per pass of the render loop.
static MINUTE: Mutex<crate::model::beat::Minute> = Mutex::new(crate::model::beat::Minute::new());

/// Block here while nothing is up, so an idle manager costs nothing. A raise wakes it
/// through the condvar; the timeout is only a belt for a lost notification - **except
/// while a bar is visible**, where `spec.md` §8 names a scheduled deadline instead: the
/// next minute boundary, because the clock is the only thing that still has to wake this
/// thread on a schedule rather than on an event.
/// Also says whether something was already moving: a pass that starts from rest steps its
/// springs by one frame, not by the time the thread spent blocked here.
fn take_commands(
    live: &HashMap<MonitorId, Live>,
    overviews: &HashMap<MonitorId, Overview>,
    bars_visible: bool,
    flashing: bool,
) -> (Vec<Command>, bool) {
    // **The one "something is moving" predicate** (spec §8): a curtain that is up, a bar
    // or an overview with an unsettled spring. Any of them keeps this thread awake, and
    // none has a clock of its own to do it with. (The configurator left this predicate
    // with `configurator-port/03`: its window animates on its own Slint thread.)
    timed("pointer", crate::shell::frame::watch_pointer);
    let animating = flashing
        || live.values().any(|l| l.up || l.drag_thumb.is_some() || l.hint.moving() || !l.ring_came.settled())
        || FOLLOW.load(Ordering::Relaxed) != 0
        || crate::shell::moving()
        || crate::shell::overview_ui::animating()
        || overviews.values().any(|o| set_moving(&o.tiles))
        || crate::shell::observe::pan_live();
    let empty = match COMMANDS.lock() {
        Ok(q) => q.is_empty(),
        Err(_) => return (Vec::new(), animating),
    };
    if empty && !animating {
        let mut timeout = match bars_visible || crate::shell::frame::hosting() {
            true => until_next_minute(),
            false => Duration::from_millis(500),
        };
        // A frame's drawer shown for a while (the OSD) goes on time, not on an event.
        if let Some(ms) = crate::shell::frame::next_deadline_ms() {
            timeout = timeout.min(Duration::from_millis(ms.ceil() as u64 + 1));
        }
        wait(timeout);
    }
    let cmds = match COMMANDS.lock() {
        Ok(mut q) => std::mem::take(&mut *q),
        Err(_) => Vec::new(),
    };
    (cmds, animating)
}

/// **An overview set moves while one of its tiles has not settled.** A set at rest keeps
/// nothing awake: overview left open and untouched lets this thread block.
fn set_moving(tiles: &[OverTile]) -> bool {
    tiles.iter().any(|t| !t.s.spring.settled())
}

/// **One pass of an overview set**: its unsettled tiles stepped, and whether its surface is
/// drawn this pass - once, if anything asked (`dirty`), the chrome moved, or a tile did.
fn overview_frame(tiles: &mut [OverTile], dirty: bool, chrome: bool, dt: f32) -> bool {
    let moved = set_moving(tiles);
    for t in tiles.iter_mut().filter(|t| !t.s.spring.settled()) {
        t.s.spring.step(dt);
    }
    dirty || chrome || moved
}

/// DWM's last vblank and refresh period, and the counter's rate - all in QPC ticks.
/// `None` when composition timing is unavailable; the loop then falls back to its cap.
fn compositor_clock() -> Option<(i64, i64, i64)> {
    let mut info = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut info) }.ok()?;
    let mut freq = 0i64;
    unsafe { QueryPerformanceFrequency(&mut freq) }.ok()?;
    let period = info.qpcRefreshPeriod as i64;
    (period > 0 && freq > 0).then_some((info.qpcVBlank as i64, period, freq))
}

fn qpc_now() -> i64 {
    let mut now = 0i64;
    let _ = unsafe { QueryPerformanceCounter(&mut now) };
    now
}

fn qpc_freq() -> i64 {
    let mut freq = 0i64;
    let _ = unsafe { QueryPerformanceFrequency(&mut freq) };
    freq
}

/// **The beat's own account since the last curtain-down line**: frames that lasted 1, 2,
/// 3 and 4+ refreshes; the longest clock read, pass of work, oversleep and stand-in push;
/// the work's sum and count; the longest pass that applied commands - microseconds.
/// Logged by the pump; a skipped vblank is unexplainable without it.
static BEAT: Mutex<[u64; 11]> = Mutex::new([0; 11]);

fn note_beat(f: impl FnOnce(&mut [u64; 11])) {
    if let Ok(mut b) = BEAT.lock() {
        f(&mut b);
    }
}

/// The longest single step of the renderer since the last report, and its name: what a long pass was.
static LONGEST: Mutex<(u64, &str)> = Mutex::new((0, "none"));

fn timed<T>(name: &'static str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    let us = t.elapsed().as_micros() as u64;
    if let Ok(mut l) = LONGEST.lock() {
        if us > l.0 {
            *l = (us, name);
        }
    }
    out
}

pub fn beat_report() -> String {
    let (us, name) = LONGEST.lock().map(|mut l| std::mem::replace(&mut *l, (0, "none"))).unwrap_or_default();
    let b = BEAT.lock().map(|mut b| std::mem::take(&mut *b)).unwrap_or_default();
    format!(
        "beat    frames x1 {} x2 {} x3 {} x4+ {}; max us: clock {} work {} oversleep {} push {} commands {}; avg work {}; longest {name} {us}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[10], b[8] / b[9].max(1)
    )
}

/// **One overview scene or paint per monitor per batch.** A drag republishes the picture on
/// every mouse move, several to a frame, and each one painted in full - the renderer fell
/// behind the hand. Each scene carries the whole picture and the geometry, so of one batch's
/// scenes and paints for a monitor a single one is kept: the last scene, or with no scene the
/// last paint.
fn once_a_frame(cmds: Vec<Command>) -> Vec<Command> {
    let scene_of = |c: &Command| match c {
        Command::OverviewScene { monitor, .. } => Some(*monitor),
        _ => None,
    };
    let paint_of = |c: &Command| match c {
        Command::OverviewPaint { monitor } => Some(*monitor),
        _ => None,
    };
    let keep: Vec<bool> = (0..cmds.len())
        .map(|i| {
            let last = |of: &dyn Fn(&Command) -> Option<MonitorId>, m| cmds.iter().rposition(|c| of(c) == Some(m));
            match (scene_of(&cmds[i]), paint_of(&cmds[i])) {
                (Some(m), _) => last(&scene_of, m) == Some(i),
                (_, Some(m)) => last(&scene_of, m).is_none() && last(&paint_of, m) == Some(i),
                _ => true,
            }
        })
        .collect();
    cmds.into_iter().zip(keep).filter_map(|(c, k)| k.then_some(c)).collect()
}

/// **The block itself, and it waits on this thread's message queue as well as on the
/// doorbell** - because a thread that owns a window may not sleep through that window's
/// messages.
///
/// This thread owns the tab strip (`crate::shell::tab_strip::create` is called from
/// [`place_strip`]), the one member of the overlay family that *catches* the mouse and
/// lives here rather than on the pump. A condvar cannot hear a click: with a bar on
/// screen the deadline above is the next minute boundary, so a click on a tab was
/// answered up to a minute later, Windows drew the ghost `NiriWin tab strip (Not
/// Responding)` over it after five seconds and offered to end the process, and the
/// click landed only when some unrelated event happened to push a command. Every wait
/// on this thread goes through here for that reason.
///
/// `MWMO_INPUTAVAILABLE` closes the lost-wakeup race the condvar closed by holding the
/// lock: a message posted between the emptiness check above and this call is already in
/// the queue, and this returns at once instead of waiting past it. Nothing spins on it -
/// [`pump_own_messages`] drains the queue with `PM_REMOVE` on every pass.
fn wait(timeout: Duration) {
    unsafe {
        MsgWaitForMultipleObjectsEx(
            None,
            timeout.as_millis().min(u32::MAX as u128) as u32,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        );
    }
}

/// **The minute wake's own deadline** (`spec.md` §8): the wall clock's next minute
/// boundary, plus a small margin so a scheduling jitter of a few milliseconds cannot
/// wake this thread just short of it and read the old minute back.
fn until_next_minute() -> Duration {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    Duration::from_secs(60 - now.as_secs() % 60) + Duration::from_millis(50)
}

fn apply(
    gpu: &Gpu,
    live: &mut HashMap<MonitorId, Live>,
    overviews: &mut HashMap<MonitorId, Overview>,
    strips: &mut Strips,
    cmd: Command,
) {
    match cmd {
        Command::Raise {
            monitor,
            work,
            participants,
            focused,
            motion,
            asked,
        } => {
            let l = match live.entry(monitor) {
                std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::hash_map::Entry::Vacant(e) => match create(gpu, monitor, work) {
                    Some(l) => e.insert(l),
                    None => return,
                },
            };
            // **Reconfiguration snaps; a gesture moves** (spec §8). The work area
            // changed under an episode already in flight - a DPI change, a monitor
            // arriving, a resolution change - and animating the stand-ins already on
            // screen through that would show an interpolation between two coordinate
            // systems, which means nothing. `reconfigured` says so to `retarget` below.
            let area = crate::shell::appbars::with_bands(monitor, work);
            let reconfigured = (l.work, l.area) != (work, area);
            if reconfigured {
                (l.work, l.area) = (work, area);
                l.dpi = monitors::dpi_of(monitor);
                l.needs_paint = true;
                let _ = l.surface.stretch(area.2, area.3);
                let _ = l.flight_surface.resize(area.2, area.3);
                l.flight_painted = None;
                unsafe {
                    let _ = SetWindowPos(l.drag, None, work.0, work.1, work.2, work.3, SWP_NOACTIVATE | SWP_NOZORDER);
                    for h in [l.curtain, l.flight] {
                        let _ = SetWindowPos(h, None, area.0, area.1, area.2, area.3, SWP_NOACTIVATE | SWP_NOZORDER);
                    }
                }
            }
            // Before `retarget`: DWM stacks thumbnails in registration order, and the desk
            // goes under the stand-ins.
            if !l.up {
                cover(l, monitor);
            } else if reconfigured {
                push_desk(l);
                dress(l, monitor);
            }
            slide(l, monitor, motion, motion::tuning(Rider::Mirror(motion)), reconfigured);
            retarget(
                l,
                &participants,
                motion::tuning(Rider::Mirror(motion)),
                reconfigured,
            );
            l.focused = focused;
            let fresh = !l.up;
            if fresh {
                // The stand-ins go on their start rectangles before anyone can see the
                // curtain: shown first, it composed a frame of desk alone - every window
                // gone. A curtain already up pushes them on its next frame anyway.
                push_thumbnails(l);
                corners::set_covered(true);
                l.up = true;
                l.lead = Some(asked);
                paint_curtain(gpu, l);
                // The strips first: they come up from their windows to stand over the curtain, which
                // then opens beneath them and the frame, never over either, not for a frame.
                strips.iter_mut().filter(|((m, _), _)| *m == monitor).for_each(|(_, s)| lift_strip(s, l));
                zorder::put(l.curtain, zorder::Tier::Curtain, None, SWP_SHOWWINDOW);
                show_flight_ring(gpu, l);
                // The chord sheet stays over the switch it is held for.
                crate::shell::chord_sheet::lift();
            }
            l.reported = false;
            if fresh {
                tell_when_composed();
            } else {
                tell_shown();
            }
        }
        Command::Lower { monitor } => {
            if let Some(l) = live.get_mut(&monitor) {
                l.up = false;
                l.reported = false;
                l.focused = None;
                // The ring goes back to the publisher at rest, which has been pushing
                // the *landing* rectangle all along and was put there, under the curtain,
                // at the settle - so it neither moves nor resizes here.
                let hint = l.ring_hint;
                timed("lower: ring", || show_ring(gpu, l, hint));
                timed("lower: hide", || unsafe {
                    let _ = ShowWindow(l.seam, SW_HIDE);
                    // Off the screen at once: nothing fades behind a lowered curtain.
                    l.hint.aim(None, false, (1.0, 1.0), (1.0, 1.0));
                    let _ = ShowWindow(l.curtain, SW_HIDE);
                    let _ = ShowWindow(l.flight, SW_HIDE);
                });
                // Thumbnails go only after the curtain is hidden: released first, DWM
                // composed one frame of a bare black curtain - the switch's flicker.
                timed("lower: thumbnails", || {
                    release_thumbnails(l);
                    uncover(l);
                });
            }
            // **The strip's ride ends here, not on a settled spring** (`spec.md` §8):
            // exactly the ring's own timing, one column over. It snaps back to the
            // model's own rectangle and catches the mouse again.
            for s in strips.iter_mut().filter(|((m, _), _)| *m == monitor).map(|(_, s)| s) {
                rest_strip(s);
            }
        }
        Command::Hints { monitor, hints } => {
            if let Some(l) = live.get_mut(&monitor) {
                l.over_overview = overviews.contains_key(&monitor);
                show_hints(gpu, l, monitor, &hints);
            } else {
                // No monitor to draw the flight on: it lands at once, or its window stays hidden.
                for h in &hints {
                    if let OverlayHint::DragFlight { id, .. } = h {
                        report_flight(*id);
                    }
                }
            }
        }
        Command::Close { monitor } => {
            // Strip windows are kept across monitors, so they are withdrawn rather than torn
            // down - exactly what an empty hint list would have done, had there still been
            // a monitor for the model to publish one for.
            place_strips(gpu, strips, live, monitor, Vec::new());
            if let Some(mut l) = live.remove(&monitor) {
                // The windows were created on this thread and are destroyed on it, and
                // the thumbnails go first: a handle whose destination window has died
                // is the overnight leak ticket 34 is about.
                release_thumbnails(&mut l);
                if let Some(t) = l.drag_thumb.as_ref().filter(|t| t.flight.is_some()) {
                    report_flight(t.id);
                }
                drop_drag_thumb(&mut l);
                uncover(&mut l);
                unsafe {
                    for h in [l.mark, l.drag, l.flight, l.ring, l.seam, l.curtain] {
                        let _ = DestroyWindow(h);
                    }
                }
            }
            // Both sets go with the monitor: a `MonitorId` that left never comes back as itself.
            release_overview(overviews, monitor);
        }
        Command::BarPaint { monitor } => paint_frames(gpu, &[monitor]),
        Command::FrameSync { monitor, under, hwnd, w, h } => {
            FRAME_SURFACES.with(|f| {
                let mut f = f.borrow_mut();
                match f.entry((monitor, under)) {
                    std::collections::hash_map::Entry::Occupied(mut e) => {
                        let (surface, ow, oh) = e.get_mut();
                        if *ow != w || *oh != h {
                            let _ = surface.resize(w, h);
                            *ow = w;
                            *oh = h;
                        }
                    }
                    std::collections::hash_map::Entry::Vacant(e) => {
                        if let Ok(surface) = gpu.surface(Kind::Frame, as_hwnd(hwnd), w, h) {
                            e.insert((surface, w, h));
                        }
                    }
                }
            });
            paint_frames(gpu, &[monitor]);
        }
        Command::FramePaint => {}
        Command::Mock { request, done } => done(crate::shell::mock::paint_hits(&gpu.kit, &request)),
        Command::FrameClose { monitor, only_under } => {
            FRAME_SURFACES.with(|f| f.borrow_mut().retain(|k, _| k.0 != monitor || (only_under && !k.1)));
            if only_under {
                crate::shell::skin::forget_under(monitor);
            } else {
                crate::shell::skin::forget(monitor);
            }
        }
        Command::StripPlace { monitor, strips: specs } => place_strips(gpu, strips, live, monitor, specs),
        Command::StripPaint => {
            for s in strips.values() {
                crate::shell::tab_strip::paint(gpu, &s.surface, s.size.0, s.size.1, s.dpi, &s.content);
            }
        }
        Command::OverviewScene { monitor, hwnd, w, h, picture, tiles } => {
            match overviews.entry(monitor) {
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    let o = e.get_mut();
                    if o.w != w || o.h != h {
                        let _ = o.surface.resize(w, h);
                        (o.w, o.h) = (w, h);
                    }
                }
                std::collections::hash_map::Entry::Vacant(e) => {
                    if let Ok(surface) = gpu.surface(Kind::Overview, as_hwnd(hwnd), w, h) {
                        e.insert(Overview { surface, w, h, hwnd: as_hwnd(hwnd), picture: Picture::default(), tiles: Vec::new(), imaged: Vec::new(), dirty: false });
                    }
                }
            }
            if let Some(o) = overviews.get_mut(&monitor) {
                stage_overview(o, picture, tiles);
                // The chrome's springs retargeted with the tiles', before this pass steps
                // either: a frame and the tiles it surrounds glide on the same frame.
                overview_ui::reconcile(monitor, &o.picture);
                o.dirty = true;
            }
            // The overview window was just raised (topmost) by the pump: whatever the model's hints
            // already put up for this monitor goes back above it, whichever thread spoke last.
            if let Some(l) = live.get_mut(&monitor) {
                l.over_overview = true;
                raise_over_overview(l);
            }
        }
        Command::OverviewPaint { monitor } => {
            if let Some(o) = overviews.get_mut(&monitor) {
                o.dirty = true;
            }
        }
        // Taken by the loop before it gets here: the flash is the loop's, not a monitor's.
        Command::CornerFlash { .. } => {}
        Command::OverviewClose { monitor } => {
            // The window is already hidden (`overview_ui::lower`).
            release_overview(overviews, monitor);
            // Read after the release, so `live` is what leaked rather than this session's own.
            let (reg, unreg, pushed, failed) = thumbnail_counters();
            crate::shell::log::Log::open(&crate::shell::log::data_dir(), "manager").line(&format!(
                "overview down; thumbs reg {reg} unreg {unreg} live {} frames {pushed} refused {failed}",
                reg - unreg
            ));
        }
    }
}

/// **A monitor's overview set let go**: its thumbnails first, then the chrome's springs and
/// the session's icon handles ([`overview_ui::forget`]).
fn release_overview(overviews: &mut HashMap<MonitorId, Overview>, monitor: MonitorId) {
    if let Some(o) = overviews.remove(&monitor) {
        o.tiles.into_iter().for_each(|t| release(t.s.thumb));
    }
    overview_ui::forget(monitor);
}

fn as_hwnd(h: isize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

/// Add, retarget and retire stand-ins in one pass. A stand-in already on screen keeps
/// its position **and its velocity** and is simply aimed elsewhere - the difference
/// between a strip that flows under repeated keystrokes and one that stutters.
///
/// `snap` is `true` exactly when this pass carries a reconfiguration (the work area
/// changed) rather than a gesture: every stand-in, old and new alike, lands on its
/// target at rest instead of springing there, by [`Spring::snap`] rather than
/// [`Spring::retarget`] or a `from` equal to `to`.
fn retarget(l: &mut Live, participants: &[Participant], tuning: (f32, f32), snap: bool) {
    // **New stand-ins are registered in the real z-order, deepest first.** DWM composes
    // thumbnails in registration order, so registering in the order the model listed the
    // participants drew a float - which the model appends last - in front of every column
    // for the length of the episode, on every scroll. The depth comes from the same
    // ordinary band the layer's own raise is anchored to, so there is one answer to
    // "where is this window in the stack" and not two.
    // **A sticky float is drawn over everything in the episode**, desks included: it is the
    // one picture that does not slide. DWM composes in registration order, so it goes last,
    // and one already standing is registered again - a desk a switch added since is above it.
    for p in participants.iter().filter(|p| p.sticky) {
        if let Some(s) = l.stand_ins.iter_mut().find(|s| s.id == p.id) {
            release(std::mem::take(&mut s.thumb));
            s.pushed = None;
        }
    }
    let fresh: Vec<&Participant> = participants
        .iter()
        .filter(|p| !p.sticky && !l.stand_ins.iter().any(|s| s.id == p.id))
        .collect();
    // Walking every top-level window is a pass of work a held key paid on every repeat;
    // only a newcomer needs a depth.
    let band = if fresh.is_empty() { Vec::new() } else { zorder::ordinary_band() };
    let work_w = l.work.2 as f64;
    let depths: Vec<usize> = fresh
        .iter()
        .map(|p| {
            // **A stand-in of the strip that does not travel goes to the very bottom -
            // but only when it would otherwise hide the whole crossing.** Columns never
            // overlap at rest, so their order among themselves is invisible except in the
            // one episode where a column crosses the screen, and there the still column is
            // the pilot's: moving a column swaps it with its neighbour while the viewport
            // follows it, so the neighbour travels and the pilot does not. Two full-width
            // columns doing that showed nothing moving at all, the whole swap sweeping
            // past behind a thumbnail of the screen - which is what this rule is for. A
            // narrower pilot leaves the traveller visible on either side of it, and there
            // the desktop's own order is the right one: the strip slides *under* the
            // window the user is moving, not over it. The floating layer is not re-ordered
            // here, raised or sunken: there the depth is the layer's own answer and is
            // visible.
            //
            // "Does not travel" is a whole pixel and not equality: the strip's
            // arithmetic lands a column that did not move on its old coordinate plus a
            // few times ten-to-the-minus-thirteen, and nobody can see that either.
            let still = (p.from.x - p.to.x).abs() < 1.0 && (p.from.y - p.to.y).abs() < 1.0;
            // A tab being hidden slides *under* the visible one, so it goes to the bottom.
            // shortcut: a visible tab already standing from an earlier episode is below every
            // fresh stand-in, so a tuck mid-flight is drawn over it; rare, and it still fades.
            if p.tucking || (!p.floating && still && zorder::hides_the_crossing(p.to.w, work_w)) {
                return usize::MAX;
            }
            let hwnd = crate::shell::win::hwnd_of(p.id);
            band.iter().position(|h| *h == hwnd).unwrap_or(0)
        })
        .collect();
    // Where each stand-in lands in DWM's composition, bottom first: one already standing
    // keeps its place, every one registered now goes above them in registration order.
    let mut rank: HashMap<WindowId, usize> = l.stand_ins.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
    let mut thumbs: HashMap<WindowId, isize> = HashMap::new();
    let order = zorder::deepest_first(&depths).into_iter().map(|i| fresh[i].id);
    for (n, id) in order.chain(participants.iter().filter(|p| p.sticky).map(|p| p.id)).enumerate() {
        let thumb = register(l.curtain, id);
        rank.insert(id, usize::MAX / 2 + n);
        match l.stand_ins.iter_mut().find(|s| s.id == id) {
            Some(s) => s.thumb = thumb,
            None => {
                thumbs.insert(id, thumb);
            }
        }
    }

    let mut kept: Vec<StandIn> = Vec::with_capacity(participants.len());
    for p in participants {
        let to = stage(l.work, p.to);
        match l.stand_ins.iter().position(|s| s.id == p.id) {
            Some(i) => {
                let mut s = l.stand_ins.remove(i);
                match snap {
                    true => s.spring.snap(to),
                    false => s.spring.relaunch(to, tuning),
                }
                s.percent = p.opacity;
                kept.push(s);
            }
            None => {
                // A fresh stand-in born during a reconfiguration is born on its target -
                // the same "a surface's first publication is not motion" property the
                // spring already gives for free, spelled out here rather than relying on
                // a `from` that happens to equal `to`.
                let from = if snap { to } else { stage(l.work, p.from) };
                kept.push(StandIn {
                    id: p.id,
                    thumb: thumbs.get(&p.id).copied().unwrap_or(0),
                    spring: Spring::launched(from, to, tuning),
                    pushed: None,
                    fade: match (snap, p.opening, p.tucking) {
                        (false, true, _) => Some(Spring::launched([0.0], [255.0], tuning)),
                        (false, _, true) => Some(Spring::launched([255.0], [0.0], tuning)),
                        _ => None,
                    },
                    percent: p.opacity,
                    source: None,
                });
            }
        }
    }
    // Whatever is left in `stand_ins` is no longer a participant: release it now.
    release_thumbnails(l);
    // Kept bottom first, as DWM stacks them: the flight ring reads who is above whom here.
    kept.sort_by_key(|s| rank.get(&s.id).copied().unwrap_or(0));
    l.stand_ins = kept;
}

/// One stand-in's rectangle, clamped to the stage: the curtain plus one work area of
/// slack on either side and two above and below - a workspace's block travels a work area
/// and overview's gap, and is clamped nowhere on the way, or it would fall out of step with
/// the desktop sliding beside it ([`Slide`]).
///
/// A column that leaves the viewport travels to a strip coordinate that can be thousands
/// of pixels away - measured at 4800 px on the live desktop - and the spring then spends
/// a full second crossing ground nobody can see, holding the curtain up all the while.
/// Clamping the endpoints bounds every animation to what is actually on screen; a
/// stand-in still slides out through the edge, it just stops once it is gone.
fn stage(work: (i32, i32, i32, i32), r: Rect) -> [f32; 4] {
    let (x0, y0, w, h) = (work.0 as f64, work.1 as f64, work.2 as f64, work.3 as f64);
    [
        r.x.clamp(x0 - w, x0 + 2.0 * w) as f32,
        r.y.clamp(y0 - 2.0 * h, y0 + 2.0 * h) as f32,
        r.w as f32,
        r.h as f32,
    ]
}

/// **The overview set, given a new scene**: leavers released ([`overview_ui::thumbs_gone`]),
/// newcomers registered in the scene's z-order (column tiles, then floats - DWM stacks
/// thumbnails in registration order) and born at rest at their slots, survivors sprung by
/// overview's tile rule ([`overview_ui::drive_tile`]). No dying tile: nothing of ours is
/// drawn over a thumbnail, so a departed window has nothing left to shrink.
fn stage_overview(o: &mut Overview, picture: Picture, scene: Vec<(SceneTile, Label)>) {
    let want: Vec<WindowId> = scene.iter().map(|(t, _)| t.id).collect();
    let have: Vec<WindowId> = o.tiles.iter().map(|t| t.s.id).collect();
    let gone = overview_ui::thumbs_gone(&have, &want);
    let (left, mut kept): (Vec<OverTile>, Vec<OverTile>) = std::mem::take(&mut o.tiles).into_iter().partition(|t| gone.contains(&t.s.id));
    left.into_iter().for_each(|t| release(t.s.thumb));
    let (motion, direct) = (picture.motion, picture.direct);
    for (st, label) in scene {
        let target = overview_ui::rect_f(st.rect);
        let mut t = match kept.iter().position(|t| t.s.id == st.id) {
            Some(i) => {
                let mut t = kept.remove(i);
                overview_ui::drive_tile(&mut t.s.spring, target, motion, direct);
                t
            }
            None => {
                let tuning = motion::tuning(Rider::Mirror(Motion::Overview));
                let s = StandIn { id: st.id, thumb: 0, spring: Spring::new(target, target, tuning), pushed: None, fade: None, percent: 100, source: None };
                OverTile { s, step: 0, label: Label { title: String::new(), icon: 0 } }
            }
        };
        // A registration that failed is asked again with every scene, as it always was.
        if t.s.thumb == 0 {
            t.s.thumb = register(o.hwnd, st.id);
            t.s.source = st.cut.and_then(|cut| cut_of(t.s.thumb, cut));
            t.s.pushed = None;
        }
        (t.step, t.label) = (st.step, label);
        o.tiles.push(t);
    }
    // A window the scene named twice: one stand-in, the other let go.
    kept.into_iter().for_each(|t| release(t.s.thumb));
    o.picture = picture;
}

/// A float's cut (`Tile::shown`, fractions of the window) in its thumbnail's source pixels;
/// `None` while DWM reports no source size.
fn cut_of(thumb: isize, cut: Rect) -> Option<RECT> {
    let sz = source_size(thumb)?;
    let (w, h) = (f64::from(sz.cx), f64::from(sz.cy));
    let px = |v: f64| v.round() as i32;
    Some(RECT { left: px(cut.x * w), top: px(cut.y * h), right: px(cut.right() * w), bottom: px(cut.bottom() * h) })
}

/// The size DWM reports for a thumbnail's source; `None` until it has shown an image.
fn source_size(thumb: isize) -> Option<SIZE> {
    unsafe { DwmQueryThumbnailSourceSize(thumb) }.ok().filter(|sz| sz.cx > 0 && sz.cy > 0)
}

/// **One frame of an overview**: every stand-in of its set pushed where its spring is (only
/// if DWM does not hold that already), then the one draw - chrome, and the under-layer at the
/// same rectangles, so a plate and its tile are never a frame apart.
fn draw_overview(gpu: &Gpu, o: &mut Overview, monitor: MonitorId) {
    for t in o.tiles.iter_mut() {
        // The first frame DWM has a source size for is the first image.
        if t.s.thumb != 0 && !o.imaged.contains(&t.s.id) && source_size(t.s.thumb).is_some() {
            o.imaged.push(t.s.id);
        }
        let local = stepped(rect_of_f(t.s.spring.pos()), t.step);
        push_one(&mut t.s, local, (o.w, o.h));
    }
    let under: Vec<(WindowId, &Label, [f32; 4], bool)> =
        o.tiles.iter().map(|t| (t.s.id, &t.label, t.s.spring.pos(), o.imaged.contains(&t.s.id))).collect();
    overview_ui::paint(gpu, &o.surface, o.w, o.h, monitor, &o.picture, &under);
}

/// A spring's rectangle as whole pixels, edge by edge.
fn rect_of_f(r: [f32; 4]) -> RECT {
    RECT {
        left: r[0].round() as i32,
        top: r[1].round() as i32,
        right: (r[0] + r[2]).round() as i32,
        bottom: (r[1] + r[3]).round() as i32,
    }
}

/// A tile's thumbnail, stepped down out of a tabbed column's spine band.
fn stepped(r: RECT, step: i32) -> RECT {
    RECT {
        top: (r.top + step).min(r.bottom),
        ..r
    }
}

/// **What the curtain is when nothing is drawn on it: nothing.** The closure is empty
/// and that is the whole of the picture - premultiplied alpha of zero on a
/// DirectComposition swap chain is a hole, so the gaps between the stand-ins show the
/// real desktop rather than a flat near-black. The strip looks like that at rest, and
/// the curtain has no business looking different.
///
/// The real windows have already been placed by the time the stand-ins fly, so the hole
/// alone showed them on their targets before the pictures got there. The desk
/// ([`cover`]) closes that: a live thumbnail of the desktop under every stand-in, so the
/// gaps still show the desktop - wallpaper and icons - and not the windows. Anything
/// that is not a participant on this monitor hides under it for the length of the spring.
///
/// A function rather than a block in the frame loop because the raise has to paint too,
/// **before** it shows the window: the swap chain may still hold an older picture.
fn paint_curtain(gpu: &Gpu, l: &mut Live) {
    l.needs_paint = false;
    // A sliding desktop's gap is overview's backdrop, as between two of its rows.
    let gap = l.slide.is_some().then(overview_ui::backdrop);
    let _ = gpu.draw(&l.surface, 96, |kit| {
        if let Some(c) = gap {
            kit.fill_rect(0.0, 0.0, 1.0, 1.0, c, 1.0);
        }
    });
}

fn register(dest: HWND, id: WindowId) -> isize {
    register_hwnd(dest, crate::shell::win::hwnd_of(id))
}

fn register_hwnd(dest: HWND, src: HWND) -> isize {
    match unsafe { DwmRegisterThumbnail(dest, src) } {
        Ok(t) => {
            REGISTERED.fetch_add(1, Ordering::Relaxed);
            t
        }
        Err(_) => 0,
    }
}

/// Put the desk under this episode's stand-ins. A failed register leaves the curtain the
/// hole it always was: the old look, not a blank screen.
fn cover(l: &mut Live, monitor: MonitorId) {
    l.desk = register_hwnd(l.curtain, unsafe { GetShellWindow() });
    push_desk(l);
    dress(l, monitor);
}

/// The empty desk's shell on the desk, registered anew: DWM stacks thumbnails as they were registered.
fn dress(l: &mut Live, monitor: MonitorId) {
    release(std::mem::take(&mut l.dress));
    if let Some((h, origin)) = crate::shell::frame::under(monitor) {
        l.dress = register_hwnd(l.curtain, h);
        place_copy(l.dress, l.area, 0, origin);
    }
}

/// Aim the desk at the curtain's own rectangle. The desktop window spans every monitor, so
/// the source is cut out of it in its own coordinates.
fn push_desk(l: &Live) {
    place_desk(l.desk, l.area, 0);
}

/// One desk thumbnail, the curtain's worth of desktop, its top `y` pixels down the curtain.
fn place_desk(desk: isize, work: (i32, i32, i32, i32), y: i32) {
    let mut origin = RECT::default();
    let _ = unsafe { GetWindowRect(GetShellWindow(), &mut origin) };
    place_copy(desk, work, y, (origin.left, origin.top));
}

/// The curtain's worth of a window whose corner is `origin` on the screen.
fn place_copy(desk: isize, work: (i32, i32, i32, i32), y: i32, origin: (i32, i32)) {
    if desk == 0 {
        return;
    }
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_RECTSOURCE | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
        rcDestination: RECT { left: 0, top: y, right: work.2, bottom: y + work.3 },
        rcSource: desk_source(work, origin),
        opacity: 255,
        fVisible: BOOL::from(true),
        fSourceClientAreaOnly: BOOL::from(false),
    };
    if unsafe { DwmUpdateThumbnailProperties(desk, &props) }.is_err() {
        PUSH_FAILED.fetch_add(1, Ordering::Relaxed);
    }
}

fn desk_source(work: (i32, i32, i32, i32), origin: (i32, i32)) -> RECT {
    let (left, top) = (work.0 - origin.0, work.1 - origin.1);
    RECT { left, top, right: left + work.2, bottom: top + work.3 }
}

/// **A workspace switch slides the desktop with its windows** ([`Slide`]). A switch on top
/// of one in flight goes on from where the copy arriving so far is - now the one leaving -
/// at its speed; a strip raise leaves a slide alone, and a reconfiguration ends it.
fn slide(l: &mut Live, monitor: MonitorId, motion: Motion, tuning: (f32, f32), snap: bool) {
    if snap {
        if let Some(s) = l.slide.take() {
            release(s.desk);
        }
        return;
    }
    let Motion::Workspace { dy } = motion else {
        return;
    };
    let dy = dy as f32;
    match l.slide.as_mut() {
        Some(s) => {
            let at = s.offset.pos()[0] - s.dy;
            // The old target stands at nought in the arriving copy's terms: `dy` is what this switch adds.
            s.offset = Spring::with_velocity([at], [0.0], s.offset.velocity(), tuning);
            s.offset.relaunch([dy], tuning);
            s.dy = dy;
        }
        // No desk, no slide: the curtain is the hole it was.
        None if l.desk != 0 => {
            let desk = register_hwnd(l.curtain, unsafe { GetShellWindow() });
            if desk == 0 {
                return;
            }
            // The arriving desk was registered over the dress: that goes over both again.
            dress(l, monitor);
            l.slide = Some(Slide { desk, dy, offset: Spring::launched([0.0], [dy], tuning), pushed: None });
            l.needs_paint = true;
        }
        None => return,
    }
    push_slide(l);
}

/// Both desks where the slide's spring has got to; nothing when it has not moved a pixel.
fn push_slide(l: &mut Live) {
    let Some(s) = l.slide.as_mut() else {
        return;
    };
    let at = s.offset.pos()[0];
    if s.pushed == Some(at.round() as i32) {
        return;
    }
    s.pushed = Some(at.round() as i32);
    place_desk(l.desk, l.area, at.round() as i32);
    place_desk(s.desk, l.area, (at - s.dy).round() as i32);
}

fn uncover(l: &mut Live) {
    if let Some(s) = l.slide.take() {
        release(s.desk);
    }
    release(std::mem::take(&mut l.dress));
    release(std::mem::take(&mut l.desk));
}

fn release_thumbnails(l: &mut Live) {
    for s in l.stand_ins.drain(..) {
        release(s.thumb);
    }
}

/// **The one release of a stand-in's thumbnail**, for both sets, counted.
fn release(thumb: isize) {
    if thumb != 0 {
        unsafe {
            let _ = DwmUnregisterThumbnail(thumb);
        }
        UNREGISTERED.fetch_add(1, Ordering::Relaxed);
    }
}

/// One frame of stand-in geometry, in curtain-local coordinates. DWM composes the
/// source window into the destination rectangle; nothing of ours is drawn on top,
/// because nothing of ours *can* be (issue 09).
fn push_thumbnails(l: &mut Live) {
    let work = l.area;
    for s in l.stand_ins.iter_mut() {
        let (x, y, w, h) = s.spring.rect();
        let local = RECT {
            left: x - work.0,
            top: y - work.1,
            right: x - work.0 + w,
            bottom: y - work.1 + h,
        };
        push_one(s, local, (work.2, work.3));
    }
}

/// **The one push of a stand-in, for both sets**: `local` is where it goes in its
/// destination's pixels, `area` that destination's size - off it (with some slack) the
/// thumbnail is hidden. Nothing DWM already holds is pushed again.
fn push_one(s: &mut StandIn, local: RECT, area: (i32, i32)) {
    if s.thumb == 0 {
        return;
    }
    let visible = local.right > -OFFSCREEN_SLACK
        && local.left < area.0 + OFFSCREEN_SLACK
        && local.bottom > -OFFSCREEN_SLACK
        && local.top < area.1 + OFFSCREEN_SLACK;
    let opacity = opacity_of(s.fade.as_ref(), s.percent);
    // DWM already holds this; telling it again is a cross-process call for nothing -
    // and a hidden stand-in's moving rectangle is nothing anyone can see.
    if s.pushed == Some((local, visible, opacity)) || (!visible && s.pushed.is_some_and(|p| !p.1)) {
        return;
    }
    // The cut goes with the first push and stays: DWM keeps a property until told otherwise.
    let (cut, source) = match (s.pushed, s.source) {
        (None, Some(r)) => (DWM_TNP_RECTSOURCE, r),
        _ => (0, RECT::default()),
    };
    let props = DWM_THUMBNAIL_PROPERTIES {
        dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | cut,
        rcDestination: local,
        rcSource: source,
        opacity,
        fVisible: BOOL::from(visible),
        fSourceClientAreaOnly: BOOL::from(false),
    };
    if unsafe { DwmUpdateThumbnailProperties(s.thumb, &props) }.is_err() {
        PUSH_FAILED.fetch_add(1, Ordering::Relaxed);
        return;
    }
    s.pushed = Some((local, visible, opacity));
}

/// **The drag thumbnail, withdrawn**: its registration, its window and its dress.
fn drop_drag_thumb(l: &mut Live) {
    if let Some(t) = l.drag_thumb.take() {
        if let Ok(mut q) = PICTURED.lock() {
            q.retain(|w| *w != t.id);
        }
        // The window's ring was held back while its picture left: it fades in now.
        if t.leave.is_some() {
            l.ring_fade.snap(0.0);
            l.ring_fade.aim(255.0, !motion::reduced(), motion::tuning(Rider::Control(Language::Fast)));
        }
        unsafe {
            for (thumb, _) in &t.thumbs {
                let _ = DwmUnregisterThumbnail(*thumb);
                UNREGISTERED.fetch_add(1, Ordering::Relaxed);
            }
            let _ = ShowWindow(l.drag, SW_HIDE);
            let _ = ShowWindow(l.mark, SW_HIDE);
        }
        l.mark_at = None;
    }
}

/// The window whose withdrawn picture is still on screen.
fn leaving_id(l: &Live) -> Option<WindowId> {
    l.drag_thumb.as_ref().filter(|t| t.leave.is_some()).map(|t| t.id)
}

/// **The drag thumbnail, withdrawn gently**: held where it last was, undressed, its window's ring
/// held back, until [`ThumbLeave`] says the window is back; then gone. No picture, nothing to do.
fn leave_drag_thumb(gpu: &Gpu, l: &mut Live) {
    let Some(t) = l.drag_thumb.as_mut().filter(|t| t.leave.is_none()) else {
        return;
    };
    t.leave = Some(ThumbLeave::default());
    t.flight = None;
    mark_drag_thumb(gpu, l, None, Look { floating: false, sticky: false });
    let hint = l.ring_hint;
    if !l.up {
        show_ring(gpu, l, hint);
    }
}

/// **The drag thumbnail, published**, from the model's `DragThumbnail` hint. One for the window
/// already shown retargets its size and opacity; a new window registers a thumbnail and shrinks
/// from the window's own size on the strip's tuning, opaque (the first frame of the lift).
fn show_drag_thumb(l: &mut Live, hint: &OverlayHint, tune: Tunings) {
    let OverlayHint::DragThumbnail { id, from, w, h, grip, opacity, floating, sticky, ref parts } = *hint else {
        return;
    };
    let to = [w as f32, h as f32];
    let opacity = (opacity.clamp(0.0, 1.0) * 255.0) as f32;
    let look = Look { floating, sticky };
    if let Some(t) = l.drag_thumb.as_mut().filter(|t| t.id == id && t.leave.is_none()) {
        (t.grip, t.look) = (grip, look);
        t.motion.aim(to, opacity, tune.animate, tune.glide, tune.fade);
        return;
    }
    drop_drag_thumb(l);
    // A window is one picture filling the whole; a column one per window it names.
    let named = if parts.is_empty() { vec![(id, Rect::new(0.0, 0.0, 1.0, 1.0))] } else { parts.clone() };
    let thumbs: Vec<(isize, Rect)> = named.iter().map(|(id, at)| (register(l.drag, *id), *at)).filter(|(t, _)| *t != 0).collect();
    if thumbs.is_empty() {
        return;
    }
    let from = [from.w as f32, from.h as f32];
    let motion = ThumbGlide::lift(from, to, opacity, tune.animate, tune.glide, tune.fade);
    l.drag_thumb = Some(DragThumb { id, thumbs, motion, grip, look, pushed: None, flight: None, leave: None, told: false });
    let work = l.work;
    unsafe {
        // Right by the curtain, and below the seam, which is placed above this window; over
        // overview (topmost, the curtain lowered) above it, below the seam.
        if l.over_overview {
            zorder::put(l.drag, zorder::Tier::Carried, Some(work), SWP_SHOWWINDOW);
        } else {
            let _ = SetWindowPos(l.drag, Some(l.curtain), work.0, work.1, work.2, work.3, SWP_NOACTIVATE);
            let _ = ShowWindow(l.drag, SW_SHOWNA);
        }
    }
}

/// **The drag windows over overview**: the thumbnail (also the flight), its dress and the insert hint,
/// put back at the top of the topmost band, the hint above the picture. Overview's own raise puts its
/// window at the top on every picture, so this runs after each one; windows not on screen are left be.
fn raise_over_overview(l: &mut Live) {
    unsafe {
        let keep = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if l.drag_thumb.is_some() {
            zorder::put(l.drag, zorder::Tier::Carried, None, Default::default());
            if l.mark_at.is_some() {
                let _ = SetWindowPos(l.mark, Some(l.drag), 0, 0, 0, 0, keep);
            }
        }
        if IsWindowVisible(l.seam).as_bool() {
            zorder::put(l.seam, zorder::Tier::Carried, None, Default::default());
        }
    }
}

/// **The thumbnail of a dropped window flies to its slot** (`to`, screen coordinates), from the
/// rectangle it last had, and `DragFlightSettled` follows when it lands. With no thumbnail to fly
/// (none was shown, none was ever drawn, or motion is off) it lands at once. A hint for a
/// flight under way retargets it.
fn fly_drag_thumb(gpu: &Gpu, l: &mut Live, id: WindowId, to: Rect) {
    let work = l.work;
    let from = l.drag_thumb.as_ref().filter(|t| t.id == id && t.leave.is_none()).and_then(|t| t.pushed.map(|(r, _)| r));
    match (l.drag_thumb.as_mut().filter(|t| t.leave.is_none()), from) {
        // A flight under way keeps its spring and its speed; only the destination moves.
        (Some(t), _) if t.id == id && t.flight.is_some() => {
            let to = [to.x as f32 - work.0 as f32, to.y as f32 - work.1 as f32, to.w as f32, to.h as f32];
            if let Some(f) = t.flight.as_mut() {
                f.aim(to, motion::tuning(Rider::Mirror(Motion::Strip)));
            }
        }
        (Some(t), Some(r)) if t.id == id && motion::animates(Motion::Strip) => {
            let to = [to.x as f32 - work.0 as f32, to.y as f32 - work.1 as f32, to.w as f32, to.h as f32];
            let from = [r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32];
            t.flight = Some(Spring::launched(from, to, motion::tuning(Rider::Mirror(Motion::Strip))));
            let fade = Tunings::now().fade;
            t.motion.land(true, fade);
        }
        _ => {
            match l.drag_thumb.as_ref().is_some_and(|t| t.id == id) {
                true => leave_drag_thumb(gpu, l),
                false => drop_drag_thumb(l),
            }
            report_flight(id);
        }
    }
}

/// One frame of the drag thumbnail: its size one step on, its corner from the live cursor and
/// the grip, in this window's local coordinates. Nothing is pushed that DWM already holds.
fn travel_drag_thumb(gpu: &Gpu, l: &mut Live, dt: f32) {
    let (work, marked) = (l.work, l.mark_at.is_some());
    let Some(t) = l.drag_thumb.as_mut() else {
        return;
    };
    // A frame has passed since the first push: DWM composed it, the window under it may go.
    if t.pushed.is_some() && !t.told {
        t.told = true;
        if let Ok(mut q) = PICTURED.lock() {
            q.push(t.id);
        }
        overlay::wake();
    }
    if let Some(leave) = t.leave.as_mut() {
        if leave.step(is_hidden(t.id), dt * 1000.0) {
            drop_drag_thumb(l);
        }
        return;
    }
    t.motion.step(dt);
    let opacity = t.motion.opacity();
    let local = if let Some(f) = t.flight.as_mut() {
        f.step(dt);
        let [x, y, w, h] = f.pos().map(|v| v.round() as i32);
        let landed = f.settled();
        let local = RECT { left: x, top: y, right: x + w, bottom: y + h };
        if landed {
            let id = t.id;
            leave_drag_thumb(gpu, l);
            report_flight(id);
            return;
        }
        local
    } else {
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            return;
        }
        let [w, h] = t.motion.size();
        let (w, h) = (w.round() as i32, h.round() as i32);
        let left = cursor.x - (t.grip.0 * w as f64).round() as i32 - work.0;
        let top = cursor.y - (t.grip.1 * h as f64).round() as i32 - work.1;
        RECT { left, top, right: left + w, bottom: top + h }
    };
    // The dress is its own surface, resized a frame behind the picture: drawn while the size
    // springs, it framed a rectangle the picture had already left (recording of 2026-12-04).
    let dressed = t.flight.is_none() && !t.motion.resizing();
    if t.pushed == Some((local, opacity)) && dressed == marked {
        return;
    }
    let (pw, ph) = ((local.right - local.left) as f64, (local.bottom - local.top) as f64);
    for (thumb, at) in &t.thumbs {
        // Each picture's rectangle inside the whole, from its fractions.
        let left = local.left + (at.x * pw).round() as i32;
        let top = local.top + (at.y * ph).round() as i32;
        let part = RECT { left, top, right: left + (at.w * pw).round() as i32, bottom: top + (at.h * ph).round() as i32 };
        let props = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
            rcDestination: part,
            rcSource: RECT::default(),
            opacity,
            fVisible: BOOL::from(true),
            fSourceClientAreaOnly: BOOL::from(false),
        };
        if unsafe { DwmUpdateThumbnailProperties(*thumb, &props) }.is_err() {
            PUSH_FAILED.fetch_add(1, Ordering::Relaxed);
            return;
        }
    }
    t.pushed = Some((local, opacity));
    // A flying picture is heading for its slot: the dress would only get in the way.
    let look = t.look;
    mark_drag_thumb(gpu, l, dressed.then_some(local), look);
}

/// **The carried picture, dressed**: the shadow, the frame in the target's colour (the accent for
/// the strip, `floating-ring`, `sticky-ring`) and a glyph naming the target in the top-left corner,
/// from the program's icon font. `rect` is the picture's, local to the drag window; `None` hides it.
fn mark_drag_thumb(gpu: &Gpu, l: &mut Live, rect: Option<RECT>, look: Look) {
    let Some(r) = rect else {
        unsafe {
            let _ = ShowWindow(l.mark, SW_HIDE);
        }
        l.mark_at = None;
        return;
    };
    let scale = l.dpi as f32 / 96.0;
    let margin = (14.0 * scale).round() as i32;
    let (pw, ph) = (r.right - r.left, r.bottom - r.top);
    let (w, h) = (pw + 2 * margin, ph + 2 * margin);
    let (rgb, glyph) = look.paint();
    let d = dress::now();
    if l.mark_painted != Some((pw, ph, look, rgb)) {
        if l.mark_painted.map(|(w, h, ..)| (w, h)) != Some((pw, ph)) {
            let _ = l.mark_surface.resize(w, h);
        }
        l.mark_painted = Some((pw, ph, look, rgb));
        let (m, t) = (margin as f32 / scale, 3.0f32);
        let (x, y, pw, ph) = (m, m, pw as f32 / scale, ph as f32 / scale);
        let _ = gpu.draw(&l.mark_surface, l.dpi, |kit| {
            // Outside the picture only: concentric strokes fading out make the soft shadow and
            // leave the picture itself untouched.
            for i in 0..10 {
                let (f, g) = (1.0 - i as f32 / 10.0, t + i as f32 + 0.5);
                kit.stroke_round_rect(x - g, y - g, pw + 2.0 * g, ph + 2.0 * g, 4.0 + i as f32, 1.0, 0x000000, 0.28 * f * f);
            }
            if d.on() {
                dress::ring(kit, &d, dress::Ring { hole: Box2::new(x, y, x + pw, y + ph), radius: 4.0, t, lap: 0.0, rgb, came: 1.0, a: 1.0 }, 1.0);
            } else {
                kit.stroke_round_rect(x - t / 2.0, y - t / 2.0, pw + t, ph + t, 4.0, t, rgb, 1.0);
            }
            kit.fill_round_rect(x, y, 30.0, 30.0, 4.0, rgb, 1.0);
            kit.text(x, y, 30.0, 30.0, glyph, 16.0, Weight::Icon, VAlign::Middle, if d.skin.own() { d.c.on } else { 0xFFFFFF }, 1.0);
        });
    }
    let at = (l.work.0 + r.left - margin, l.work.1 + r.top - margin);
    if l.mark_at != Some(at) {
        unsafe {
            let _ = SetWindowPos(l.mark, Some(l.drag), at.0, at.1, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        l.mark_at = Some(at);
    }
}

/// A stand-in's thumbnail opacity this frame: opaque unless it is fading in. A bouncy
/// tuning overshoots the spring, and DWM's byte cannot.
fn opacity_of(fade: Option<&Spring<1>>, percent: u8) -> u8 {
    let fade = fade.map_or(255.0, |f| f.pos()[0].round().clamp(0.0, 255.0));
    crate::shell::place::scaled(fade, percent)
}

/// One monitor's overlay family, from the one list the model publishes. The list is the
/// **whole** of what this monitor draws: a tenant absent from it is a tenant hidden, so
/// neither branch below may be skipped when the other one matched.
fn show_hints(gpu: &Gpu, l: &mut Live, monitor: MonitorId, hints: &[OverlayHint]) {
    // First: the seam below is stacked above the thumbnail's window when there is one.
    let thumb = hints.iter().find(|h| matches!(h, OverlayHint::DragThumbnail { .. }));
    let tune = Tunings::now();
    let flight = hints.iter().find_map(|h| match h {
        OverlayHint::DragFlight { id, to } => Some((*id, *to)),
        _ => None,
    });
    // A drop into the strip flies; any other withdrawal (every other end of the drag) removes it at once.
    match (flight, thumb) {
        (Some((id, to)), _) => fly_drag_thumb(gpu, l, id, to),
        (None, Some(hint)) => show_drag_thumb(l, hint, tune),
        (None, None) => leave_drag_thumb(gpu, l),
    }
    // The one hint window draws either kind: the rectangle the window will occupy, a new
    // column or a tile in a column - `(x, y, w, h)` on screen.
    let seam = hints.iter().find_map(|h| match h {
        OverlayHint::InsertionSeam { rect } | OverlayHint::JoinBar { rect } => Some((rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32)),
        _ => None,
    });
    let rect = seam.filter(|(_, _, w, h)| *w > 0 && *h > 0).map(|(x, y, w, h)| [x as f32, y as f32, w as f32, h as f32]);
    l.hint.aim(rect, tune.animate, tune.glide, tune.fade);
    place_hint(gpu, l);

    // **The one distance the model hands over unconverted**, and it stays that way: the
    // thickness is what the file spells, in logical pixels, because the renderer that
    // draws with it works in them. The scale is taken from the window, once, and only
    // where a window *rectangle* has to be named - see `show_ring`. Refreshed here
    // because a monitor's DPI is not a constant of its life: a display can be rescaled
    // under a running program.
    l.dpi = monitors::dpi_of(monitor);
    l.ring_hint = hints.iter().find_map(|h| match h {
        OverlayHint::FocusRing {
            id,
            rect,
            thickness,
            floating,
            sticky,
            ..
        } => Some((*id, *rect, *thickness, *floating, *sticky)),
        _ => None,
    });
    if let Some(corners) = hints.iter().find_map(|h| match h {
        OverlayHint::FocusRing { corners, .. } => Some(*corners),
        _ => None,
    }) {
        l.ring_corners = corners;
    }
    // While the curtain is up the frame loop owns the rectangle; taking it here would
    // teleport the ring to the landing spot the animation has not reached yet.
    if !l.up {
        let hint = l.ring_hint;
        show_ring(gpu, l, hint);
    }
}

/// The hint window where its glide has got to this frame, at its fade's alpha.
fn place_hint(gpu: &Gpu, l: &mut Live) {
    // Capped under 255: a click-through surface never reaches full layered alpha.
    match l.hint.view(overlay::CLICK_THROUGH_ALPHA) {
        Some(((x, y, w, h), alpha)) if w > 0 && h > 0 => unsafe {
            paint_hint(gpu, l, w, h);
            if alpha != l.seam_alpha {
                l.seam_alpha = alpha;
                let _ = SetLayeredWindowAttributes(l.seam, COLORREF(0), alpha, LWA_ALPHA);
            }
            // Directly above the carried picture's dress, else the curtain, and no higher: what a
            // foreign topmost window does with the space above us is not ours to override.
            // Over overview (topmost, and not the curtain's neighbour) it goes to the top of the band.
            if l.over_overview {
                zorder::put(l.seam, zorder::Tier::Carried, Some((x, y, w, h)), SWP_SHOWWINDOW);
            } else {
                let _ = SetWindowPos(l.seam, Some(if l.drag_thumb.is_some() { l.mark } else { l.curtain }), x, y, w, h, SWP_NOACTIVATE);
                let _ = ShowWindow(l.seam, SW_SHOWNA);
            }
        },
        _ => unsafe {
            let _ = ShowWindow(l.seam, SW_HIDE);
        },
    }
}

/// **The insert hint, drawn as overview draws its own**: the accent at half alpha, a full-accent
/// border and the ring's corner rounding, on a per-pixel-alpha surface like the ring's.
fn paint_hint(gpu: &Gpu, l: &mut Live, w: i32, h: i32) {
    let (accent, radius) = ring_look(l, false, false);
    let d = dress::now();
    if l.seam_painted == Some((w, h, accent, radius.to_bits(), d)) {
        return;
    }
    if l.seam_painted.map(|(pw, ph, ..)| (pw, ph)) != Some((w, h)) {
        let _ = l.seam_surface.resize(w, h);
    }
    l.seam_painted = Some((w, h, accent, radius.to_bits(), d));
    let scale = l.dpi as f32 / 96.0;
    let (wd, hd, t) = (w as f32 / scale, h as f32 / scale, SEAM_BORDER);
    let _ = gpu.draw(&l.seam_surface, l.dpi, |kit| {
        if d.on() {
            return dress::hint(kit, &d, wd, hd, radius, accent, 1.0);
        }
        kit.fill_round_rect(0.0, 0.0, wd, hd, radius, accent, 0.5);
        kit.stroke_round_rect(t / 2.0, t / 2.0, wd - t, hd - t, radius, t, accent, 1.0);
    });
}

/// **The ring's second publisher**, one frame at a time: wherever the focused stand-in
/// has got to, that is where the ring is. It travels in the same frame as the thumbnail
/// because it is computed from the same spring - there is no location tracker of its
/// own to fall behind.
fn travel_ring(gpu: &Gpu, l: &mut Live) {
    // **The hint is the whole truth; the stand-in overrides its rectangle and nothing
    // else.** Said this way round because the two facts have different owners: whether
    // there is a ring at all is the model's, and it may withdraw one *during* an
    // episode - a workspace switch onto an empty workspace, a column carried to the
    // monitor next door, a window that stopped being drawn around. Riding a stand-in
    // that is not there used to leave this function early with the window still on
    // screen, and the ring then hung over a picture already flying away until the
    // episode ended, half a second later. That was the ghost.
    let leaving = leaving_id(l);
    let hint = l.ring_hint.filter(|(id, ..)| Some(*id) != leaving).map(|(id, rect, thickness, floating, sticky)| {
        let flying = l
            .focused
            .and_then(|f| l.stand_ins.iter().find(|s| s.id == f))
            .map(|s| s.spring.rect())
            .map(|(x, y, w, h)| Rect::new(x as f64, y as f64, w as f64, h as f64));
        // Not flying is not a reason to stand still: a ring whose window is no
        // participant of this episode belongs at the rectangle the model published for
        // it, exactly as it would at rest.
        (id, flying.unwrap_or(rect), thickness, floating, sticky)
    });
    // Whole, never clipped to the monitor here: the layer's own edges cut it where the
    // work area ends, so a ring sliding in from the edge is open on that side - niri's
    // look - and nothing of it reaches the monitor next door.
    let key = hint
        .filter(|(_, _, t, ..)| *t > 0.0)
        .filter(|(id, ..)| unsafe { IsWindowVisible(crate::shell::win::hwnd_of(*id)) }.as_bool())
        .map(|(_, rect, thickness, floating, sticky)| {
            let t = overlay::device(thickness, l.dpi).round().max(1.0) as i32;
            let (accent, radius) = ring_look(l, floating, sticky);
            (
                rect.x.round() as i32 - t - l.area.0,
                rect.y.round() as i32 - t - l.area.1,
                rect.w.round() as i32 + 2 * t,
                rect.h.round() as i32 + 2 * t,
                t,
                accent,
                radius.to_bits(),
                dress::now(),
            )
        })
        .filter(|(_, _, w, h, t, ..)| *w > 2 * t && *h > 2 * t);
    // **What DWM draws above the ringed picture hides its ring too.** The ring rides in a
    // window over the whole curtain, so on its own it would cross a raised float over the
    // focused column, a sticky float, a column crossing a still one - every picture that is
    // composed above the one it surrounds. `stand_ins` is kept in that order, bottom first.
    let covers: Vec<(i32, i32, i32, i32)> = match l.focused.and_then(|f| l.stand_ins.iter().position(|s| s.id == f)) {
        Some(i) if key.is_some() => l.stand_ins[i + 1..]
            .iter()
            .filter(|s| s.thumb != 0)
            .map(|s| {
                let (x, y, w, h) = s.spring.rect();
                (x - l.area.0, y - l.area.1, w, h)
            })
            .collect(),
        _ => Vec::new(),
    };
    if l.flight_painted == key && l.flight_covers == covers {
        return;
    }
    let was = std::mem::replace(&mut l.flight_painted, key);
    // What a ring has besides its line comes to a window once it has landed.
    let came = if l.ring_seen == l.focused { 1.0 } else { 0.0 };
    let scale = l.dpi as f32 / 96.0;
    let glass = |k: Option<(i32, i32, i32, i32, i32, u32, u32, Dress)>| k.is_some_and(|k| k.7.skin == Skin::Glass);
    if glass(key) || (key.is_none() && glass(was)) {
        if was.is_some() && !glass(was) {
            l.flight_surface.forget();
        }
        let tube = key.and_then(|(x, y, w, h, t, accent, radius, _)| {
            let hole = Box2::new((x + t) as f32, (y + t) as f32, (x + w - t) as f32, (y + h - t) as f32);
            let floating = l.ring_hint.is_some_and(|(_, _, _, floating, sticky)| floating || sticky);
            tube(l.monitor, (l.area.0, l.area.1), hole, scale, dress::Ring { hole, radius: f32::from_bits(radius), t: t as f32, lap: 0.0, rgb: accent, came, a: 1.0 }, !floating)
        });
        let cut: Vec<Box2> = covers.iter().map(|(x, y, w, h)| Box2::new(*x as f32, *y as f32, (x + w) as f32, (y + h) as f32)).collect();
        let (monitor, size) = (l.monitor, (l.area.2, l.area.3));
        if tube.is_some() || key.is_none() {
            let drawn = gpu.draw_shaded(&l.flight_surface, &mut l.flight_fp, |back, stale| crate::shell::skin::ring(gpu, monitor, back, size, stale, tube.as_ref(), &cut));
            if drawn.is_ok() {
                l.flight_covers = covers;
                return;
            }
        }
    }
    // Drawn whole: nothing the partial paints knew of the buffers holds.
    l.flight_surface.forget();
    l.flight_fp = Default::default();
    let _ = gpu.draw(&l.flight_surface, l.dpi, |kit| {
        let Some((x, y, w, h, t, accent, radius, d)) = key else {
            return;
        };
        let covered = || {
            for (cx, cy, cw, ch) in &covers {
                kit.clip(*cx as f32 / scale, *cy as f32 / scale, *cw as f32 / scale, *ch as f32 / scale, || unsafe {
                    kit.dc().Clear(None)
                });
            }
        };
        let (x, y, w, h, t) = (x as f32 / scale, y as f32 / scale, w as f32 / scale, h as f32 / scale, t as f32 / scale);
        let radius = f32::from_bits(radius);
        let hole = Box2::new(x + t, y + t, x + w - t, y + h - t);
        dress::ring(kit, &d, dress::Ring { hole, radius, t, lap: 0.0, rgb: accent, came, a: 1.0 }, 1.0);
        covered();
    });
    l.flight_covers = covers;
}

/// The flight ring goes up with the curtain, drawn before it shows and above it in the
/// topmost band, but under the frame: it crosses the bands behind what stands on them. The rest ring
/// stays where it was, under the curtain, until the settle.
fn show_flight_ring(gpu: &Gpu, l: &mut Live) {
    travel_ring(gpu, l);
    zorder::put(l.flight, zorder::Tier::Flight, None, SWP_SHOWWINDOW);
}

/// **The ring as a tube of glass** ([`crate::shell::skin::ring`]) on a surface whose corner is at `corner` on the
/// screen; `q` is in device pixels but for its radius. `None`: this monitor or this card has none.
fn tube(monitor: MonitorId, corner: (i32, i32), hole: Box2, scale: f32, q: dress::Ring, wall: bool) -> Option<crate::shell::skin::Tube> {
    if crate::shell::frame::glass_broken() {
        return None;
    }
    let all = monitors::bounds_of(monitor)?;
    Some(crate::shell::skin::Tube {
        hole,
        radius: q.radius * scale,
        t: q.t,
        lap: q.lap,
        rgb: q.rgb,
        came: q.came,
        a: q.a,
        at: (corner.0 - all.left, corner.1 - all.top),
        screen: ((all.right - all.left) as u32, (all.bottom - all.top) as u32),
        scale,
        wall,
    })
}

/// The ring's colour as Direct2D wants it, and its corner radius in DIP - one answer for
/// the ring at rest and the ring in flight.
fn ring_look(l: &Live, floating: bool, sticky: bool) -> (u32, f32) {
    let accent = Look { floating, sticky }.paint().0;
    let seen = l.ring_hint.map_or(0.0, |(id, ..)| corners::radius_of(crate::shell::win::hwnd_of(id)));
    (accent, l.ring_corners.radius(seen))
}

/// **The ring, drawn.** One antialiased stroke on a surface spanning the whole rectangle,
/// with the hole in the middle being simply where nothing was drawn. The ring lies
/// **outside** the frame bounds, so it never eats a pixel of the window it surrounds.
///
/// Two rectangles and two units meet here, which is why they are named apart: the
/// **window** is placed in this monitor's pixels, because `SetWindowPos` knows no other
/// unit, and the **stroke** is drawn in DIP, because the renderer knows no other. The
/// scale between them is the window's own, and the thickness is turned by it exactly
/// once - so the stroke's outer edge lands on the window's edge whatever the display.
///
/// Concentric by construction: a stroke straddles its centre line, so a centre radius of
/// `r + t/2` puts the inner curve at `r` and the outer at `r + t`, where `r` is the
/// window's own rounding as [`corners::radius_of`] saw it on screen (DIP; Direct2D takes
/// DIP). Square windows get a square ring, outer corner included.
/// [`Live::ring_came`] all there, and how it comes.
const CAME: f32 = 256.0;
const RING_COMES: (f32, f32) = (210.0, 0.58);

fn show_ring(gpu: &Gpu, l: &mut Live, hint: Option<(WindowId, Rect, f64, bool, bool)>) {
    // A window already hidden or gone (closing, its close animation still playing) keeps no
    // ring: the hint naming it may outlive it by a whole episode. Nor does one whose picture is
    // still leaving: the window under it may still be wherever the move loop left it.
    let leaving = leaving_id(l);
    let Some((id, mut rect, thickness, floating, sticky)) = hint
        .filter(|(id, ..)| Some(*id) != leaving)
        .filter(|(_, _, t, ..)| *t > 0.0)
        .filter(|(id, ..)| unsafe { IsWindowVisible(crate::shell::win::hwnd_of(*id)) }.as_bool())
    else {
        // Gone and back (a workspace away, say) is an arrival again.
        let was = l.ring_seen.take().map(crate::shell::win::hwnd_of);
        corners::set_round_ring(None, was);
        if was.is_some() && !l.up {
            corners::ring_moved(was, None);
        }
        unsafe {
            let _ = ShowWindow(l.ring, SW_HIDE);
        }
        return;
    };
    // Being dragged: where the window is now outranks where the model last heard it was.
    if FOLLOW.load(Ordering::Relaxed) == id.0 && !l.up {
        if let Some(r) = crate::shell::win::frame_bounds(crate::shell::win::hwnd_of(id)) {
            rect = Rect::from_edges(r.left as f64, r.top as f64, r.right as f64, r.bottom as f64);
        }
    }
    let left = (!l.up && l.ring_seen != Some(id)).then(|| l.ring_seen.replace(id).map(crate::shell::win::hwnd_of));
    if left.is_some() {
        if motion::animates(Motion::Strip) && !motion::reduced() {
            l.ring_came.snap([0.0]);
            l.ring_came.aim([CAME], RING_COMES);
        }
    }
    let t = overlay::device(thickness, l.dpi).round().max(1.0) as i32;
    let d = dress::now();
    // What this shell's ring has past its line, in device pixels: the window it is drawn on is larger by it.
    let m = t + overlay::device(dress::reach(d.skin) as f64, l.dpi).ceil() as i32;
    let (w, h) = (rect.w as i32 + 2 * m, rect.h as i32 + 2 * m);
    if w <= 2 * m || h <= 2 * m {
        unsafe {
            let _ = ShowWindow(l.ring, SW_HIDE);
        }
        return;
    }
    let (accent, radius) = ring_look(l, floating, sticky);
    let hwnd = crate::shell::win::hwnd_of(id);
    corners::set_round_ring((radius > 0.0).then_some(hwnd), left.flatten().or(Some(hwnd)));
    let alpha = l.ring_fade.byte(255) as f32 / 255.0;
    let came = if d.on() { l.ring_came.pos()[0] / CAME } else { 1.0 };
    // Glass shows what it lies over: another place or another wallpaper is another picture.
    let glass = d.skin == Skin::Glass;
    let under = glass.then(|| (rect.x as i32, rect.y as i32, crate::shell::overview_ui::wallpaper_turn(), floating || sticky));
    let key = (w, h, t, accent, radius.to_bits(), alpha.to_bits(), came.to_bits(), d, under);
    if l.ring_painted != Some(key) {
        // ponytail: the swap chain is resized to the ring, so a ring travelling with a
        // stand-in reallocates two buffers a frame for the length of an episode. Measured
        // against nothing yet; the upgrade if it shows is a buffer that only ever grows.
        if l.ring_painted.map(|(pw, ph, ..)| (pw, ph)) != Some((w, h)) {
            let _ = l.ring_surface.resize(w, h);
        }
        let was = l.ring_painted.replace(key);
        let scale = l.dpi as f32 / 96.0;
        let made = glass && {
            if was.is_some_and(|k| k.7.skin != Skin::Glass) {
                l.ring_surface.forget();
            }
            let hole = Box2::new(m as f32, m as f32, (w - m) as f32, (h - m) as f32);
            tube(l.monitor, (rect.x as i32 - m, rect.y as i32 - m), hole, scale, dress::Ring { hole, radius, t: t as f32, lap: 1.0, rgb: accent, came, a: alpha }, !(floating || sticky)).is_some_and(|q| {
                let monitor = l.monitor;
                gpu.draw_shaded(&l.ring_surface, &mut l.ring_fp, |back, stale| crate::shell::skin::ring(gpu, monitor, back, (w, h), stale, Some(&q), &[])).is_ok()
            })
        };
        let (t_dip, m, wd, hd) = (t as f32 / scale, m as f32 / scale, w as f32 / scale, h as f32 / scale);
        // The window's outermost device pixel is DWM's translucent border: the stroke reaches
        // one pixel in over it (the ring sits right above the window), else it reads as a gap.
        let lap = 1.0 / scale;
        if !made {
            l.ring_surface.forget();
            l.ring_fp = Default::default();
            let _ = gpu.draw(&l.ring_surface, l.dpi, |kit| {
                dress::ring(kit, &d, dress::Ring { hole: Box2::new(m, m, wd - m, hd - m), radius, t: t_dip, lap, rgb: accent, came, a: alpha }, 1.0);
            });
        }
    }
    // **Where the ring sits in the stack**, and the whole of ticket's defect 4: while
    // the curtain is up it rides on it and must be topmost with it, but at rest it
    // belongs directly above the window it is drawn around. Inserting after a
    // non-topmost window drops the topmost bit (documented), and inserting after the
    // curtain puts it back - so one call says both. A float raised over the focused
    // column then covers the ring exactly where it covers the column, instead of having
    // a frame drawn on top of it.
    let anchor = match l.up {
        true => l.curtain,
        // Its column's tab strip lies there as well, over the ring's line.
        false => unsafe { GetWindow(hwnd, GW_HWNDNEXT) }.ok().filter(|h| crate::shell::tab_strip::is(*h)).unwrap_or(hwnd),
    };
    unsafe {
        let _ = SetWindowPos(
            l.ring,
            Some(anchor),
            rect.x as i32 - m,
            rect.y as i32 - m,
            w,
            h,
            // Shown by the same call: a hidden window shown after its placement goes to the
            // top of the topmost band (measured, `seam.rs`), over the chord sheet.
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    }
    // Asked once the ring is where it goes: the window it left is bare from here on.
    if let Some(left) = left {
        corners::ring_moved(left, (radius <= 0.0).then_some(hwnd));
    }
    crate::shell::chord_sheet::lift();
}

/// **One monitor's strips, applied.** The keys it publishes are kept or created, the
/// ones it no longer publishes destroyed ([`strip_plan`]) - except one still holding its
/// press's capture, which is parked out of sight and left to die the first time a set
/// finds it released (hiding or destroying it would end the capture and the release would
/// reach whatever is under the finger). A kept window is moved, its surface resized if the
/// size moved. While this monitor's curtain is up a strip's position is left to
/// `travel_strips` (one not yet placed is put at the model's rectangle before it is shown);
/// otherwise it stands at the model's rectangle.
fn place_strips(
    gpu: &Gpu,
    strips: &mut Strips,
    live: &HashMap<MonitorId, Live>,
    monitor: MonitorId,
    specs: Vec<StripSpec>,
) {
    let dead: Vec<_> = strips.iter().filter(|(_, s)| s.gone && unsafe { GetCapture() } != s.hwnd).map(|(k, _)| *k).collect();
    for k in dead {
        destroy_strip(strips.remove(&k));
    }
    let held: Vec<_> = strips.iter().filter(|(_, s)| !s.gone).map(|(k, _)| *k).collect();
    let published: Vec<WindowId> = specs.iter().map(|p| p.column).collect();
    for c in strip_plan(&held, monitor, &published) {
        let Some(s) = strips.get_mut(&(monitor, c)) else { continue };
        if unsafe { GetCapture() } == s.hwnd {
            s.gone = true;
            unsafe {
                let _ = SetWindowPos(s.hwnd, None, -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
        } else {
            destroy_strip(strips.remove(&(monitor, c)));
        }
    }
    for StripSpec { column, rect: (x, y, w, h), content } in specs {
        let (w, h) = (w.max(1), h.max(1));
        let key = (monitor, column);
        if !strips.contains_key(&key) {
            let Some(hwnd) = crate::shell::tab_strip::create() else {
                continue;
            };
            let Ok(surface) = gpu.surface(Kind::TabStrip, hwnd, w, h) else {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                continue;
            };
            strips.insert(
                key,
                StripWin { hwnd, content: Content::default(), gone: false, surface, size: (w, h), rest: (0, 0, 0, 0), at: None, up: false, cut: None, dpi: 96, catching: true, fresh: true },
            );
        }
        let s = strips.get_mut(&key).expect("created above");
        // A strip that was not the focused one, or is new, comes up on the ride; a kept
        // focused one does not blink.
        s.fresh = s.fresh && content.focused;
        s.gone = false;
        if s.size != (w, h) {
            let _ = s.surface.resize(w, h);
            s.size = (w, h);
        }
        s.content = content;
        s.rest = (x, y, w, h);
        s.dpi = monitors::dpi_of(monitor);
        // While this monitor's curtain is already up, [`travel_strips`] owns the position of
        // a strip that has one - placing it here too would fight that frame loop for one
        // frame and lose it anyway. One never placed is put at its rectangle before it is shown.
        match live.get(&monitor).filter(|l| l.up) {
            None => rest_strip(s),
            Some(l) => {
                if s.fresh {
                    // Clear from its first frame; the ride brings it up ([`travel_strips`]).
                    set_strip_catching(s, false);
                    crate::shell::tab_strip::set_alpha(s.hwnd, 0);
                }
                lift_strip(s, l);
            }
        }
        crate::shell::tab_strip::paint(gpu, &s.surface, w, h, s.dpi, &s.content);
    }
}

fn destroy_strip(s: Option<StripWin>) {
    if let Some(s) = s {
        unsafe {
            let _ = DestroyWindow(s.hwnd);
        }
    }
}

/// `catching`, written only on the frame it actually flips - the same discipline
/// `ring_painted` holds a repaint behind, spent here on a style write instead.
fn set_strip_catching(s: &mut StripWin, catching: bool) {
    if s.catching == catching {
        return;
    }
    s.catching = catching;
    crate::shell::tab_strip::set_catching(s.hwnd, catching);
}

/// Put the window at `r` (`x, y, w, h`) unless it is already there; its depth is not touched.
fn put_strip(s: &mut StripWin, r: (i32, i32, i32, i32)) {
    if s.at == Some(r) {
        return;
    }
    s.at = Some(r);
    unsafe {
        let _ = SetWindowPos(s.hwnd, None, r.0, r.1, r.2, r.3, SWP_NOACTIVATE | SWP_NOZORDER);
    }
}

/// **A strip at rest lies right under the window whose tab is shown** (ADR 0027), where the ring does: a strip
/// is its column's, and what covers the column - a float, a dialog, the shell, a menu - covers it too.
/// Nothing of the column reaches into the strip's band, so "under" hides none of it. Written only when it is
/// somewhere else.
fn rest_strip(s: &mut StripWin) {
    s.fresh = false;
    set_strip_catching(s, true);
    set_strip_cut(s, None);
    let window = s.content.visible.map(crate::shell::win::hwnd_of);
    let lies = window.and_then(|w| unsafe { GetWindow(w, GW_HWNDNEXT) }.ok());
    if s.up || s.at != Some(s.rest) || lies != Some(s.hwnd) {
        let (x, y, w, h) = s.rest;
        (s.at, s.up) = (Some(s.rest), false);
        unsafe {
            // A window that is gone is no anchor: the strip goes in a moment too.
            let _ = SetWindowPos(s.hwnd, Some(window.filter(|w| IsWindowVisible(*w).as_bool()).unwrap_or(HWND_NOTOPMOST)), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
    }
}

/// **The curtain is up, or about to be**: the strip stands over it, where it can be seen, and less whatever
/// picture on the curtain lies over its column's.
fn lift_strip(s: &mut StripWin, l: &Live) {
    let at = s.at.unwrap_or(s.rest);
    s.at = Some(at);
    set_strip_cut(s, strip_cut((0, at.2), &strip_covers(l, s.content.visible, at), (at.2, at.3)));
    if !s.up {
        s.up = true;
        zorder::put(s.hwnd, zorder::Tier::Strip, Some(at), SWP_SHOWWINDOW);
    }
}

/// What the pictures over `visible`'s cover of a strip at `at`, in its own pixels. [`Live::stand_ins`] is kept
/// bottom first.
fn strip_covers(l: &Live, visible: Option<WindowId>, at: (i32, i32, i32, i32)) -> Vec<(i32, i32, i32, i32)> {
    let Some(i) = visible.and_then(|id| l.stand_ins.iter().position(|s| s.id == id)) else { return Vec::new() };
    l.stand_ins[i + 1..]
        .iter()
        .filter(|s| s.thumb != 0)
        .filter_map(|s| {
            let (x, y, w, h) = s.spring.rect();
            let (x0, y0, x1, y1) = ((x - at.0).max(0), (y - at.1).max(0), (x + w - at.0).min(at.2), (y + h - at.1).min(at.3));
            (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
        })
        .collect()
}

/// What of a strip shows: from where to where along it, and the rectangles (left, top, right, bottom) taken out.
pub type StripCut = ((i32, i32), Vec<(i32, i32, i32, i32)>);

/// The region of a strip `size` big that shows along `span`, with `covers` over it; `None`: the whole of it.
pub fn strip_cut(span: (i32, i32), covers: &[(i32, i32, i32, i32)], size: (i32, i32)) -> Option<StripCut> {
    (span != (0, size.0) || !covers.is_empty()).then(|| (span, covers.to_vec()))
}

/// Clip the window to `cut`, `None` for the whole of it; written only when it changes. The system owns the
/// region once it is set.
fn set_strip_cut(s: &mut StripWin, cut: Option<StripCut>) {
    if s.cut == cut {
        return;
    }
    unsafe {
        let rgn = cut.as_ref().map(|((l, r), covers)| {
            let whole = CreateRectRgn(*l, 0, *r, s.rest.3);
            for (x0, y0, x1, y1) in covers {
                let hole = CreateRectRgn(*x0, *y0, *x1, *y1);
                CombineRgn(Some(whole), Some(whole), Some(hole), RGN_DIFF);
                let _ = DeleteObject(hole.into());
            }
            whole
        });
        SetWindowRgn(s.hwnd, rgn, true);
    }
    s.cut = cut;
}

/// **The strip's whole ride**, one frame at a time: wherever the stand-in of a strip's visible
/// tab has got to is where the strip stands, `rest`'s own height above it - `rest`'s x, y and
/// width are the model's, but while this monitor is flying the stand-in's are truer, and
/// they are what a person watching the column actually sees move. While it rides, the
/// window passes the mouse through rather than catching it (`spec.md` §9); a click during
/// that window lands on the target once the model resolves it, because the model was
/// always resolving one against its own rectangle and never against these pixels.
fn travel_strips(monitor: MonitorId, l: &Live, strips: &mut Strips) {
    // Each strip rides the stand-in of its own visible tab; a column with nothing in
    // flight stands at the model's rectangle and keeps catching.
    for s in strips.iter_mut().filter(|((m, _), s)| *m == monitor && !s.gone).map(|(_, s)| s) {
        let si = s.content.visible.and_then(|id| l.stand_ins.iter().find(|si| si.id == id));
        // A settled stand-in is the model's rectangle already; a fresh strip rides on for its fade.
        let flying = si.filter(|si| s.fresh || !si.spring.settled());
        let ((x, y, w), (cl, cr), catching) = strip_ride(s.rest, flying.map(|si| si.spring.rect()), l.work);
        set_strip_catching(s, catching);
        if catching {
            s.fresh = false;
        } else if s.fresh {
            crate::shell::tab_strip::set_alpha(s.hwnd, strip_alpha(l.stand_ins.iter().filter_map(|si| si.fade.as_ref())));
        }
        let at = (x, y, w, s.rest.3);
        set_strip_cut(s, strip_cut((cl, cr), &strip_covers(l, s.content.visible, at), (w, s.rest.3)));
        put_strip(s, at);
    }
}

/// One strip's frame: where its window stands `(x, y, w)`, the part of it to show (window-local
/// `left, right`) and whether it catches. In flight it stands `rest`'s height above its
/// stand-in `(x, y, w, h)`, as wide as the column and clipped where the curtain (`work`) cuts
/// the column, so the picture stays under its column; otherwise at `rest`, whole, catching.
pub fn strip_ride(
    rest: (i32, i32, i32, i32),
    flying: Option<(i32, i32, i32, i32)>,
    work: (i32, i32, i32, i32),
) -> ((i32, i32, i32), (i32, i32), bool) {
    match flying {
        Some((x, y, w, _)) => {
            let (x0, x1) = (x.max(work.0), (x + w).min(work.0 + work.2));
            let l = x0 - x;
            ((x, y - rest.3, w), (l, (x1 - x).max(l)), false)
        }
        None => ((rest.0, rest.1, rest.2), (0, rest.2), true),
    }
}

/// **A fresh strip's alpha, read off the tabs being hidden**: as clear as the most opaque
/// of them is opaque, so the strip comes up exactly as the window tucks away - no spring
/// of its own, the same rule as its ride. Nothing tucking: fully up. An opening's fade
/// rises rather than falls and is not a tuck.
fn strip_alpha<'a>(fades: impl Iterator<Item = &'a Spring<1>>) -> u8 {
    let tuck = fades.filter(|f| f.target()[0] == 0.0).map(|f| f.pos()[0]).fold(0.0f32, f32::max);
    (255.0 - tuck.clamp(0.0, 255.0)).round().min(overlay::CLICK_THROUGH_ALPHA as f32) as u8
}

fn report_settled(monitor: MonitorId) {
    if let Ok(mut q) = SETTLED.lock() {
        q.push(monitor);
    }
    overlay::wake();
}

// -------------------------------------------------------------------------------------
// Windows
// -------------------------------------------------------------------------------------

const CURTAIN_CLASS: PCWSTR = w!("NiriWinCurtain");
const SEAM_CLASS: PCWSTR = w!("NiriWinSeam");
const RING_CLASS: PCWSTR = w!("NiriWinRing");

fn create(gpu: &Gpu, monitor: MonitorId, work: (i32, i32, i32, i32)) -> Option<Live> {
    let area = crate::shell::appbars::with_bands(monitor, work);
    // Three windows of the overlay family, and the whole of what makes them different:
    // the curtain and the ring own no redirection bitmap (DirectComposition draws them,
    // issue 21) and have no class brush at all; the seam has no `WM_PAINT` anywhere in
    // this file, because its class brush *is* its drawing and it is the accent.
    //
    // **The ring left the class-brush family with its region** (ticket 16). A class brush
    // is one colour over one region, and that is what made its corners ragged; drawn on a
    // per-pixel-alpha surface it needs neither. The price is that a live accent edit does
    // not repaint it for free any more - the frame loop above compares and redraws.
    let curtain = overlay::open(
        CURTAIN_CLASS,
        w!("NiriWin curtain"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        area,
    )?;
    let seam = overlay::open(
        SEAM_CLASS,
        w!("NiriWin seam"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        (work.0, work.1, 1, 1),
    )?;
    let ring = overlay::open(
        RING_CLASS,
        w!("NiriWin focus ring"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        (work.0, work.1, 1, 1),
    )?;
    let flight = overlay::open(
        RING_CLASS,
        w!("NiriWin focus ring in flight"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        area,
    )?;
    let mark = overlay::open(
        RING_CLASS,
        w!("NiriWin drag thumbnail dress"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        (work.0, work.1, 1, 1),
    )?;
    let drag = overlay::open(
        CURTAIN_CLASS,
        w!("NiriWin drag thumbnail"),
        Some(wnd_proc),
        overlay::Brush::None,
        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
        work,
    )?;
    unsafe {
        for h in [curtain, seam, ring, flight, drag, mark] {
            let _ = SetLayeredWindowAttributes(
                h,
                COLORREF(0),
                overlay::CLICK_THROUGH_ALPHA,
                LWA_ALPHA,
            );
        }
        zorder::put(curtain, zorder::Tier::Curtain, None, Default::default());
        // One colour or none: a pixel of it, stretched. Two screens of nothing at the size of a 1440p
        // work area were 56 MB of the card's memory a monitor.
        let surface = gpu.surface(Kind::Curtain, curtain, 1, 1).ok()?;
        surface.stretch(area.2, area.3).ok()?;
        let ring_surface = gpu.surface(Kind::Ring, ring, 1, 1).ok()?;
        let seam_surface = gpu.surface(Kind::Ring, seam, 1, 1).ok()?;
        let flight_surface = gpu.surface(Kind::Ring, flight, area.2, area.3).ok()?;
        // Painted once, empty: a hole for the thumbnail to show through, as the curtain is.
        let drag_surface = gpu.surface(Kind::Curtain, drag, 1, 1).ok()?;
        let _ = gpu.draw(&drag_surface, monitors::dpi_of(monitor), |_| {});
        let mark_surface = gpu.surface(Kind::Ring, mark, 1, 1).ok()?;
        Some(Live {
            monitor,
            mark,
            mark_surface,
            mark_painted: None,
            mark_at: None,
            curtain,
            seam,
            seam_surface,
            seam_painted: None,
            hint: HintGlide::new(),
            seam_alpha: overlay::CLICK_THROUGH_ALPHA,
            over_overview: false,
            ring,
            ring_surface,
            ring_painted: None,
            ring_fp: Default::default(),
            ring_fade: Fade::at(255.0),
            ring_came: Spring::new([CAME], [CAME], RING_COMES),
            ring_seen: None,
            flight,
            flight_surface,
            flight_painted: None,
            flight_fp: Default::default(),
            flight_covers: Vec::new(),
            drag,
            _drag_surface: drag_surface,
            drag_thumb: None,
            ring_corners: CornerShape::Round,
            ring_hint: None,
            focused: None,
            surface,
            dpi: monitors::dpi_of(monitor),
            work,
            area,
            up: false,
            lead: None,
            reported: false,
            needs_paint: true,
            desk: 0,
            dress: 0,
            slide: None,
            stand_ins: Vec::new(),
        })
    }
}

/// Our overlays are input-transparent and never activated, so they receive almost
/// nothing - but a window whose queue is never drained is a window the shell will call
/// hung, and a hung topmost window is a visible ghost.
fn pump_own_messages() {
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

#[cfg(test)]
mod tests {
    use super::{desk_source, once_a_frame, opacity_of, overlay, overview_frame, set_moving, strip_alpha, Command, OverTile, StandIn};
    use crate::model::ids::MonitorId;

    #[test]
    fn the_desk_is_cut_to_the_work_area_in_the_desktop_windows_own_coordinates() {
        // A second monitor left of the primary: the desktop window starts at -1920.
        let r = desk_source((-1920, 0, 1920, 1040), (-1920, 0));
        assert_eq!((r.left, r.top, r.right, r.bottom), (0, 0, 1920, 1040));
        // The primary, taskbar at the top: the work area starts below it.
        let r = desk_source((0, 48, 2560, 1392), (-1920, 0));
        assert_eq!((r.left, r.top, r.right, r.bottom), (1920, 48, 4480, 1440));
    }

    #[test]
    fn a_workspace_block_travels_its_whole_step_in_step_with_the_desktop() {
        use crate::model::geom::Rect;
        let work = (0, 40, 1600, 1160);
        let step = 1160.0 * (1.0 + crate::model::overview::WORKSPACE_GAP);
        // A window at the top of the work area, leaving upwards and arriving from below.
        let top = Rect::new(0.0, 40.0, 800.0, 1160.0);
        assert_eq!(super::stage(work, top.translate(0.0, -step))[1], (40.0 - step) as f32);
        assert_eq!(super::stage(work, top.translate(0.0, step))[1], (40.0 + step) as f32);
    }

    #[test]
    fn an_opening_stand_in_fades_from_clear_to_opaque_and_no_other_fades_at_all() {
        use crate::model::spring::{tuning, Spring};
        assert_eq!(opacity_of(None, 100), 255, "a stand-in that is not opening is opaque");
        let mut fade = Spring::new([0.0], [255.0], tuning(1.0, 0.5));
        assert_eq!(opacity_of(Some(&fade), 100), 0, "an opening starts clear");
        let mut last = 0;
        for _ in 0..200 {
            fade.step(1.0 / 120.0);
            let now = opacity_of(Some(&fade), 100);
            assert!(now >= last || now == 255, "it never dims on the way in");
            last = now;
        }
        assert_eq!(last, 255, "and it ends opaque, a bounce clamped");
    }

    #[test]
    fn a_fresh_tab_strip_comes_up_as_the_hidden_tab_tucks_away() {
        use crate::model::spring::{tuning, Spring};
        let full = overlay::CLICK_THROUGH_ALPHA;
        assert_eq!(strip_alpha(std::iter::empty()), full, "nothing tucking: fully up");
        let mut tuck = Spring::new([255.0], [0.0], tuning(1.0, 0.0));
        let opening = Spring::new([0.0], [255.0], tuning(1.0, 0.0));
        assert_eq!(strip_alpha([&tuck, &opening].into_iter()), 0, "clear while the tab is opaque");
        let mut last = 0;
        while !tuck.settled() {
            tuck.step(1.0 / 120.0);
            let now = strip_alpha([&tuck].into_iter());
            assert!(now >= last, "it only ever comes up");
            last = now;
        }
        assert_eq!(last, full, "and ends fully up");
    }

    #[test]
    fn a_batch_paints_each_overview_once() {
        let (a, b) = (MonitorId(1), MonitorId(2));
        let scene = |monitor, w| Command::OverviewScene { monitor, hwnd: 0, w, h: 0, picture: Default::default(), tiles: Vec::new() };
        let paint = |monitor| Command::OverviewPaint { monitor };
        let shape = |cmds: Vec<Command>| -> Vec<(char, u64, i32)> {
            once_a_frame(cmds)
                .iter()
                .map(|c| match c {
                    Command::OverviewScene { monitor, w, .. } => ('s', monitor.0, *w),
                    Command::OverviewPaint { monitor } => ('p', monitor.0, 0),
                    Command::OverviewClose { monitor } => ('c', monitor.0, 0),
                    _ => ('?', 0, 0),
                })
                .collect()
        };
        // A drag's burst: only the last scene of each monitor draws, and a paint beside a scene is its.
        let burst = vec![scene(a, 1), paint(a), scene(b, 1), scene(a, 2), paint(b), scene(a, 3)];
        assert_eq!(shape(burst), vec![('s', 2, 1), ('s', 1, 3)]);
        // Paints alone: the last one.
        assert_eq!(shape(vec![paint(a), paint(b), paint(a)]), vec![('p', 2, 0), ('p', 1, 0)]);
        // A close stays where it is.
        let closed = vec![scene(a, 1), Command::OverviewClose { monitor: a }, scene(a, 2)];
        assert_eq!(shape(closed), vec![('c', 1, 0), ('s', 1, 2)]);
    }

    #[test]
    fn an_overview_set_at_rest_keeps_nothing_awake_and_draws_once_when_asked() {
        use crate::model::ids::WindowId;
        use crate::model::spring::{tuning, Spring};
        use crate::shell::overview_ui::Label;
        let tile = |from: [f32; 4], to: [f32; 4]| OverTile {
            s: StandIn { id: WindowId(1), thumb: 0, spring: Spring::new(from, to, tuning(1.0, 0.3)), pushed: None, fade: None, percent: 100, source: None },
            step: 0,
            label: Label { title: String::new(), icon: 0 },
        };
        let slot = [10.0, 10.0, 100.0, 80.0];
        let mut rest = vec![tile(slot, slot)];
        assert!(!set_moving(&rest), "a set born at its slots is at rest");
        assert!(!overview_frame(&mut rest, false, false, 1.0 / 60.0), "at rest and unasked: no paint");
        assert!(overview_frame(&mut rest, true, false, 1.0 / 60.0), "a scene or a paint this pass: one paint");
        assert!(overview_frame(&mut rest, false, true, 1.0 / 60.0), "the chrome moved: one paint");
        let mut gliding = vec![tile([0.0, 0.0, 100.0, 80.0], slot)];
        assert!(set_moving(&gliding), "a gliding tile keeps the thread awake");
        let mut frames = 0;
        while overview_frame(&mut gliding, false, false, 1.0 / 60.0) {
            frames += 1;
            assert!(frames < 600, "the glide settles");
        }
        assert!(!set_moving(&gliding), "and once settled the set is at rest again");
    }
}
