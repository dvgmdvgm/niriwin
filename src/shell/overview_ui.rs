//! Overview in pixels: **one mouse-catching popup per monitor**, showing every workspace
//! of that monitor as a row of tiles. The tiles are the curtain's stand-ins
//! ([`crate::shell::curtain`]'s overview set): this file keeps the window, its input, its
//! camera and its chrome, and hands the scene to the renderer.
//!
//! This file draws ticket 37's picture and reports pointer events. It decides nothing -
//! and after ticket 3, not even whether a press that travelled is a drag: the rectangles
//! arrive as `Layout::overview_rows`, the insert hint as an overlay hint
//! (drawn by the curtain's thread), and what a release means
//! is answered on the far side of the seam. The hint and the landing therefore come
//! out of one arithmetic and cannot disagree.
//!
//! **Ticket `look/22`** ports the overlay from a GDI class-brush popup to the new
//! renderer, by the bar's and the tab strip's own example, and repairs the one thing GDI
//! could not fix: alpha used to sit on the *window*, so a foreign thumbnail and its icon
//! faded with the backdrop. Four facts carry the change:
//!
//! * **Alpha belongs to the fill now, not to the window** (`spec.md` §9). The overlay is
//!   composed (`WS_EX_NOREDIRECTIONBITMAP`) and carries no [`SetLayeredWindowAttributes`]
//!   of its own; the veil is the `background` role painted at [`VEIL_ALPHA`] (1.0), a constant
//!   of the language and not a key, over an otherwise transparent surface. A live DWM
//!   thumbnail therefore composites at full strength, never bleached by our own alpha.
//! * **A solid plate, `background` at 1.0, sits under every tile**, drawn *before* the
//!   label and its icon. Two things follow for free: the label of a thumbnail-less tile
//!   lies on something solid and gets ClearType (subpixel rendering is gated by the
//!   opacity of the pixels under the glyph, not by the surface's own alpha mode), and the
//!   desktop no longer leaks through the letterbox where a thumbnail did not fill its
//!   tile. **Which one wins where a live thumbnail exists is a live check**
//!   (ticket 32): today's GDI overlay proves a thumbnail composites *over* what we draw,
//!   but a DirectComposition surface does not prove it back - the curtain has a hole
//!   under its own thumbnails rather than a fill. If the order does not hold live, the
//!   plate is the fallback that has to become a hole instead, which is not this build's
//!   decision to make blind.
//! * **The two hairlines still come off the ladder, unchanged**: the tile takes `stroke`,
//!   the row takes the surface tone a card in the configurator stands on - the same two
//!   numbers this file already carried before the port (ticket 14), met again rather than
//!   re-derived.
//! * **A dragged tile now tracks the cursor, and its neighbours settle rather than jump.**
//!   The model still removes a held window from the picture the instant it is picked up
//!   (ticket 3's own boundary is untouched: this file decides nothing about the gesture) -
//!   what carries it under the pointer is the curtain's drag thumbnail, not anything
//!   drawn here. On release that thumbnail's last screen rectangle becomes the spring's
//!   starting point for whichever monitor's picture the drop actually landed the tile
//!   on, so it lands the way "the same argument as a slider under the finger" reads:
//!   1:1 while held, a spring only once let go.
//!
//! Older facts this file still carries:
//!
//! * **Zero warm-up calls.** Issue `21` measured `PrintWindow` out: 4.3-6.8 ms a window,
//!   54 ms for a pass over twelve, and a hung target holds the calling thread for as
//!   long as it hangs. There is no `PrintWindow`, no `PW_RENDERFULLCONTENT` and no
//!   liveness poll anywhere in this program. A registered thumbnail shows whatever DWM
//!   still holds: live for the shown workspace, the last frame for a dead-parked one,
//!   and nothing at all for a window that never painted.
//! * **Icon and title are painted under every tile, and the icon goes once DWM has
//!   shown an image.** A thumbnail composes *over* the destination window and nothing of
//!   ours can be drawn on top of it (issue `09`), so the label is simply what shows
//!   through where DWM has no frame to put there.
//! * **The real foreground changes once**, when the session closes and the model asks
//!   for it. Never taking it is the overlay family's, in [`crate::shell::overlay`] - with
//!   one exception the model never sees: [`take_foreground`], for a game holding the cursor.
//!
//! **No shadow anywhere** - the rule holds outside the configurator without exception
//! (`spec.md` §9) - and the landing hold's marker is untouched by this ticket: it was already a
//! plain, square-ended accent frame with a thickness (`place_marker`, [`MarkerShape::Frame`]), which is exactly
//! what "ink is not a material" asks for. Porting it to the new renderer would buy
//! nothing - a straight rectangle has no curve for a one-bit region to draw ragged - so
//! it stays the simple GDI popup it always was, the same precedent the curtain's own
//! insertion seam already stands on.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_DIFF, RGN_OR,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    SWP_SHOWWINDOW,
    ClipCursor, DefWindowProcW, GetForegroundWindow, SetLayeredWindowAttributes, SetWindowPos, ShowWindow,
    LWA_ALPHA, MA_NOACTIVATE, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SW_HIDE, SW_SHOWNA, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN,
    WS_EX_NOREDIRECTIONBITMAP,
};

use crate::model::config::{mix, Palette};
use crate::model::frame::Box2;
use crate::shell::dress::{self, Dress};
use crate::model::events::{DomainEvent, MouseButton, OverlayEvent, OverlaySurface, PointerInput, PointerPhase};
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::Motion;
use crate::model::overview::{self, Camera, CameraMove, Row, Standing, MARKER_W};
use crate::model::spring::Spring;
use crate::shell::gpu::{Gpu, Surface};
use crate::shell::motion::{self, Rider};
use crate::shell::overview_scene::{spine_rect, SceneSpine, SceneTile};
use crate::shell::paint::{Kit, VAlign, Weight};
use crate::shell::{icons, mouse, overlay, place, win, zorder};

/// **The veil**: `background` at this alpha, over the whole surface (`spec.md` §9).
/// Fully opaque, and a constant of the language - not a key. The veil hides the desktop
/// outright while overview is up, so the only thing read on screen is the picture.
const VEIL_ALPHA: f32 = 1.0;

/// The label's icon, in device pixels. Not scaled with the tile: a 40 px tile with a
/// 40 px icon is a picture of an icon, not of a window.
const ICON_PX: f32 = 32.0;

/// The label's own type size, in device pixels. Fixed for the same reason the icon is:
/// a label is a caption, not something that grows with its tile.
const LABEL_PT: f32 = 12.0;

/// The plate's own icon, in device pixels - caption-sized, against [`ICON_PX`]'s 32 for
/// the tile fallback. Same reasoning as that constant's own comment: a plate's icon
/// sits beside a title it names, not in place of one.
const PLATE_ICON: f32 = 16.0;

const OVERLAY_CLASS: PCWSTR = w!("NiriWinOverview");
const MARKER_CLASS: PCWSTR = w!("NiriWinOverviewMarker");

/// **The palette reaching these pixels** (ticket arch-5), read on every paint. Four roles
/// and no colour of its own:
///
/// * the veil, and the plate under every tile, are `background` - only the alpha tells
///   them apart (1.0 vs [`VEIL_ALPHA`]);
/// * the label under a tile is `foreground`;
/// * a window's tile hairline is the `stroke` tone;
/// * a workspace's row hairline is the `surface` tone, which is the same step half as
///   deep - so the two hairlines still differ by weight and the eye reads a stack of
///   strips rather than a wall of thumbnails. Both come out of the ladder in
///   [`crate::model::config`] and neither is a colour of this file's own (ticket 14).
///
/// Stored **raw** - `0x00RRGGBB`, the new renderer's own order - unlike before the port,
/// when these were kept pre-transposed for a GDI `COLORREF`.
const DEFAULT_BACKDROP: u32 = 0x10_0E_0C;
const DEFAULT_LABEL: u32 = 0xC0_C0_C0;
static BACKGROUND: AtomicU32 = AtomicU32::new(DEFAULT_BACKDROP);

/// Overview's backdrop, for the curtain's gap between two sliding workspaces.
pub(crate) fn backdrop() -> u32 {
    BACKGROUND.load(Ordering::Relaxed)
}
static LABEL: AtomicU32 = AtomicU32::new(DEFAULT_LABEL);
static ROW_LINE: AtomicU32 = AtomicU32::new(mix(DEFAULT_BACKDROP, DEFAULT_LABEL, 0.05));
static TILE_LINE: AtomicU32 = AtomicU32::new(mix(DEFAULT_BACKDROP, DEFAULT_LABEL, 0.10));
// The landing hold's frame thickness is the model's (`overview::MARKER_W`). Its colour is the palette's **accent** and is read from where the
// insertion seam reads it, because it *is* the insertion seam - two ambers that could
// drift apart is exactly what one accent exists to prevent (ticket 25).

/// One monitor's overlay. Touched only from the thread that pumps - never from the
/// window procedure, which is why every Win32 call below may be made while it is locked.
struct Overlay {
    monitor: MonitorId,
    hwnd: isize,
    /// The work area's top-left: tiles and painting are window-local.
    origin: (i32, i32),
}

/// What one window's tile shows when DWM has no frame for it - read on the pump, carried
/// to the renderer with the tile it names.
pub(crate) struct Label {
    pub(crate) title: String,
    pub(crate) icon: isize,
}

/// One column's plate: the band `Cell::plate` reserved, named.
struct Plate {
    rect: RECT,
    /// **What the plate travels with**: its column's top tile, and how far below the
    /// plate's top that tile starts. A reflow springs the tiles, and the plate rides the
    /// top one rather than keeping a spring of its own that could drift from it. `None`
    /// for a cell with no tiles (a row too short for any), which stands still.
    lead: Option<(WindowId, i32)>,
    title: String,
    icon: isize,
}

/// One overlay's chrome: built by the pump, handed to the curtain's render thread with
/// the tiles in one command, and owned there - so the chrome and the tiles of one
/// picture always arrive in the same frame.
#[derive(Default)]
pub(crate) struct Picture {
    /// Every workspace's copy of the screen (`Row::view`), by workspace index - the
    /// identity its spring is kept under when the canvas zooms or scrolls.
    rows: Vec<(usize, RECT)>,
    /// Each row's `number · name` and its scale against the screen, parallel to `rows`.
    tags: Vec<(String, f32)>,
    /// One plate per column, in the band `Cell::plate` reserved - see [`Plate`].
    plates: Vec<Plate>,
    /// One mark per tab of a tabbed column, along the top edge of its cell. The count
    /// is the model's (`overview::Cell::tabs`); this is only where it is drawn.
    spines: Vec<SceneSpine>,
    /// **The keyboard's frames**, where the model put them: round the selected row, and
    /// round its focused column. `None` on every monitor but the keyboard's, and while
    /// something is in hand.
    row_frame: Option<RECT>,
    column_frame: Option<RECT>,
    /// **Which movement moved this picture** - the mirror rule: a verb pressed inside
    /// overview springs the picture with the knobs it rides on the desktop, and anything
    /// unannounced (a drop, a window gone) is overview's own.
    pub(crate) motion: Motion,
    /// **Drawn where it stands, no spring**: the picture follows a hand 1:1 (a grab, the zoom
    /// thumb) or a camera the shell itself springs (a thrown glide, the open/close move) - a
    /// second spring chasing either would lag the pointer and stall a release.
    pub(crate) direct: bool,
}

/// The movement the model said the next picture is ([`next_motion`]), spent by it.
static NEXT_MOTION: Mutex<Option<Motion>> = Mutex::new(None);

/// **The model named the movement the next picture is** (`PlacementIntent::OverviewMotion`).
pub fn next_motion(motion: Motion) {
    *lock(&NEXT_MOTION) = Some(motion);
}

static OVERLAYS: Mutex<Vec<Overlay>> = Mutex::new(Vec::new());
static EVENTS: Mutex<Vec<(u32, f64, f64)>> = Mutex::new(Vec::new());
/// The right or middle button standing down on the overlay, for the pump to tag moves with.
static PAN_BUTTON: Mutex<Option<MouseButton>> = Mutex::new(None);
/// The wheel over the overlay, and where the cursor was: inside overview the wheel
/// needs no `Mod` (niri), and the mouse hook is deaf while a window of ours has the
/// foreground - so this window is the one that hears it.
static WHEELS: Mutex<Vec<(PointerInput, f64, f64)>> = Mutex::new(Vec::new());
/// How strong the wash of a workspace's copy of the screen is, over the veil.
const VIEW_WASH: f32 = 0.10;
/// **The desktop picture every workspace's copy of the screen stands on** (niri draws each
/// workspace on its backdrop): its `Kit` key, size and BGRA, re-read only when the
/// wallpaper's stamp changes (the pump's watch, [`load_wallpaper`]). `None` with a
/// solid-colour desktop - the wash alone then.
// shortcut: one picture for every monitor (SPI_GETDESKWALLPAPER), like the palette's;
// IDesktopWallpaper per monitor if they ever differ.
static WALLPAPER: Mutex<Option<(String, u32, u32, std::sync::Arc<Vec<u8>>)>> = Mutex::new(None);
/// The widest the wallpaper is kept: a workspace's copy is never bigger than its screen.
const WALLPAPER_W: u32 = 1920;

/// **Decode the wallpaper for overview**: called off the pump thread by its one wallpaper
/// watch whenever the stamp changes. `picture` is the file's write time, `None` for a
/// solid-colour desktop (the wash alone then).
// shortcut: two changes inside one decode may land out of order; a rescan per second makes it moot.
pub fn load_wallpaper(picture: Option<Option<std::time::SystemTime>>) {
    let loaded = picture.and_then(|version| {
        let (w, h, b) = crate::shell::config_ui::wallpaper_bgra(|w, h| {
            let w2 = w.min(WALLPAPER_W);
            (w2, (h as u64 * w2 as u64 / w.max(1) as u64) as u32)
        })?;
        Some((format!("overview-wallpaper@{version:?}"), w, h, std::sync::Arc::new(b)))
    });
    *lock(&WALLPAPER) = loaded;
    WALL_TURN.fetch_add(1, Ordering::Relaxed);
    // What glass shows is this picture.
    crate::shell::frame::wallpaper_changed();
}

/// Counts the wallpapers read: what a picture made from one goes by.
static WALL_TURN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn wallpaper_turn() -> u32 {
    WALL_TURN.load(Ordering::Relaxed)
}

/// The desktop picture as overview keeps it (key, size, BGRA): what a mirroring skin reflects.
pub fn wallpaper() -> Option<(String, u32, u32, std::sync::Arc<Vec<u8>>)> {
    lock(&WALLPAPER).clone()
}

/// The part of a `w`x`h` picture that covers a `dw`x`dh` rectangle, centred - the
/// desktop's own "Fill".
fn cover(w: f32, h: f32, dw: f32, dh: f32) -> [f32; 4] {
    if dw <= 0.0 || dh <= 0.0 {
        return [0.0, 0.0, w, h];
    }
    let (sw, sh) = if w / h > dw / dh { (h * dw / dh, h) } else { (w, w * dh / dw) };
    [(w - sw) / 2.0, (h - sh) / 2.0, sw, sh]
}
static MARKER: AtomicIsize = AtomicIsize::new(0);
/// The keyboard's frames: the row's ring and how loud it is - quieter than the
/// column's, so the eye lands on the column and reads the row as its setting - and the
/// wash under the row. Accent, like every other mark of focus.
const ROW_FRAME_W: f32 = 2.0;
const ROW_FRAME_ALPHA: f32 = 0.55;
const ROW_WASH: f32 = 0.06;
const COLUMN_FRAME_W: f32 = 3.0;

// -------------------------------------------------------------------------------------
// The chrome's springs (ticket `look/22`)
// -------------------------------------------------------------------------------------

/// One monitor's chrome motion; the tiles' springs are the curtain's stand-ins. `shown_before` is `false` for exactly the first picture a
/// freshly (re)opened session draws - born at rest, on the precedent of every other
/// mirror in the program (`spec.md` §8, "a surface's first publication is not motion");
/// overview's own open camera move already delivers the tiles into place; a second,
/// overlapping spring on top of it would be a second, competing answer to where they are.
#[derive(Default)]
struct Anim {
    /// Every workspace's copy of the screen, sprung like the tiles standing on it.
    views: Vec<(usize, Spring<4>)>,
    shown_before: bool,
    /// The keyboard's two frames, sprung like the tiles and by the same movement - so
    /// the column frame travels with the column it names.
    row_frame: Option<Spring<4>>,
    column_frame: Option<Spring<4>>,
    /// **The chrome's arrival**, `0..=255` - plates, labels, hairlines and frames fading
    /// in over the veil once the open camera move has landed, so they arrive as a second
    /// beat of the opening rather than popping in after it. In 255ths and not `0..1` because the
    /// spring's rest threshold is half a unit.
    reveal: Option<Spring<1>>,
}

/// [`Anim::reveal`] at rest: nothing of the chrome is covered.
const REVEALED: f32 = 255.0;

static ANIM: Mutex<Vec<(MonitorId, Anim)>> = Mutex::new(Vec::new());
static ANIMATING: AtomicBool = AtomicBool::new(false);

// -------------------------------------------------------------------------------------
// What the pump calls
// -------------------------------------------------------------------------------------

/// The palette's roles this surface wears, called from `shell::config_io::spread` at
/// startup and again on every live edit of a colour (ticket arch-5).
pub fn set_colors(p: &Palette) {
    let backdrop = p.background;
    let label = p.foreground;
    let tile = p.stroke();
    let row = p.surface();
    // Every store happens: `|=` and not `||`, or a colour that moved would short-circuit
    // the stores after it away.
    let mut moved = BACKGROUND.swap(backdrop, Ordering::Relaxed) != backdrop;
    moved |= LABEL.swap(label, Ordering::Relaxed) != label;
    moved |= TILE_LINE.swap(tile, Ordering::Relaxed) != tile;
    moved |= ROW_LINE.swap(row, Ordering::Relaxed) != row;
    if !moved {
        return;
    }
    for monitor in monitors() {
        crate::shell::curtain::overview_paint(monitor);
    }
}

/// Raise (or refresh) this monitor's overview. `rows` is the whole picture; the rows of
/// other monitors are ignored here and drawn by their own overlay.
pub fn raise(monitor: MonitorId, standing: Vec<(Standing, Camera)>) {
    overlay::note_main_thread();
    *lock(&STANDING) = standing;
    // A move in flight owns the camera: a redraw does not snap the picture to the model's.
    let moving = lock(&MOVING).iter().find(|m| m.monitor == monitor).map(|m| m.mv.camera());
    if let Some(cam) = moving {
        put_camera(monitor, cam);
    }
    show(monitor, &standing_rows(), true, false);
}

/// **Scroll or zoom**: the standing picture drawn through a new camera, without asking the
/// OS for the monitor again.
pub fn camera(monitor: MonitorId, camera: Camera, anchor: Option<(f64, f64)>, follow: bool) {
    overlay::note_main_thread();
    // A throw in flight survives only if a wheel notch's throw retargets it right after this camera.
    if let Some(l) = lock(&GLIDE).as_mut() {
        l.stale = true;
    }
    // While the surface is coming out, the camera moves where the move ends.
    if let Some(m) = lock(&MOVING).iter_mut().find(|m| m.monitor == monitor && m.mv.coming_out()) {
        m.mv.retarget_end(camera);
        return;
    }
    // One camera per monitor arrives on every move; the monitor it did not move draws nothing.
    if standing_camera(monitor).as_ref() == Some(&camera) && !lock(&ZOOM).iter().any(|z| z.monitor == monitor) {
        return;
    }
    let base = displayed(monitor);
    let to = camera.zoom;
    if !put_camera(monitor, camera) {
        return;
    }
    let old = {
        let mut zooming = lock(&ZOOM);
        zooming.iter().position(|z| z.monitor == monitor).map(|i| zooming.remove(i))
    };
    // The zoom moved and overview motion is on: the scale glides from where the eye has it, a
    // glide already running is retargeted and keeps its velocity.
    let glide = base.filter(|b| !follow && (b.zoom - to).abs() > 1e-9 && motion::animates(Motion::Overview));
    match glide {
        Some(base) => {
            let tuning = motion::tuning(Rider::Mirror(Motion::Overview));
            let (spring, last) = match old {
                Some(z) => {
                    let mut spring = z.spring;
                    spring.relaunch([(to * 1000.0) as f32], tuning);
                    (spring, z.last)
                }
                None => (Spring::launched([(base.zoom * 1000.0) as f32], [(to * 1000.0) as f32], tuning), None),
            };
            lock(&ZOOM).push(ZoomLive { monitor, base, at: anchor, spring, last });
        }
        None => {}
    }
    cadence();
    show(monitor, &standing_rows(), false, follow);
}

/// **A zoom in flight**: the scale (in thousandths, so the spring's pixel-sized rest threshold means
/// 0.0005) runs on the overview spring towards the model's zoom, and the picture is `base` refitted
/// at each scale about `at` - the point under the pointer stays still.
struct ZoomLive {
    monitor: MonitorId,
    base: Camera,
    at: Option<(f64, f64)>,
    spring: Spring<1>,
    last: Option<Instant>,
}

static ZOOM: Mutex<Vec<ZoomLive>> = Mutex::new(Vec::new());

impl ZoomLive {
    fn camera(&self, standing: &Standing, target: &Camera) -> Camera {
        let zoom = f64::from(self.spring.pos()[0]) / 1000.0;
        let mut c = match self.at {
            Some(at) => standing.refit(&self.base, zoom, at),
            None => Camera { zoom, ..self.base.clone() },
        };
        c.selected = target.selected;
        if self.at.is_none() {
            c.pan = target.pan;
        }
        c
    }
}

/// The camera this monitor's picture is drawn through now: the model's, or a zoom glide's.
fn displayed(monitor: MonitorId) -> Option<Camera> {
    let standing = lock(&STANDING);
    let (s, target) = standing.iter().find(|(s, _)| s.monitor == monitor)?;
    Some(match lock(&ZOOM).iter().find(|z| z.monitor == monitor) {
        Some(z) => z.camera(s, target),
        None => target.clone(),
    })
}

/// One frame of every zoom glide; a settled one hands the picture back to the model's camera.
fn zoom_tick() {
    let (monitors, done) = {
        let mut zooming = lock(&ZOOM);
        for z in zooming.iter_mut() {
            z.spring.step(frame_dt(&mut z.last));
        }
        let monitors: Vec<MonitorId> = zooming.iter().map(|z| z.monitor).collect();
        zooming.retain(|z| !z.spring.settled());
        (monitors, zooming.is_empty())
    };
    if monitors.is_empty() {
        return;
    }
    if done {
        cadence();
    }
    for monitor in monitors {
        show(monitor, &standing_rows(), false, false);
    }
}

/// **The one dt rule of every spring overview drives** (zoom, throw and camera move): the time since this
/// driver's last frame, none on its first, and never more than a stolen frame's worth. Read off the
/// high-resolution clock: the pump's millisecond tick steps 15.6 ms at a time, which at a frame's
/// cadence is a dt of nothing every other frame.
fn frame_dt(last: &mut Option<Instant>) -> f32 {
    let now = Instant::now();
    let dt = last.map_or(0.0, |t| (now - t).as_secs_f32()).min(0.05);
    *last = Some(now);
    dt
}

/// A camera the shell itself drives (a move): set and drawn, no zoom glide.
fn set_camera(monitor: MonitorId, camera: Camera) {
    put_camera(monitor, camera);
    show(monitor, &standing_rows(), false, true);
}

/// A glide in flight: the model rested at its camera, this draws the leftover of the throw.
struct Gliding {
    monitor: MonitorId,
    glide: overview::Glide,
    last: Option<Instant>,
    /// A released grab's glide: the picture is drawn on this spring alone, so the release keeps
    /// its speed. A wheel notch's glide keeps the tiles' own springs under it.
    direct: bool,
    /// A camera arrived and no throw has retargeted this glide since: its leftover belongs to a move
    /// that is over (a keyboard move), and the next frame ends it.
    stale: bool,
}

static GLIDE: Mutex<Option<Gliding>> = Mutex::new(None);

/// **A released grab**: glide the picture from where it was let go to the rest the model already
/// holds, on a spring started with the release velocity - or not at all with overview motion off.
pub fn throw(monitor: MonitorId, throw: overview::Throw) {
    overlay::note_main_thread();
    let tuning = tuning();
    // A notch while gliding on the same axis moves the target and keeps the speed: one fluid move.
    if let Some(l) = lock(&GLIDE).as_mut().filter(|l| l.monitor == monitor && l.glide.same_axis(&throw) && throw.retarget) {
        l.glide.retarget(throw.residual);
        l.stale = false;
        return;
    }
    let Some(glide) = overview::Glide::start(throw, tuning).filter(|g| !g.settled()) else {
        return;
    };
    *lock(&GLIDE) = Some(Gliding { monitor, glide, last: None, direct: !throw.retarget, stale: false });
    cadence();
    draw_glide();
}

/// One frame of the glide, on the pan cadence (the main thread, where the picture is drawn).
pub fn glide_tick() {
    zoom_tick();
    let (monitor, direct, done) = match lock(&GLIDE).as_mut() {
        Some(l) => {
            l.glide.step(frame_dt(&mut l.last));
            (l.monitor, l.direct, l.stale || l.glide.settled())
        }
        None => return,
    };
    if done {
        end_glide();
        show(monitor, &standing_rows(), false, direct);
    } else {
        draw_glide();
    }
}

/// The picture through the glide's camera; the standing rest camera is left as the model set it.
fn draw_glide() {
    let (monitor, rows, direct) = {
        let live = lock(&GLIDE);
        let Some(l) = live.as_ref() else {
            return;
        };
        let rows: Vec<Row> = lock(&STANDING)
            .iter()
            .flat_map(|(s, c)| if s.monitor == l.monitor { s.rows(&l.glide.camera(c)) } else { s.rows(c) })
            .collect();
        (l.monitor, rows, l.direct)
    };
    show(monitor, &rows, false, direct);
}

fn end_glide() {
    if lock(&GLIDE).take().is_some() {
        cadence();
    }
}

/// A finger on the touchpad: the model sees its lift only on a tick, so the cadence runs while it is down.
static FINGER: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// **The one place the pan cadence is decided**: it runs while anything overview draws is moving - a camera
/// move, a zoom or throw glide - while the model carries something over the picture, and while a
/// finger is on the touchpad (as long as the model's own quiet frame budget has not passed). Called after
/// every change of any of them.
pub fn cadence() {
    let touching = lock(&FINGER).is_some_and(|t| t.elapsed().as_millis() as u64 <= 2 * overview::TOUCH_QUIET_MS);
    let live = moving()
        || !lock(&ZOOM).is_empty()
        || lock(&GLIDE).is_some()
        || CARRYING.load(Ordering::Relaxed)
        || touching;
    crate::shell::observe::pan(live);
}

/// The model has something carried over the picture ([`carrying`]).
static CARRYING: AtomicBool = AtomicBool::new(false);

/// **Told by the pump after every event**: whether a window, a column or a content drag's
/// load is being carried over the picture. The row under it scrolls on the cadence - which
/// used to run for a carried *column* only, so a window or a load held at an edge scrolled
/// nothing.
pub fn carrying(on: bool) {
    if CARRYING.swap(on, Ordering::Relaxed) != on {
        cadence();
    }
}

/// **A press, grab or scroll while gliding**: the glide stops, and the camera it was drawing is
/// what the model must continue from.
fn catch() -> Option<(MonitorId, Camera)> {
    let Some(live) = lock(&GLIDE).take() else {
        return catch_zoom();
    };
    cadence();
    let rest = standing_camera(live.monitor)?;
    Some((live.monitor, live.glide.camera(&rest)))
}

/// A zoom glide taken over: the camera it drew becomes the standing one, so the model's republished
/// camera at that scale starts no new glide.
fn catch_zoom() -> Option<(MonitorId, Camera)> {
    let monitor = lock(&ZOOM).first()?.monitor;
    let seen = displayed(monitor)?;
    lock(&ZOOM).retain(|z| z.monitor != monitor);
    put_camera(monitor, seen.clone());
    cadence();
    Some((monitor, seen))
}

struct Moving {
    monitor: MonitorId,
    mv: CameraMove,
    last: Option<Instant>,
}

static MOVING: Mutex<Vec<Moving>> = Mutex::new(Vec::new());
/// Monitors whose camera arrived and the model has not heard of yet.
static ARRIVED: Mutex<Vec<MonitorId>> = Mutex::new(Vec::new());
/// How much of the backdrop and chrome is shown: `1.0` at rest in overview, `0.0` at camera zoom 1.
static FADE: Mutex<Vec<(MonitorId, f32)>> = Mutex::new(Vec::new());

/// The fade of one monitor's surface: the moves are per monitor, and so is what they fade.
fn fade_of(monitor: MonitorId) -> f32 {
    lock(&FADE).iter().find(|(m, _)| *m == monitor).map_or(1.0, |(_, f)| *f)
}

fn set_fade(monitor: MonitorId, fade: f32) {
    let mut all = lock(&FADE);
    match all.iter_mut().find(|(m, _)| *m == monitor) {
        Some(slot) => slot.1 = fade,
        None => all.push((monitor, fade)),
    }
}

/// Whether a camera move (going in or coming out) is still travelling.
pub fn moving() -> bool {
    !lock(&MOVING).is_empty()
}

fn tuning() -> Option<(f32, f32)> {
    motion::animates(Motion::Overview).then(|| motion::tuning(Rider::Mirror(Motion::Overview)))
}

/// Start the move of `monitor` to `to`, fading to `fade_to`: from `from` unless one is
/// already travelling, which is turned around from where it stands.
fn start_move(monitor: MonitorId, from: Camera, to: Camera, fade_to: f32) {
    let mut all = lock(&MOVING);
    let mv = match all.iter().position(|m| m.monitor == monitor) {
        Some(i) => all.remove(i).mv.reverse(to, fade_to, tuning()),
        None => CameraMove::new(from, to, fade_of(monitor), fade_to, tuning()),
    };
    all.push(Moving { monitor, mv, last: None });
}

/// **Going in**: the camera move from where this monitor's picture stands to `to`.
pub fn close_in(monitor: MonitorId, to: Camera) {
    overlay::note_main_thread();
    // What the eye sees now - a zoom glide's picture, not the model's end of it - is where the move starts.
    let from = displayed(monitor);
    lock(&ZOOM).retain(|z| z.monitor != monitor);
    match from {
        Some(from) => start_move(monitor, from, to, 0.0),
        None => lock(&ARRIVED).push(monitor),
    }
    cadence();
}

/// **The camera at `from`, with the shown strip where it is on screen**: the model's offset is where
/// the strip is going, and a real window mid-glide stands elsewhere. The first column of the shown row
/// that is placed (its target meets the screen, and it is a live window) says by how far.
fn on_screen(standing: &Standing, mut from: Camera) -> Camera {
    let Some(row) = standing.rows(&from).into_iter().find(|r| r.workspace == from.shown) else { return from };
    let seen = row.columns.iter().flat_map(|c| &c.tiles).filter(|t| t.rect.x < standing.work.right() && t.rect.right() > standing.work.x).find_map(|t| {
        let hwnd = win::hwnd_of(t.id);
        let frame = win::frame_bounds(hwnd).filter(|_| !win::is_minimized(hwnd))?;
        Some(f64::from(frame.left) - t.rect.x)
    });
    if let (Some(dx), Some(off)) = (seen, from.offsets.get_mut(from.shown)) {
        *off -= dx;
    }
    from
}

/// **Coming out**: the surface goes up at `from` (zoom 1, the strip as it stands) and the same
/// move carries it to the session's camera, which `standing` holds. Mid-closing it turns around.
pub fn open_out(monitor: MonitorId, mut standing: Vec<(Standing, Camera)>, from: Camera) {
    overlay::note_main_thread();
    let Some(to) = standing.iter().find(|(s, _)| s.monitor == monitor).map(|(_, c)| c.clone()) else { return };
    let travelling = lock(&MOVING).iter().any(|m| m.monitor == monitor);
    // The move starts from what is drawn: a strip still gliding stands short of the model's offset.
    let from = match standing.iter().find(|(s, _)| s.monitor == monitor) {
        Some((s, _)) if !travelling => on_screen(s, from),
        _ => from,
    };
    if !travelling {
        set_fade(monitor, 0.0);
        for (s, c) in standing.iter_mut() {
            if s.monitor == monitor {
                *c = from.clone();
            }
        }
    }
    *lock(&STANDING) = standing;
    show(monitor, &standing_rows(), true, false);
    start_move(monitor, from, to, 1.0);
    cadence();
}

/// One frame of every camera move, and the monitors whose move just arrived.
pub fn move_step(at_ms: u64) -> Vec<DomainEvent> {
    let frames: Vec<(MonitorId, Camera, bool)> = lock(&MOVING)
        .iter_mut()
        .map(|c| {
            c.mv.step(frame_dt(&mut c.last));
            set_fade(c.monitor, c.mv.fade());
            (c.monitor, c.mv.camera(), c.mv.settled())
        })
        .collect();
    for (monitor, cam, done) in frames {
        set_camera(monitor, cam);
        if done {
            lock(&MOVING).retain(|c| c.monitor != monitor);
            lock(&ARRIVED).push(monitor);
        }
    }
    std::mem::take(&mut *lock(&ARRIVED)).into_iter().map(|monitor| DomainEvent::OverviewArrived { monitor, at_ms }).collect()
}

/// The picture as the model would publish it: every monitor's standing rows, through its camera.
fn standing_rows() -> Vec<Row> {
    let standing = lock(&STANDING);
    let zooming = lock(&ZOOM);
    let rows = standing.iter().flat_map(|(s, c)| match zooming.iter().find(|z| z.monitor == s.monitor) {
        Some(z) => s.rows(&z.camera(s, c)),
        None => s.rows(c),
    });
    rows.collect()
}

static STANDING: Mutex<Vec<(Standing, Camera)>> = Mutex::new(Vec::new());

/// The camera the model last gave `monitor`'s standing picture.
fn standing_camera(monitor: MonitorId) -> Option<Camera> {
    lock(&STANDING).iter().find(|(s, _)| s.monitor == monitor).map(|(_, c)| c.clone())
}

/// Replace it; whether the monitor has a standing picture at all.
fn put_camera(monitor: MonitorId, camera: Camera) -> bool {
    match lock(&STANDING).iter_mut().find(|(s, _)| s.monitor == monitor) {
        Some(slot) => {
            slot.1 = camera;
            true
        }
        None => false,
    }
}
/// Each monitor's overlay rectangle as last read from the OS; a camera move reuses it.
static BOUNDS: Mutex<Vec<(MonitorId, (i32, i32, i32, i32))>> = Mutex::new(Vec::new());

/// The window overview took the foreground from, 0 while it holds none.
static TOOK_FROM: AtomicIsize = AtomicIsize::new(0);

/// **Overview takes the foreground while it is up** - the one exception to the overlay
/// family's rule. A game in a match pins the cursor (`ClipCursor`, re-centring) for as long
/// as it is the foreground and lets go only when it is deactivated, so an overview that
/// left it the foreground showed a picture the mouse could not reach. The window is our
/// own, so the model never hears of the move (`WINEVENT_SKIPOWNPROCESS`).
pub fn take_foreground(monitor: MonitorId) {
    // Handles first, lock dropped: `SetForegroundWindow` sends to our own window procedure.
    let (ours, mine): (Vec<isize>, Option<isize>) = {
        let overlays = lock(&OVERLAYS);
        let mine = overlays.iter().find(|o| o.monitor == monitor).map(|o| o.hwnd);
        (overlays.iter().map(|o| o.hwnd).collect(), mine)
    };
    let Some(mine) = mine else {
        return;
    };
    unsafe {
        let fg = GetForegroundWindow().0 as isize;
        if ours.contains(&fg) {
            return;
        }
        TOOK_FROM.store(fg, Ordering::Relaxed);
        let _ = place::foreground(hwnd(mine));
        // For a program that does not unclip on deactivation.
        let _ = ClipCursor(None);
    }
}

/// **And hands it back** on the way down, unless the session's close already sent the
/// foreground somewhere (a `Focus`, the desktop) - only if it is still ours.
pub fn give_back_foreground() {
    let prev = TOOK_FROM.swap(0, Ordering::Relaxed);
    if prev == 0 {
        return;
    }
    let ours: Vec<isize> = lock(&OVERLAYS).iter().map(|o| o.hwnd).collect();
    if ours.contains(&(unsafe { GetForegroundWindow() }.0 as isize)) {
        let _ = place::foreground(hwnd(prev));
    }
}

/// Lower it. The window hides here; the renderer then releases the tiles' thumbnails, the
/// picture and the chrome's springs ([`crate::shell::curtain::overview_close`]): the
/// overlay is raised and lowered by hand, but a forgotten handle is a program that dies
/// overnight all the same (ticket 34).
pub fn lower(monitor: MonitorId) {
    lock(&MOVING).retain(|c| c.monitor != monitor);
    set_fade(monitor, 1.0);
    hide_marker();
    end_glide();
    note_up(monitor, false);
    lock(&EVENTS).clear();
    let Some(h) = overlay_of(monitor) else {
        return;
    };
    unsafe {
        let _ = ShowWindow(hwnd(h), SW_HIDE);
    }
    crate::shell::curtain::overview_close(monitor);
}

/// The monitors overview is up on.
static UP: Mutex<Vec<MonitorId>> = Mutex::new(Vec::new());

/// Whether overview is up on `monitor`: a shell that covers an empty desk lets it be seen.
pub fn is_up(monitor: MonitorId) -> bool {
    lock(&UP).contains(&monitor)
}

fn note_up(monitor: MonitorId, up: bool) {
    let mut list = lock(&UP);
    let was = list.contains(&monitor);
    list.retain(|m| *m != monitor);
    if up {
        list.push(monitor);
    }
    drop(list);
    if was != up {
        crate::shell::frame::repaint_all();
    }
}

/// **Overview went down on `monitor`**, said by the renderer once its tiles are released:
/// the chrome's springs go, and the icon cache the session filled.
pub(crate) fn forget(monitor: MonitorId) {
    lock(&ANIM).retain(|(m, _)| *m != monitor);
    icons::forget_handles();
}

/// **One wheel message per frame and kind**: neighbours of the same kind add up, at the
/// later one's point. A touchpad's sub-notch units merge only while the sum stays
/// sub-notch, since the model counts a discrete event as whole notches and a continuous
/// one as travel.
pub fn coalesce_wheels(events: Vec<(PointerInput, f64, f64)>) -> Vec<(PointerInput, f64, f64)> {
    use crate::model::pointer::is_discrete;
    let mut out: Vec<(PointerInput, f64, f64)> = Vec::new();
    for (input, x, y) in events {
        let merged = match (out.last().map(|l| l.0), input) {
            (Some(PointerInput::Zoom { delta: a }), PointerInput::Zoom { delta: b }) => {
                Some(PointerInput::Zoom { delta: a + b })
            }
            (
                Some(PointerInput::Wheel { horizontal: h, delta: a, shift: s }),
                PointerInput::Wheel { horizontal, delta: b, shift },
            ) if (h, s) == (horizontal, shift)
                && is_discrete(a) == is_discrete(b)
                && is_discrete(a + b) == is_discrete(a) =>
            {
                Some(PointerInput::Wheel { horizontal, delta: a + b, shift })
            }
            _ => None,
        };
        match merged {
            Some(m) => *out.last_mut().expect("merged into a last one") = (m, x, y),
            None => out.push((input, x, y)),
        }
    }
    out
}

/// A wheel notch or zoom for the picture, at a screen point: this window's own, or one the mouse hook
/// took from the move loop of a window carried in from the strip (that loop's window hears the wheel).
pub fn wheel(input: PointerInput, x: f64, y: f64) {
    lock(&WHEELS).push((input, x, y));
    overlay::wake();
}

/// Everything the overlay's mouse has to say, as overlay events. **This file no longer
/// keeps a press** (ticket 3): what a release means, whether the press ever became a
/// drag comes back as an intent.
pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    // The wheel travels as the hook's own pointer events, the cursor ahead of each one:
    // the hook reports nothing while this window has the foreground, so the model would
    // otherwise aim the wheel at where the cursor was when overview opened.
    let wheels = coalesce_wheels(std::mem::take(&mut *lock(&WHEELS))).into_iter().flat_map(|(input, x, y)| {
        [PointerInput::Moved { x, y }, input].map(|input| DomainEvent::Pointer { input, at_ms })
    });
    let events: Vec<_> = std::mem::take(&mut *lock(&EVENTS));
    let wheels: Vec<DomainEvent> = wheels.collect();
    // A discrete notch retargets a glide in flight (the model's throw carries the move); a finger or a
    // zoom takes the picture over where it is. A finger also needs the cadence to see its lift.
    let notch = |e: &DomainEvent| {
        matches!(e, DomainEvent::Pointer { input: PointerInput::Wheel { delta, shift: false, .. }, .. } if crate::model::pointer::is_discrete(*delta))
    };
    let finger = wheels.iter().any(|e| matches!(e, DomainEvent::Pointer { input: PointerInput::Wheel { .. }, .. }) && !notch(e));
    if finger {
        *lock(&FINGER) = Some(std::time::Instant::now());
        cadence();
    }
    let takes_over = events.iter().any(|(msg, ..)| *msg == WM_LBUTTONDOWN) || finger;
    // A notch retargets a throw but stops a zoom glide where it is.
    let caught = if takes_over {
        catch()
    } else if wheels.iter().any(notch) {
        catch_zoom()
    } else {
        None
    }
        .map(|(monitor, camera)| DomainEvent::OverviewCaught { monitor, camera, at_ms });
    caught
        .into_iter()
        .chain(events
        .into_iter()
        .filter_map(|(msg, x, y)| {
            let pan = match msg {
                WM_RBUTTONDOWN => Some((MouseButton::Right, PointerPhase::Down)),
                WM_MBUTTONDOWN => Some((MouseButton::Middle, PointerPhase::Down)),
                WM_RBUTTONUP | WM_MBUTTONUP => lock(&PAN_BUTTON).take().map(|b| (b, PointerPhase::Up)),
                WM_MOUSEMOVE => (*lock(&PAN_BUTTON)).map(|b| (b, PointerPhase::Moved)),
                _ => None,
            };
            if let Some((button, phase)) = pan {
                // A right or middle press during a left carry only aims the drop: it is no pan, so
                // the moves that follow stay the carry's.
                if phase == PointerPhase::Down && !left_held() {
                    *lock(&PAN_BUTTON) = Some(button);
                }
                return Some(DomainEvent::OverviewPan { button, phase, at: (x, y), at_ms });
            }
            let phase = match msg {
                WM_LBUTTONDOWN => PointerPhase::Down,
                WM_MOUSEMOVE => PointerPhase::Moved,
                WM_LBUTTONUP => PointerPhase::Up,
                _ => return None,
            };
            Some(DomainEvent::Overlay {
                event: OverlayEvent {
                    surface: OverlaySurface::Overview,
                    phase,
                    at: (x, y),
                },
                at_ms,
            })
        }))
        .chain(wheels)
        .collect()
}

// -------------------------------------------------------------------------------------
// The picture
// -------------------------------------------------------------------------------------

/// The one place a picture is built: the chrome and the tiles (with their labels), handed
/// to the renderer in one command. Called both to raise the overlay and to redraw it after
/// a lift or a drop - there is no second path. Registering, springing, cutting and
/// pushing the tiles' thumbnails is the renderer's ([`crate::shell::curtain`]).
fn show(monitor: MonitorId, rows: &[Row], fresh: bool, direct: bool) {
    let mine: Vec<&Row> = rows.iter().filter(|r| r.monitor == monitor).collect();
    // The union of this monitor's rows is its work area, arrived at from the picture
    // instead of asked of Win32 a second time.
    let Some(area) = mine.iter().map(|r| r.rect).reduce(Rect::union) else {
        return;
    };
    // **The monitor under our top bar, the taskbar covered** (topmost, below). The OS's
    // own rectangle rather than the union of the rows, because the margins around the
    // rows are desktop the veil still has to hide - and falling back to that union if the
    // handle is stale is a veil one margin short, which is better than none.
    let cached = lock(&BOUNDS).iter().find(|(m, _)| *m == monitor).map(|(_, b)| *b);
    let bounds = cached.filter(|_| !fresh).or_else(|| {
        let found = crate::shell::monitors::enumerate().into_iter().find(|m| m.id == monitor).map(|m| {
            // Inside the Frame shell overview is the desktop inside the frame (its work area),
            // and the frame stays on top of it, usable.
            if crate::shell::frame::hosting() {
                // But a shell that does not fill its bands: what shows between its things is the room's too.
                let w = if dress::now().on() { m.bounds } else { m.work_area };
                return (w.left, w.top, w.right - w.left, w.bottom - w.top);
            }
            let b = m.bounds;
            crate::shell::bar::below((b.left, b.top, b.right - b.left, b.bottom - b.top), m.dpi as f64 / 96.0)
        });
        if let Some(b) = found {
            let mut all = lock(&BOUNDS);
            all.retain(|(m, _)| *m != monitor);
            all.push((monitor, b));
        }
        found
    });
    let (x, y, w, h) = bounds.unwrap_or((area.x as i32, area.y as i32, area.w as i32, area.h as i32));

    let mut overlays = lock(&OVERLAYS);
    let mut born = false;
    let i = match overlays.iter().position(|o| o.monitor == monitor) {
        Some(i) => i,
        None => {
            born = true;
            // Catching, and never layered any more: the backdrop is our own fill at
            // `VEIL_ALPHA`, not a window-level alpha, so foreign pixels drawn on top of
            // us by DWM never fade with it (`spec.md` §9).
            let Some(hwnd) = overlay::open(
                OVERLAY_CLASS,
                w!("NiriWin overview"),
                Some(wnd_proc),
                overlay::Brush::None,
                overlay::EX_CATCHING | WS_EX_NOREDIRECTIONBITMAP,
                (x, y, w, h),
            ) else {
                return;
            };
            crate::shell::bar_drop::register_witness(hwnd, monitor);
            overlays.push(Overlay {
                monitor,
                hwnd: hwnd.0 as isize,
                origin: (x, y),
            });
            overlays.len() - 1
        }
    };
    let dest_hwnd = overlays[i].hwnd;
    let dest = hwnd(dest_hwnd);
    overlays[i].origin = (x, y);
    // Re-asserted topmost on every picture of the model's: the taskbar is topmost too, and
    // whichever was raised last wins. A camera frame (a scroll, a zoom, a glide - up to one a
    // mouse move) moves no window: the two calls are the dearest thing here.
    if fresh || born {
        // The shell first: the overview goes right under it, and over what else is always on top.
        crate::shell::frame::raise(monitor);
        zorder::put(dest, zorder::Tier::Overview, Some((x, y, w, h)), SWP_SHOWWINDOW);
        note_up(monitor, true);
    }
    drop(overlays);

    let sc = crate::shell::overview_scene::scene(rows, monitor, (x, y), w);
    let (picture, tiles) = picture_of(sc, direct, |id| {
        let src = win::hwnd_of(id);
        (win::title(src), overlay::icon_of(src))
    });
    // No lock of this file is held across the push: the renderer reads none for the scene.
    crate::shell::curtain::overview_scene(monitor, dest_hwnd, w, h, picture, tiles);
}

/// The chrome and the tiles of `sc`; `who` says a window's title and icon. A plate names its column: the
/// column's own `name` when it has one, else the title of its focused window.
fn picture_of(sc: crate::shell::overview_scene::Scene, direct: bool, who: impl Fn(WindowId) -> (String, isize)) -> (Picture, Vec<(SceneTile, Label)>) {
    let picture = Picture {
        rows: sc.rows,
        tags: sc.tags,
        row_frame: sc.row_frame,
        column_frame: sc.column_frame,
        plates: sc
            .plates
            .into_iter()
            .map(|p| {
                let (title, icon) = p.head.map(&who).unwrap_or_default();
                Plate { rect: p.rect, lead: p.lead, title: p.name.unwrap_or(title), icon }
            })
            .collect(),
        spines: sc.spines,
        motion: lock(&NEXT_MOTION).take().unwrap_or(Motion::Overview),
        direct,
    };
    let tiles = sc
        .tiles
        .into_iter()
        .map(|t| {
            let (title, icon) = who(t.id);
            (t, Label { title, icon })
        })
        .collect();
    (picture, tiles)
}

/// The overview of `rows` on a `w` by `h` monitor in memory, at rest, premultiplied BGRA (shots and tests):
/// all of it but the windows' pictures, which are the compositor's.
pub fn offscreen(kit: &Kit, rows: &[Row], monitor: MonitorId, (w, h): (u32, u32), title: impl Fn(WindowId) -> String) -> Result<Vec<u8>, String> {
    let (p, tiles) = picture_of(crate::shell::overview_scene::scene(rows, monitor, (0, 0), w as i32), true, |id| (title(id), 0));
    let drawn: Vec<(WindowId, &Label, [f32; 4], bool)> = tiles.iter().map(|(t, l)| (t.id, l, rect_f(t.rect), true)).collect();
    let still = Chrome { views: p.rows.iter().map(|r| rect_f(r.1)).collect(), row_frame: p.row_frame.map(rect_f), column_frame: p.column_frame.map(rect_f), reveal: REVEALED, bar: None, fade: 1.0 };
    kit.offscreen(w, h, |kit| paint_on(kit, w as f32, h as f32, &p, &drawn, &still))
}

/// Which registrations a repicture drops: a window in both pictures keeps its own.
pub fn thumbs_gone(have: &[WindowId], want: &[WindowId]) -> Vec<WindowId> {
    have.iter().copied().filter(|i| !want.contains(i)).collect()
}

// -------------------------------------------------------------------------------------
// The landing hold
// -------------------------------------------------------------------------------------

/// What the marker popup draws: a hollow frame, or a frame
/// traced clockwise for the fraction `p` of its perimeter (a landing hold filling).
#[derive(Clone, Copy)]
enum MarkerShape {
    Frame,
    Ring(f64),
}

/// A landing hold, drawn: the target's accent frame - traced clockwise from its top-left
/// corner, as much of its perimeter as the hold has got through (the ring) - then lit on
/// the blink's even steps.
pub fn land(view: Option<crate::model::overview::LandView>) {
    use crate::model::overview::LandPhase;
    match view {
        Some(v) => match v.phase {
            LandPhase::Ring(p) => place_marker(v.monitor, v.frame, MarkerShape::Ring(p.clamp(0.0, 1.0)), overlay::CLICK_THROUGH_ALPHA),
            LandPhase::Blink(n) if n % 2 == 0 => place_marker(v.monitor, v.frame, MarkerShape::Frame, overlay::CLICK_THROUGH_ALPHA),
            LandPhase::Blink(_) => hide_marker(),
        },
        None => hide_marker(),
    }
}

/// The frame of a `w` x `h` window, `t` thick, drawn clockwise from the top-left corner
/// for the fraction `p` of its perimeter: the marker's region while a landing hold fills.
unsafe fn ring_region(w: i32, h: i32, t: i32, p: f64) -> windows::Win32::Graphics::Gdi::HRGN {
    let mut left = (p * (2 * (w + h)) as f64) as i32;
    let region = CreateRectRgn(0, 0, 0, 0);
    // (length of the side, the rectangle for the first `n` px of it)
    let sides: [(i32, &dyn Fn(i32) -> (i32, i32, i32, i32)); 4] = [
        (w, &|n| (0, 0, n, t)),
        (h, &|n| (w - t, 0, w, n)),
        (w, &|n| (w - n, h - t, w, h)),
        (h, &|n| (0, h - n, t, h)),
    ];
    for (len, rect) in sides {
        let n = left.min(len);
        if n <= 0 {
            break;
        }
        let (a, b, c, d) = rect(n);
        let piece = CreateRectRgn(a, b, c, d);
        CombineRgn(Some(region), Some(region), Some(piece), RGN_OR);
        let _ = DeleteObject(piece.into());
        left -= n;
    }
    region
}

fn place_marker(monitor: MonitorId, rect: Rect, shape: MarkerShape, alpha: u8) {
    let mut h = MARKER.load(Ordering::Relaxed);
    if h == 0 {
        // Click-through, unlike the overlay it sits above: it must not eat the very
        // gesture it is drawn for. A bar of colour and nothing else - the class brush is
        // the whole of it, and it is the accent, because this *is* the insertion seam and
        // two ambers that could drift apart is what one accent exists to prevent (ticket
        // 25).
        let Some(created) = overlay::open(
            MARKER_CLASS,
            w!("NiriWin overview marker"),
            Some(ink_proc),
            overlay::Brush::Accent,
            overlay::EX_CLICK_THROUGH,
            (0, 0, 1, 1),
        ) else {
            return;
        };
        unsafe {
            let _ = SetLayeredWindowAttributes(
                created,
                COLORREF(0),
                alpha,
                LWA_ALPHA,
            );
        }
        h = created.0 as isize;
        MARKER.store(h, Ordering::Relaxed);
    }
    let marker = hwnd(h);
    let (w, height) = (rect.w.max(1.0) as i32, rect.h.max(1.0) as i32);
    unsafe {
        // A hollow frame rather than a filled block: a merge target is a column full of
        // thumbnails, and a filled marker would hide the very column it names. Nothing
        // of ours can be drawn over a thumbnail (issue 09), so the hole is a hole in the
        // window itself.
        let _ = SetLayeredWindowAttributes(marker, COLORREF(0), alpha, LWA_ALPHA);
        let region = match shape {
            MarkerShape::Ring(p) => ring_region(w, height, MARKER_W as i32, p),
            MarkerShape::Frame => {
                let outer = CreateRectRgn(0, 0, w, height);
                let inner = CreateRectRgn(
                    MARKER_W as i32,
                    MARKER_W as i32,
                    w - MARKER_W as i32,
                    height - MARKER_W as i32,
                );
                CombineRgn(Some(outer), Some(outer), Some(inner), RGN_DIFF);
                let _ = DeleteObject(inner.into());
                outer
            }
        };
        // The region belongs to the window from here on; Windows deletes it.
        let _ = SetWindowRgn(marker, Some(region), false);
        let above = overlay_of(monitor).unwrap_or_default();
        let _ = SetWindowPos(
            marker,
            (above != 0).then(|| hwnd(above)),
            rect.x as i32,
            rect.y as i32,
            w,
            height,
            SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        );
        let _ = ShowWindow(marker, SW_SHOWNA);
    }
}

fn hide_marker() {
    let h = MARKER.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = ShowWindow(hwnd(h), SW_HIDE);
        }
    }
}

/// The overview window on `monitor`, if overview is up there.
pub fn overlay_of(monitor: MonitorId) -> Option<isize> {
    lock(&OVERLAYS)
        .iter()
        .find(|o| o.monitor == monitor)
        .map(|o| o.hwnd)
}

/// **The zoom bar of this monitor as it is drawn now**: the model's arithmetic
/// ([`overview::zoom_bar`]) at the zoom the eye sees (a glide's, not yet the model's), in the
/// overlay's own coordinates. The thumb follows every zoom change whatever made it.
fn bar_of(monitor: MonitorId) -> Option<[[f32; 4]; 2]> {
    let zoom = displayed(monitor)?.zoom;
    let work = lock(&STANDING).iter().find(|(s, _)| s.monitor == monitor)?.0.work;
    let origin = lock(&OVERLAYS).iter().find(|o| o.monitor == monitor)?.origin;
    let bar = overview::zoom_bar(work, zoom);
    let local = |r: Rect| [(r.x - f64::from(origin.0)) as f32, (r.y - f64::from(origin.1)) as f32, r.w as f32, r.h as f32];
    Some([local(bar.track), local(bar.thumb)])
}

fn monitors() -> Vec<MonitorId> {
    lock(&OVERLAYS).iter().map(|o| o.monitor).collect()
}

// -------------------------------------------------------------------------------------
// The pointer
// -------------------------------------------------------------------------------------

/// A raw pointer message, screen coordinates already resolved, queued for [`pump`] to hand over.
fn record(hwnd: HWND, msg: u32, l: LPARAM) {
    let mut p = POINT {
        x: (l.0 & 0xFFFF) as u16 as i16 as i32,
        y: ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32,
    };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut p);
    }
    let (x, y) = (p.x as f64, p.y as f64);
    let mut q = lock(&EVENTS);
    let first = q.is_empty();
    if msg == WM_MOUSEMOVE && q.last().map(|e| e.0) == Some(WM_MOUSEMOVE) {
        q.pop();
    }
    q.push((msg, x, y));
    drop(q);
    if !first {
        return;
    }
    overlay::wake();
}

// -------------------------------------------------------------------------------------
// Windows
// -------------------------------------------------------------------------------------

/// The landing hold's marker is a bar of colour and nothing else: the
/// class brush is the whole of its drawing.
unsafe extern "system" fn ink_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(hwnd, msg, w, l)
}

/// Mouse in, picture out, and nothing else - the model is on the other thread's side of
/// a queue even though it is the same thread, exactly as the two hooks are. **No
/// `WM_PAINT` any more** (ticket `look/22`): the content is drawn by the curtain's
/// render thread, from `crate::shell::curtain`'s `OverviewScene`/`OverviewPaint`
/// commands, never from this window's own procedure.
unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // Clicking overview must not move the foreground: it changes once, on exit.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_KEYDOWN | WM_SYSKEYDOWN if crate::shell::keyboard::overview_key(w.0 as u32) => return LRESULT(0),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
            // Delta in the high word, the held keys in the low one; the point is in
            // screen coordinates already, unlike a button's. `Ctrl` is the zoom - and a
            // precision touchpad's pinch, which Windows delivers as exactly that.
            let delta = ((w.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            let (shift, ctrl) = (w.0 & 0x4 != 0, w.0 & 0x8 != 0);
            let at = |shift: u32| ((l.0 >> shift) & 0xFFFF) as u16 as i16 as f64;
            let input = match msg == WM_MOUSEWHEEL && ctrl {
                true => PointerInput::Zoom { delta },
                false => PointerInput::Wheel { horizontal: msg == WM_MOUSEHWHEEL, delta, shift },
            };
            wheel(input, at(0), at(16));
            return LRESULT(0);
        }
        WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
            if msg == WM_LBUTTONDOWN {
                // Capture, so a drag that leaves the work area - over the taskbar, onto
                // another monitor's overlay - still ends where the user let go.
                SetCapture(hwnd);
            } else if msg == WM_LBUTTONUP {
                let _ = ReleaseCapture();
            }
            record(hwnd, msg, l);
            return LRESULT(0);
        }
        // The right button, and the middle one with `Win` held: the model's pans.
        WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP => {
            let middle = msg == WM_MBUTTONDOWN || msg == WM_MBUTTONUP;
            let down = msg == WM_RBUTTONDOWN || msg == WM_MBUTTONDOWN;
            // An up is always passed on: the pump drops it when no pan stands down.
            if down && middle && !mouse::mod_held() {
                return LRESULT(0);
            }
            // With the left button held this press is a carry's toggle: the left button's
            // capture stays, and nothing here ends it.
            if !left_held() {
                if down {
                    SetCapture(hwnd);
                } else {
                    let _ = ReleaseCapture();
                }
            }
            record(hwnd, msg, l);
            return LRESULT(0);
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, w, l)
}

fn left_held() -> bool {
    (unsafe { GetKeyState(VK_LBUTTON.0 as i32) } as u16) & 0x8000 != 0
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

/// A poisoned lock here would mean a panic while the picture was half-built. There is
/// nothing to recover and nothing to lose: take it anyway.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// -------------------------------------------------------------------------------------
// The tile-rearrange spring, and the picture it drives (ticket `look/22`)
// -------------------------------------------------------------------------------------

/// **`overview`'s own mirror rule, felt at one rectangle**: animate if the movement
/// that owns it is on (`spec.md` §8's "the caller must already have confirmed
/// `animates`" - this is that confirmation), otherwise land in the same instant. Neither
/// [`motion::drive`] nor [`motion::reduced`] alone would catch `overview` switched off
/// on its own while a sibling movement stays on - only [`motion::animates`] names *this*
/// movement. The curtain's overview set springs its tiles through this too.
pub(crate) fn drive_tile(spring: &mut Spring<4>, target: [f32; 4], motion: Motion, direct: bool) {
    match tile_move(Some(spring.target()), target, moving(), direct, motion::animates(motion)) {
        TileMove::Glide => motion::drive(spring, target, Rider::Mirror(motion)),
        TileMove::Snap => spring.snap(target),
        TileMove::Born | TileMove::Keep => {}
    }
}

/// What one tile's spring does this frame.
#[derive(Debug, PartialEq)]
enum TileMove {
    /// Not shown yet: born at rest at its slot.
    Born,
    /// Its slot moved half a pixel or less: the spring is left alone.
    Keep,
    /// Lands in the same instant.
    Snap,
    /// Glides on the picture's motion tuning.
    Glide,
}

/// The pure tile-spring rule. `shown` is the target of the tile's spring, if it has one.
/// While the camera travels it is the one spring: tiles follow it exactly. So does a
/// picture drawn `direct` ([`Picture::direct`]), and a motion that does not animate.
fn tile_move(shown: Option<[f32; 4]>, target: [f32; 4], travelling: bool, direct: bool, animates: bool) -> TileMove {
    match shown {
        None => TileMove::Born,
        Some(s) if close(s, target) => TileMove::Keep,
        Some(_) if travelling || direct || !animates => TileMove::Snap,
        Some(_) => TileMove::Glide,
    }
}

/// One frame's spring, retargeted at where the model put it now. A frame that just
/// appeared - the session opened, or the keyboard came over from another monitor - is
/// born where it stands; one that went away goes with its spring.
fn follow(slot: &mut Option<Spring<4>>, target: Option<RECT>, motion: Motion, direct: bool) {
    let Some(target) = target.map(rect_f) else {
        *slot = None;
        return;
    };
    match slot {
        Some(s) => drive_tile(s, target, motion, direct),
        None => *slot = Some(Spring::new(target, target, motion::tuning(Rider::Mirror(motion)))),
    }
}

/// This monitor's chrome springs, retargeted against the picture it was just given, by
/// the tiles' own rule ([`drive_tile`]). The tiles themselves are the curtain's stand-ins;
/// the renderer calls this when it stages them, so both are stepped in the same pass.
pub(crate) fn reconcile(monitor: MonitorId, p: &Picture) {
    let (motion, direct) = (p.motion, p.direct);
    let mut anim = lock(&ANIM);
    if !anim.iter().any(|(m, _)| *m == monitor) {
        anim.push((monitor, Anim::default()));
    }
    let (_, a) = anim.iter_mut().find(|(m, _)| *m == monitor).unwrap();
    let first_ever = !a.shown_before;
    a.shown_before = true;
    if first_ever {
        let mut s = Spring::new([0.0], [0.0], motion::tuning(Rider::Mirror(Motion::Overview)));
        match motion::animates(Motion::Overview) {
            true => motion::drive(&mut s, [REVEALED], Rider::Mirror(Motion::Overview)),
            false => s.snap([REVEALED]),
        }
        a.reveal = Some(s);
    }

    // A copy of the screen keeps its spring across pictures by its workspace, so a zoom
    // or a walk to the next workspace moves it with the tiles standing on it.
    let mut views = Vec::with_capacity(p.rows.len());
    for &(ws, rect) in &p.rows {
        let mut slot = a.views.iter().position(|(w, _)| *w == ws).map(|i| a.views.remove(i).1);
        follow(&mut slot, Some(rect), motion, direct);
        views.extend(slot.map(|s| (ws, s)));
    }
    a.views = views;
    follow(&mut a.row_frame, p.row_frame, motion, direct);
    follow(&mut a.column_frame, p.column_frame, motion, direct);
    let frames = [&a.row_frame, &a.column_frame];
    if a.views.iter().any(|(_, s)| !s.settled())
        || frames.iter().any(|f| f.as_ref().is_some_and(|s| !s.settled()))
        || a.reveal.as_ref().is_some_and(|s| !s.settled())
    {
        ANIMATING.store(true, Ordering::Relaxed);
    }
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    (0..4).all(|i| (a[i] - b[i]).abs() <= 0.5)
}

pub(crate) fn rect_f(r: RECT) -> [f32; 4] {
    [
        r.left as f32,
        r.top as f32,
        (r.right - r.left) as f32,
        (r.bottom - r.top) as f32,
    ]
}

/// **Something of some monitor's chrome is moving.** Read by the curtain's frame loop,
/// which will not block while it is true - the fourth tenant of the one "something is
/// moving" predicate the bar and the configurator already are (`spec.md` §8).
pub(crate) fn animating() -> bool {
    ANIMATING.load(Ordering::Relaxed)
}

/// One frame of every monitor's chrome motion, stepped by the curtain's clock and by no
/// other. Returns whether the caller should now repaint every open overview - `false`
/// at rest, which is what lets that thread go back to sleep.
pub(crate) fn step(dt: f32) -> bool {
    if !ANIMATING.load(Ordering::Relaxed) {
        return false;
    }
    let mut settled = true;
    for (_, a) in lock(&ANIM).iter_mut() {
        let views = a.views.iter_mut().map(|(_, s)| s);
        for f in [&mut a.row_frame, &mut a.column_frame].into_iter().flatten().chain(views) {
            f.step(dt);
            settled &= f.settled();
        }
        if let Some(r) = a.reveal.as_mut() {
            r.step(dt);
            settled &= r.settled();
        }
    }
    if settled {
        ANIMATING.store(false, Ordering::Relaxed);
    }
    true
}

// -------------------------------------------------------------------------------------
// The picture, drawn
// -------------------------------------------------------------------------------------

/// **The veil**: `background` at `alpha`, over the whole of the surface. Everywhere nothing
/// else is drawn this is the whole of the picture - the desktop behind it read through a
/// fixed dimness, never a per-window one (`spec.md` §9). Overview's own surface paints it
/// at [`VEIL_ALPHA`], and again over the chrome as the reveal climbs.
fn veil(kit: &Kit, d: &Dress, w: f32, h: f32, alpha: f32) {
    if d.on() {
        return dress::room(kit, d, w, h, alpha);
    }
    kit.fill_rect(0.0, 0.0, w, h, BACKGROUND.load(Ordering::Relaxed), alpha);
}

/// **What one monitor's overview shows**: chrome below (the veil, every row's copy of
/// the screen, the keyboard row's wash, the tags, the plates), the tiles' under-layer,
/// chrome above (frames, zoom bar, reveal) - one draw, in that order.
///
/// Called from the curtain's render thread and nowhere else - the one thread that owns
/// the program's Direct2D device context (`spec.md` §1) - with the picture it was handed
/// and its overview stand-ins as `tiles`: each one's window, label, its spring's rectangle this
/// frame, and whether DWM has shown an image for it. Plates and spines ride those
/// rectangles, so a plate cannot part from its column.
pub(crate) fn paint(gpu: &Gpu, surface: &Surface, w: i32, h: i32, monitor: MonitorId, p: &Picture, tiles: &[(WindowId, &Label, [f32; 4], bool)]) {
    if w <= 0 || h <= 0 {
        return;
    }
    let bar = bar_of(monitor);
    let fade = fade_of(monitor);
    let _ = gpu.draw(surface, 96, |kit| {
        let (views, row_frame, column_frame, reveal) = lock(&ANIM)
            .iter()
            .find(|(m, _)| *m == monitor)
            .map(|(_, a)| {
                (
                    a.views.iter().map(|(_, s)| s.pos()).collect::<Vec<_>>(),
                    a.row_frame.as_ref().map(|s| s.pos()),
                    a.column_frame.as_ref().map(|s| s.pos()),
                    a.reveal.map_or(REVEALED, |s| s.pos()[0]),
                )
            })
            .unwrap_or((Vec::new(), None, None, REVEALED));
        paint_on(kit, w as f32, h as f32, p, tiles, &Chrome { views, row_frame, column_frame, reveal, bar, fade });
    });
}

/// [`paint`], with where everything stands this frame.
fn paint_on(kit: &Kit, w: f32, h: f32, p: &Picture, tiles: &[(WindowId, &Label, [f32; 4], bool)], chrome: &Chrome) {
    let d = dress::now();
    veil(kit, &d, w, h, VEIL_ALPHA * chrome.fade);
    let at = |id: WindowId| tiles.iter().find(|t| t.0 == id).map(|t| t.2);
    chrome_below(kit, &d, p, chrome, &at);

    // The under-layer takes everything it paints, so it reads no overview global.
    let spines: Vec<[f32; 4]> = p
        .spines
        .iter()
        .map(|sp| match sp.lead {
            Some(_) => rect_f(spine_rect(ride(&at, sp.lead, sp.rect), sp.i, sp.n)),
            None => rect_f(sp.rect),
        })
        .collect();
    let colours = UnderColours {
        background: BACKGROUND.load(Ordering::Relaxed),
        label: if d.on() { d.c.ink } else { LABEL.load(Ordering::Relaxed) },
        tile_line: TILE_LINE.load(Ordering::Relaxed),
        accent: if d.on() { d.c.accent } else { overlay::accent() },
    };
    paint_under(kit, &d, tiles, &spines, &colours);

    chrome_above(kit, &d, chrome, w, h);
}

/// Where a plate or a spine stands: on its lead tile's spring (read from the one lookup
/// `at`), or at rest.
fn ride(at: &dyn Fn(WindowId) -> Option<[f32; 4]>, lead: Option<(WindowId, i32)>, rest: RECT) -> [f32; 4] {
    let rest = rect_f(rest);
    match lead.and_then(|(id, off)| Some((at(id)?, off))) {
        Some((t, off)) => [t[0], t[1] - off as f32, t[2], rest[3]],
        None => rest,
    }
}

/// The chrome's own springs and numbers for one paint, read once under the lock.
struct Chrome {
    views: Vec<[f32; 4]>,
    row_frame: Option<[f32; 4]>,
    column_frame: Option<[f32; 4]>,
    reveal: f32,
    bar: Option<[[f32; 4]; 2]>,
    fade: f32,
}

/// **Chrome below the tiles**: row views with their wallpaper, the keyboard row's wash,
/// the row tags, and every column's plate.
fn chrome_below(kit: &Kit, d: &Dress, p: &Picture, f: &Chrome, at: &dyn Fn(WindowId) -> Option<[f32; 4]>) {
    let (views, fade) = (&f.views, f.fade);
    let background = BACKGROUND.load(Ordering::Relaxed);
    let accent = overlay::accent();

    // **Every workspace, as niri draws it**: a copy of the screen standing on the
    // backdrop - washed so an empty one still reads as a place, and outlined.
    let row_line = ROW_LINE.load(Ordering::Relaxed);
    let wallpaper = lock(&WALLPAPER).clone();
    if d.on() {
        for (i, r) in views.iter().enumerate() {
            let sel = p.row_frame.is_some() && p.rows.get(i).map(|x| x.1) == p.row_frame;
            let bare = p.rows.get(i).filter(|(_, at)| !p.plates.iter().any(|q| q.rect.top < at.bottom && q.rect.bottom >= at.top)).map(|x| x.0);
            dress::pane(kit, d, *r, sel, bare, fade, || match &wallpaper {
                Some((key, w, h, bgra)) => kit.image(*r, Some(cover(*w as f32, *h as f32, r[2], r[3])), 1.0, key, *w as i32, *h as i32, bgra),
                None => kit.fill_rect(r[0], r[1], r[2], r[3], row_line, 1.0),
            });
        }
    }
    for r in views.iter().filter(|_| !d.on()) {
        kit.fill_rect(r[0], r[1], r[2], r[3], row_line, VIEW_WASH * fade);
        if let Some((key, w, h, bgra)) = &wallpaper {
            let src = cover(*w as f32, *h as f32, r[2], r[3]);
            kit.image(*r, Some(src), fade, key, *w as i32, *h as i32, bgra);
        }
        kit.stroke_round_rect(r[0], r[1], r[2], r[3], 0.0, 1.0, row_line, fade);
    }
    // The keyboard's row, washed in the accent over its wallpaper and under the rest:
    // the frame's edges fall under thumbnails wherever a column reaches the row's rim, and the wash
    // says which row it is in every gap and on every empty strip.
    if let Some(r) = f.row_frame.filter(|_| !d.on()) {
        kit.fill_rect(r[0], r[1], r[2], r[3], accent, ROW_WASH);
    }

    // **Each row's number and name**, above its left end: over the plates' band, never
    // in it, and under every thumbnail DWM composes - so never over a tile. Scaled with
    // the canvas zoom, floored at `LABEL_PT` so it stays legible when zoomed far out.
    let tag_colour = LABEL.load(Ordering::Relaxed);
    for (i, (text, scale)) in p.tags.iter().enumerate() {
        let Some(v) = views.get(i).copied().or_else(|| p.rows.get(i).map(|(_, r)| rect_f(*r))) else {
            continue;
        };
        let pt = (LABEL_PT * 2.0 * scale).clamp(LABEL_PT, LABEL_PT * 2.0);
        // Only the gap above the plates' band and below the previous row is the
        // label's: shrink into it, and draw nothing where it is too thin to read.
        let room = i
            .checked_sub(1)
            .and_then(|j| views.get(j))
            .map_or(f32::MAX, |prev| v[1] - overview::PLATE_H as f32 - (prev[1] + prev[3]));
        if d.on() {
            let sel = p.row_frame.is_some() && p.rows.get(i).map(|x| x.1) == p.row_frame;
            dress::tag(kit, d, text, v[0], v[1] - overview::PLATE_H as f32, pt, room, sel, fade);
            continue;
        }
        let th = (pt * 1.5).min(room);
        if th < LABEL_PT {
            continue;
        }
        let pt = pt.min(th / 1.5);
        let ty = v[1] - overview::PLATE_H as f32 - th;
        kit.text(v[0], ty, v[2], th, text, pt, Weight::SemiBold, VAlign::Middle, tag_colour, fade);
    }

    // **Every column's plate** (spec.md §"The constraint that shapes the plate"):
    // drawn before the tile backgrounds, in the band `Cell::plate` reserved
    // and no tile ever occupies - so nothing painted after it can cover it, and it
    // covers nothing a thumbnail will be composited over.
    let label_colour = LABEL.load(Ordering::Relaxed);
    let tile_line = TILE_LINE.load(Ordering::Relaxed);
    for plate in &p.plates {
        paint_plate(kit, d, plate, ride(at, plate.lead, plate.rect), background, label_colour, tile_line, fade);
    }
}

/// What the under-layer paints with - passed in, so it reads no overview global.
struct UnderColours {
    background: u32,
    label: u32,
    tile_line: u32,
    accent: u32,
}

/// **The tile under-layer**, in overview's units (96 DPI, pixels as DIPs): a solid
/// backing plate (`background` at 1.0) under every tile, then each tile's icon (only
/// until DWM has shown an image - the `bool`) and title, then every tile's hairline,
/// then the tab spines in the accent. In that order, so a plate never covers a label
/// and a hairline never disappears under a fill. All rectangles are the caller's.
fn paint_under(kit: &Kit, d: &Dress, tiles: &[(WindowId, &Label, [f32; 4], bool)], spines: &[[f32; 4]], c: &UnderColours) {
    // **The solid backing plate** (`spec.md` §9): drawn before the label so the plate
    // never covers it, and before the tile's own hairline so the hairline is not
    // covered by the fill either.
    for &(_, _, r, _) in tiles {
        match d.on() {
            true => dress::mat(kit, d, r),
            false => kit.fill_rect(r[0], r[1], r[2], r[3], c.background, 1.0),
        }
    }
    for &(_, label, r, imaged) in tiles {
        paint_label(kit, label, r, c.label, imaged);
    }
    for &(_, _, r, _) in tiles.iter().filter(|_| !d.on()) {
        kit.stroke_round_rect(r[0], r[1], r[2], r[3], 0.0, 1.0, c.tile_line, 1.0);
    }
    // The spines wear the accent: a tab is what is active right now, and this is
    // the one thing on the tile that says the column has more of them.
    for &[x, y, w, h] in spines {
        kit.fill_round_rect(x, y, w, h, if d.on() { h / 2.0 } else { 0.0 }, c.accent, 1.0);
    }
}

/// **Chrome above the tiles**: the keyboard's row and column frames, the zoom bar, and
/// the reveal's veil laid over everything we drew.
fn chrome_above(kit: &Kit, d: &Dress, f: &Chrome, w: f32, h: f32) {
    let accent = overlay::accent();
    let row_line = ROW_LINE.load(Ordering::Relaxed);
    let tile_line = TILE_LINE.load(Ordering::Relaxed);
    let fade = f.fade;

    // **The keyboard's frames**, over every plate and hairline of ours and under the
    // thumbnails - which is why the column's is drawn outside its cell: its sides
    // stand in the gaps, its top on its own plate, its foot on the next row's plate.
    if let Some(r) = f.row_frame.filter(|_| !d.on()) {
        let k = ROW_FRAME_W;
        kit.stroke_round_rect(r[0] + k / 2.0, r[1] + k / 2.0, r[2] - k, r[3] - k, 0.0, k, accent, ROW_FRAME_ALPHA);
    }
    if let Some(c) = f.column_frame {
        let k = COLUMN_FRAME_W;
        if d.on() {
            let hole = Box2::new(c[0], c[1], c[0] + c[2], c[1] + c[3]).grow(2.0);
            dress::ring(kit, d, dress::Ring { hole, radius: 7.0, t: k, lap: 0.0, rgb: d.c.accent, came: 1.0, a: 1.0 }, 1.0);
        } else {
            kit.stroke_round_rect(c[0] - k / 2.0, c[1] + k / 2.0, c[2] + k, c[3], 0.0, k, accent, 1.0);
        }
    }

    // **The zoom bar**: a track in the row colour with the accent thumb on it, over the
    // rows (the bar is drawn after them) and under the thumbnails like every other chrome.
    if let Some([t, th]) = f.bar {
        let r = t[2] / 2.0;
        kit.fill_round_rect(t[0], t[1], t[2], t[3], r, row_line, 0.5 * fade);
        kit.stroke_round_rect(t[0], t[1], t[2], t[3], r, 1.0, tile_line, fade);
        kit.fill_round_rect(th[0], th[1], th[2], th[3], r, accent, fade);
    }

    // **The chrome fading in** ([`Anim::reveal`]): the veil again, laid over every
    // plate, label and frame and thinned as the reveal climbs. The thumbnails are
    // DWM's and compose over all of it, so the windows stay at full strength while
    // only what we drew arrives. One fill instead of an alpha threaded through every
    // call above - the icons have no alpha to thread.
    let cover = 1.0 - (f.reveal / REVEALED).clamp(0.0, 1.0);
    if cover > 0.0 {
        veil(kit, d, w, h, cover);
    }
}

/// A column's plate: a solid caption band naming it, in the rectangle the model
/// reserved (`Cell::plate`) and drawn nowhere else - the rect arrives already correct
/// and is never recomputed here.
///
/// The icon sits at the left, inset by the same air the tab strip insets its own icon by
/// (`tab_strip::PADDING`, 4 px); the title follows it, vertically centred at `LABEL_PT`
/// in [`Weight::SemiBold`] - the plate *names* the column, where a tile's own label only
/// *describes* one. A bottom hairline in `tile_line` reads the plate as attached to its
/// column rather than floating above it.
fn paint_plate(kit: &Kit, d: &Dress, plate: &Plate, at: [f32; 4], background: u32, label: u32, tile_line: u32, fade: f32) {
    let [x, y, w, h] = at;
    let label = if d.on() {
        dress::plate(kit, d, Box2::new(x, y, x + w, y + h), fade)
    } else {
        kit.fill_rect(x, y, w, h, background, fade);
        kit.fill_rect(x, y + h - 1.0, w, 1.0, tile_line, fade);
        label
    };

    // The tab strip's own inset (`tab_strip::PADDING`); a rounded plate wants more.
    let air: f32 = if d.on() { 9.0 } else { 4.0 };
    let mut text_x = x + air;
    // The icon is the floor this degrades to, so it is drawn whenever it fits at all -
    // one air either side is what "fits", not two plus a title's worth (R-02).
    if plate.icon != 0 && w > PLATE_ICON + air {
        if let Some((iw, ih, bgra)) = icons::icon_from_handle(plate.icon) {
            kit.icon(
                x + air,
                y + (h - PLATE_ICON) / 2.0,
                PLATE_ICON,
                &format!("plate{:x}", plate.icon),
                iw,
                ih,
                &bgra,
            );
        }
        text_x = x + air + PLATE_ICON + air;
    }
    // No room for even the icon's title: the icon alone stands for the column.
    let avail = (x + w - air - text_x).max(0.0);
    if plate.title.is_empty() || avail <= 0.0 {
        return;
    }
    let measured = kit.text_width(&plate.title, LABEL_PT, Weight::SemiBold);
    kit.clip(text_x, y, avail, h, || {
        kit.text(
            text_x,
            y,
            avail,
            h,
            &plate.title,
            LABEL_PT,
            Weight::SemiBold,
            VAlign::Middle,
            label,
            1.0,
        );
    });
    if measured > avail && !d.on() {
        let fade_w = h.max(8.0).min(avail);
        kit.fade_rect(text_x + avail - fade_w, y, fade_w, h, background, false);
    }
}

/// One tile's icon and title, on top of its plate. Centred by measuring rather than by
/// a paragraph alignment `Kit` does not carry, and clipped rather than ellipsised - the
/// bar's own truncation mark (a fade) is a poor fit for a caption this short, and a
/// clipped word is still legible where an ellipsised one on a 100 px tile would not be.
fn paint_label(kit: &Kit, label: &Label, r: [f32; 4], colour: u32, imaged: bool) {
    let [x, y, tw, th] = r;
    if label.icon != 0 && tw > ICON_PX && th > ICON_PX && !imaged {
        if let Some((iw, ih, bgra)) = icons::icon_from_handle(label.icon) {
            kit.icon(
                x + (tw - ICON_PX) / 2.0,
                y + (th - ICON_PX) / 2.0 - th / 8.0,
                ICON_PX,
                &format!("overview{:x}", label.icon),
                iw,
                ih,
                &bgra,
            );
        }
    }
    if label.title.is_empty() || th <= ICON_PX {
        return;
    }
    let text_y = y + th / 2.0 + ICON_PX / 2.0 - th / 8.0;
    let text_h = (y + th - text_y).max(0.0);
    let avail = (tw - 4.0).max(0.0);
    let measured = kit.text_width(&label.title, LABEL_PT, Weight::Normal).min(avail);
    let text_x = x + ((tw - measured) / 2.0).max(2.0);
    kit.clip(x + 2.0, text_y, avail, text_h, || {
        kit.text(
            text_x,
            text_y,
            measured,
            text_h,
            &label.title,
            LABEL_PT,
            Weight::Normal,
            VAlign::Top,
            colour,
            1.0,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [f32; 4] = [10.0, 20.0, 100.0, 80.0];

    #[test]
    fn a_new_tile_is_born_at_rest_at_its_slot() {
        assert_eq!(tile_move(None, A, false, false, true), TileMove::Born);
        assert_eq!(tile_move(None, A, true, true, false), TileMove::Born);
    }

    #[test]
    fn a_shown_tile_that_moved_half_a_pixel_or_less_is_left_alone() {
        let near = [10.5, 19.5, 100.5, 80.0];
        assert_eq!(tile_move(Some(A), near, false, false, true), TileMove::Keep);
        assert_eq!(tile_move(Some(A), near, true, true, false), TileMove::Keep);
    }

    #[test]
    fn a_tile_that_moved_more_glides_unless_something_makes_it_snap() {
        let far = [10.6, 20.0, 100.0, 80.0];
        assert_eq!(tile_move(Some(A), far, false, false, true), TileMove::Glide);
        assert_eq!(tile_move(Some(A), far, true, false, true), TileMove::Snap, "camera travels");
        assert_eq!(tile_move(Some(A), far, false, true, true), TileMove::Snap, "direct picture");
        assert_eq!(tile_move(Some(A), far, false, false, false), TileMove::Snap, "motion does not animate");
    }

    /// The wallpaper fills a workspace's copy the way the desktop's "Fill" does: centred, cropped, never stretched.
    #[test]
    fn wallpaper_covers_its_view_without_stretching() {
        // A 16:9 picture in a 4:3 view loses its sides.
        assert_eq!(cover(1600.0, 900.0, 400.0, 300.0), [200.0, 0.0, 1200.0, 900.0]);
        // A 4:3 picture in a 16:9 view loses its top and bottom.
        assert_eq!(cover(1200.0, 900.0, 1600.0, 900.0), [0.0, 112.5, 1200.0, 675.0]);
        // A degenerate view gets the whole picture rather than a division by zero.
        assert_eq!(cover(10.0, 10.0, 0.0, 5.0), [0.0, 0.0, 10.0, 10.0]);
    }

    /// The two hairlines this file draws are the ladder's, and the row's is the same
    /// number a configurator card stands on - met from the other side, which is the
    /// whole claim that there is one ladder and not two. The transcribed defaults are
    /// asserted to still be the palette's own, because that equality is what lets a
    /// picture drawn before config lands be the right picture.
    ///
    /// Stored **raw** since ticket `look/22`'s port off GDI - unlike before, when these
    /// were kept pre-transposed for a `COLORREF` and this test unwound that with
    /// [`overlay::bgr`] before comparing.
    #[test]
    fn both_hairlines_are_the_ladder_and_the_row_is_a_card_surface() {
        let p = Palette::default();
        assert_eq!(DEFAULT_BACKDROP, p.background);
        assert_eq!(DEFAULT_LABEL, p.foreground);
        assert_eq!(
            ROW_LINE.load(Ordering::Relaxed),
            p.surface(),
            "the row hairline is the card surface tone"
        );
        assert_eq!(TILE_LINE.load(Ordering::Relaxed), p.stroke());
    }
}
