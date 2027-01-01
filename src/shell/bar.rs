//! The top bar in pixels: **one application bar per monitor, along the top edge**, and
//! a clock on it.
//!
//! This file draws nothing the model decides and asks the model nothing. It is the
//! surface and its input; what stands on the surface is ticket 29's.
//!
//! **Unified-shell ticket 23:** the drawing is the one widget painter's, in its preset look
//! ([`crate::shell::widgets::preset`]), and the reservation is [`crate::shell::appbars`]' like
//! every other edge's - what the facts below say of `SHAppBarMessage`, its callback and the
//! fullscreen stacking is true of that file now. What stays here is the config's resolved look,
//! the monitors' surfaces, the mouse, the drag target and the pump's landings.
//!
//! Five facts carry the file:
//!
//! * **The space is taken through the shell's own door**, `SHAppBarMessage`. The core
//!   needs no edit for it: `rcWork` is already the viewport's usable extent and a work
//!   area change is already a full resync, so an honest registration moves the geometry
//!   through the same channel the taskbar uses. Subtracting the bar's height inside the
//!   model (komorebi-bar's path) is not weaker - it would subtract the same strip twice.
//! * **The registration is registered *with a callback***, which is the whole difference
//!   between this and zebar's stale reservations: `uCallbackMessage` is what delivers
//!   `ABN_FULLSCREENAPP` and `ABN_POSCHANGED`, and a bar that hears neither is a bar
//!   that covers a game and never re-docks when the taskbar moves.
//! * **A fullscreen application drops the bar to the bottom of the z-order and keeps its
//!   space.** Releasing it would mean `ABM_REMOVE`/`ABM_NEW`, and every one of those is
//!   a `WM_SETTINGCHANGE`, a full resync, and a re-lay of the whole strip. A fullscreen
//!   game must not cause a re-lay.
//! * **`ABM_REMOVE` hangs on every exit path.** A registration the shell still believes
//!   in is a new kind of litter, and the rescue scan will not pick it up: rescue is about
//!   windows. The one path we cannot cover is the process being killed, and there Explorer
//!   drops the registration itself when the `HWND` goes.
//! * **The bar is composed, not painted** (ticket 19). The window is `WS_EX_NOREDIRECTIONBITMAP`,
//!   exactly like the curtain and the focus ring, and carries a swap chain of its own -
//!   but it is *this* file's window and appbar registration, not the curtain's: only the
//!   one Direct2D device context there is may draw, and that context lives on the
//!   curtain's render thread (`crate::shell::curtain`), so opening or resizing the
//!   surface and painting it are both commands sent there ([`crate::shell::curtain::bar_sync`],
//!   [`crate::shell::curtain::bar_paint`]) rather than calls made here. What stays here is
//!   everything Win32 hands to *this* window's own thread: the appbar protocol and its
//!   callback, and the mouse. The point size is derived from the bar's height and the
//!   clock format is the OS's own - neither is a knob.
//!
//! One thing on this surface does **not** come from the model, and that is the whole of
//! the exception: the **deafness glyph** (ticket 39). Hearing is one fact per program
//! rather than per monitor, it is measured on this very thread, and the model neither
//! records it nor may react to it - "elevated" must never read as "resisting"
//! (CONTEXT.md, *Deafness*). So it travels beside the snapshot rather than in it,
//! [`BarSnapshot`] stays what ticket 29 made it, and the glyph lights on **every** bar
//! at once because a signal on one monitor would read as a property of that monitor.
//! The bar is an amplifier here and never the floor: with `[bar] enabled = false` the
//! tray still says it.
//!
//! **Ticket `look/20`** adds the width ladder, hover, and the bar's own motion. Three
//! more facts, load-bearing the same way:
//!
//! * **The bar now has a frame cycle of its own**, on the curtain's render thread and no
//!   other (`spec.md` §8) - [`step`] and [`animating`] are this file's half of the same
//!   contract the old configurator's `step`/`animating` (deleted by `configurator-port/03`) were the other
//!   half of, so a spring here is stepped and painted by the one clock every surface
//!   shares, never by a timer of this file's own.
//! * **A pill's identity across two snapshots is its label**, because nothing else is
//!   one: the model hands over a fold, not a diff, so this file is where "the same
//!   workspace, narrower" and "a different workspace" are told apart, by the one field
//!   that names a workspace to a person.
//! * **The hover target is exactly what [`hit`] already answers a click with.** Lighting
//!   anything else would be a second opinion about what the pointer is over.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, MA_NOACTIVATE, WM_LBUTTONUP, WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP,
};

use crate::model::bar::{BarSnapshot, PanelAnchor};
use crate::model::bar_style::{self as bs, BarStyle, Colours};
use crate::model::bar_widgets::{self as bw, Button, Kind as WKind, Widget};
use crate::model::config::{mix, Config, Palette, ShelfButton};
use crate::model::events::{
    BarSpot, ContentDragEvent, DomainEvent, LoadItem, OverlayEvent, OverlaySurface, PointerPhase, ZoneSpot,
};
use crate::model::ids::MonitorId;
use crate::shell::monitors::MonitorInfo;
use crate::shell::overlay;
use crate::shell::widgets::preset::{self, hover_of, set_hover, Spot, ZONE_AT};

/// Not a Cargo feature grown for one integer: `WM_MOUSELEAVE` lives in `usermsg.h`, not in
/// any header `windows-rs` binds, and the constant is public. The old configurator
/// carried the same line for the same reason and predates this file.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// What the config said. Read on the pump thread and by the window procedure, which is
/// the same thread - the atomics are for `static`, not for a race.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// The top edge's thickness in whole logical pixels, as `cfg` has it. **Zero is not how the bar is
/// turned off**: a bar of zero height stays a registered application bar, unlike the ring and the
/// tab strip.
fn top_thickness(cfg: &Config) -> u32 {
    cfg.worn().top_thickness()
}
/// [`top_thickness`] as windows are kept out of it: none when the edge hides itself.
fn top_reserved(cfg: &Config) -> u32 {
    let shell = cfg.worn();
    if shell.edge(crate::model::shell_config::Side::Top).hides() { 0 } else { shell.top_thickness() }
}
/// The thickness of a top edge that hides itself, logical px; 0: it stays, where the shell answered.
static HIDDEN: AtomicU32 = AtomicU32::new(0);
/// Every colour below is kept in the order a person writes it, `0x00RRGGBB` - the new
/// renderer's own order (`crate::shell::paint::Kit`), and there is no Win32 brush left on
/// this surface to keep a second, transposed copy for (ticket 19).
pub(crate) static BACKGROUND: Atom = Atom::new(0x10_0E_0C, 0);
pub(crate) static FOREGROUND: Atom = Atom::new(0xC0_C0_C0, 1);
/// **This is what is active right now** (CONTEXT.md, *Palette*) - here, the accent stripe
/// under the active pill and the sunken floating-layer indicator. One accent, and the
/// ring on screen wears the same one.
pub(crate) static ACCENT: Atom = Atom::new(0xE0_A0_20, 2);
/// **Present, but not active** (ticket 14): the raised state of the floating layer's
/// indicator. It is a fill and a state, never ink and never a line - `muted` no longer
/// participates in ink at all (ticket 19, §7).
pub(crate) static MUTED: Atom = Atom::new(0x70_80_90, 3);
/// **Everything the bar says that is not where the user is** - an inactive label, its
/// dots and its frame. A tone, derived from `foreground` a quarter of the way back into
/// `background`, not a role (ticket 14). Derived even in the default, out of the two
/// defaults above: a channel-wise mix does not care which two literals it is handed, so
/// there is no third literal to keep in step.
pub(crate) static QUIET: Atom = Atom::new(mix(0xC0_C0_C0, 0x10_0E_0C, 0.25), 4);
/// **A state the user did not ask for**, which today means deafness and nothing else
/// (CONTEXT.md, *Palette*). The bar is its first and only consumer of pixels.
pub(crate) static ALARM: Atom = Atom::new(0xE0_48_48, 5);
/// **A hairline** (ticket 14, 0.10): the plank's bottom edge, so the bar does not
/// dissolve into a dark window beneath it. The same tone that outlines a card and draws
/// the overview's hairline - the third instance of one line, not a new entity.
pub(crate) static STROKE: Atom = Atom::new(mix(0x10_0E_0C, 0xC0_C0_C0, 0.10), 6);
/// **What a pill stands on** (ticket 14, 0.05), like the configurator's cards. Every
/// pill wears it, active or not - an empty or inactive workspace differs in nothing but
/// its columns (ticket 19, §7).
pub(crate) static SURFACE: Atom = Atom::new(mix(0x10_0E_0C, 0xC0_C0_C0, 0.05), 7);

/// **One colour atom**: the live value, or - on the thread that is drawing the configurator's mock -
/// the draft's ([`with_draft`]). A reader cannot tell which; nothing live is ever swapped out.
pub(crate) struct Atom(AtomicU32, usize);

impl Atom {
    const fn new(v: u32, slot: usize) -> Atom {
        Atom(AtomicU32::new(v), slot)
    }

    pub(crate) fn load(&self) -> u32 {
        DRAFT.with(|d| d.borrow().as_ref().map(|d| d.atoms[self.1])).unwrap_or_else(|| self.0.load(Ordering::Relaxed))
    }

    fn store(&self, v: u32) {
        self.0.store(v, Ordering::Relaxed);
    }
}

/// What the mock draws from: the draft's own look, palette, colours and snapshot, in the order of the atoms.
struct Draft {
    skin: crate::model::skin::Skin,
    look: Look,
    palette: Palette,
    atoms: [u32; 8],
    sample: BarSnapshot,
}

thread_local! {
    /// Set only while [`with_draft`] runs, on the render thread that paints the mock.
    static DRAFT: std::cell::RefCell<Option<Draft>> = const { std::cell::RefCell::new(None) };
}

/// The skin of the draft being drawn on this thread, if one is.
pub(crate) fn draft_skin() -> Option<crate::model::skin::Skin> {
    DRAFT.with(|d| d.borrow().as_ref().map(|d| d.skin))
}

/// Whether the program can hear the keyboard, as the pump last measured it. Not in the
/// snapshot and not in the model: see the note at the head of this file.
pub(crate) static DEAF: AtomicBool = AtomicBool::new(false);

/// One monitor's bar. Touched only from the pump thread, and the lock is never held
/// across a Win32 call - `ABM_SETPOS` pumps, so a lock held across it could be re-entered.
struct Bar {
    monitor: MonitorId,
    /// The monitor's catcher: the bar has no window of its own, it stands on the catcher and is
    /// drawn into its picture. Its registration is [`crate::shell::appbars`]'.
    hwnd: isize,
    /// The monitor's corner on the screen; the band's own is where the shell answered.
    corner: (i32, i32),
    width: i32,
    /// This monitor's effective DPI, as last placed - the scale the two DIP constants
    /// the shell's own metrics do not derive (the pill's radius, the accent stripe) are
    /// converted by. Everything else on the bar is derived from the edge's thickness in device
    /// pixels already, and inherits the scale for free.
    dpi: u32,
    /// What a widget's `monitors` names this monitor by (ADR 0008).
    key: String,
    device: String,
    primary: bool,
}


static BARS: Mutex<Vec<Bar>> = Mutex::new(Vec::new());
/// **What the model last said each monitor's bar contains**, one entry per monitor. The
/// bar asks the model nothing: this is written by [`show`] when a snapshot arrives and
/// read by [`paint`], and the two can never disagree because there is no second source.
static SNAPSHOTS: Mutex<Vec<BarSnapshot>> = Mutex::new(Vec::new());
/// Button releases and wheel turns waiting for the pump, in window coordinates.
static CLICKS: Mutex<Vec<(MonitorId, i32, i32, Button)>> = Mutex::new(Vec::new());

/// **What the bar looks like and holds** (ADR 0008): the style tokens, the colours resolved
/// against the palette and the wallpaper's accent, and the widget list. Written by
/// [`configure`], read by every frame; `None` before the first configure is the default look.
#[derive(Clone)]
pub(crate) struct Look {
    pub style: BarStyle,
    pub colours: Colours,
    pub widgets: Vec<Widget>,
}

static LOOK: Mutex<Option<Look>> = Mutex::new(None);
/// The accent of the palette made from the desktop picture, for `accent = "wallpaper"`.
static WALLPAPER_ACCENT: Mutex<Option<u32>> = Mutex::new(None);

pub(crate) fn wallpaper_accent() -> Option<u32> {
    *lock(&WALLPAPER_ACCENT)
}

/// The palette in force, for a widget's own colour tokens that say "palette".
pub(crate) fn palette_now() -> Palette {
    if let Some(p) = DRAFT.with(|d| d.borrow().as_ref().map(|d| d.palette.clone())) {
        return p;
    }
    lock(&CONFIG).as_ref().map(|c| c.palette.clone()).unwrap_or_default()
}

pub(crate) fn look() -> Look {
    if let Some(l) = DRAFT.with(|d| d.borrow().as_ref().map(|d| d.look.clone())) {
        return l;
    }
    lock(&LOOK).clone().unwrap_or_else(|| {
        let style = BarStyle::default();
        Look { colours: style.colours(&Palette::default(), None), style, widgets: bw::default_widgets(ShelfButton::Right) }
    })
}

/// What the bar's OLE drop target heard of a carried load, waiting for the pump.
static DRAGS: Mutex<Vec<ContentDragEvent>> = Mutex::new(Vec::new());
/// **Whether [`sync`] has run.** Nothing may be re-docked before the first one: at
/// startup [`configure`] runs inside `config_io::apply`, before a monitor has been read,
/// and the registration about to happen is already the size the user asked for.
///
/// Its own flag and not the doorbell's address, which it used to share: the doorbell is
/// one fact for the whole program now ([`overlay::note_main_thread`]) and is taken by
/// whichever surface starts first, which is not this one.
static SYNCED: AtomicBool = AtomicBool::new(false);

// -------------------------------------------------------------------------------------
// What the shell calls
// -------------------------------------------------------------------------------------

/// **Overview's rectangle**, `(x, y, w, h)`: the monitor's bounds under the bar, the
/// taskbar's strip included. `scale` is device pixels per logical pixel. The overview
/// window and the curtain's overview episode both call this, so the hand-over has no seam;
/// the model's `overview_area` is the same rectangle before its margin.
pub fn below(bounds: (i32, i32, i32, i32), scale: f64) -> (i32, i32, i32, i32) {
    let bar = if ENABLED.load(Ordering::Relaxed) {
        ((lock(&CONFIG).as_ref().map_or(32, top_reserved) as f64 * scale).round() as i32).clamp(0, bounds.3 / 4)
    } else {
        0
    };
    (bounds.0, bounds.1 + bar, bounds.2, bounds.3 - bar)
}

/// The config, applied. One line in [`crate::shell::config_io::apply`], which runs before
/// the first topology - so the first registration is already the size the user asked for.
pub fn configure(cfg: &Config) {
    use crate::model::shell_config::{EdgeState, Side, SIDES};
    // Every layout reads the resolved settings: the top edge is the bar.
    let shell = cfg.worn();
    let top = shell.edge(Side::Top);
    let enabled = top.state.is_on();
    let height = top_reserved(cfg);
    // The Bar layout's edges are drawn in the monitor's window pair, which exists while any of
    // them is on; whether it does is the frame's to keep, told here before any `sync` asks.
    crate::shell::frame::set_hosting(SIDES.iter().any(|s| shell.edge(*s).state.is_on()));
    let g = cfg.margin;
    crate::shell::frame::set_hiding(shell.edges.iter().any(|e| e.hides()), [g.left, g.right, g.top, g.bottom].iter().all(|m| *m <= 0.0));
    // The two keys that are a **reservation** rather than a picture, and whether either
    // of them actually moved (ticket 41).
    let was_h = lock(&CONFIG).as_ref().map_or(32, top_reserved);
    HIDDEN.store(if top.hides() { top_thickness(cfg) } else { 0 }, Ordering::Relaxed);
    let was_on = ENABLED.swap(enabled, Ordering::Relaxed);
    let reserved = was_on != enabled || was_h != height;
    let colours = apply_tokens(cfg);
    *lock(&CONFIG) = Some(cfg.clone());
    // The bar is the top edge's widgets.
    let widgets: Vec<_> = if top.state == EdgeState::Band { top.widgets.clone() } else { Vec::new() };
    *lock(&LOOK) = Some(Look { style: cfg.frame.skin.dress(&cfg.bar_style), colours, widgets: widgets.clone() });
    // The readings these widgets show are gathered while they are on the bar, and only then.
    crate::shell::bar_data::want(data_groups(&widgets));
    let a = &cfg.animations;
    crate::shell::bar_panel::set_config_facts(a.strip.enabled && a.workspace.enabled && a.overview.enabled, cfg.bar_preset, cfg.frame.skin);

    // **Live application** (ticket 41), and nothing at all before the first [`sync`].
    if !SYNCED.load(Ordering::Relaxed) {
        return;
    }
    // The switch and the height are a reservation, so applying them is **re-docking** and
    // nothing else: the work area then moves through the very channel the taskbar's does,
    // Explorer broadcasts its own `WM_SETTINGCHANGE`, and that is already a resync in this
    // program. Nothing here says a word to the model.
    if reserved {
        sync(&crate::shell::monitors::enumerate());
    }
    // A live palette edit repaints every bar - through the curtain's render thread, the
    // one place that may call the one Direct2D device context there is (ticket 19).
    for monitor in monitors() {
        crate::shell::curtain::bar_paint(monitor);
    }
}

/// **Run `f` drawing from a draft** (the configurator's monitor mock): `cfg`'s style, palette and colours,
/// `shell`'s top band and `sample` as the monitor's snapshot, handed to this thread's painters alone. The
/// live look, config, colour atoms and snapshots are never touched, so a [`configure`] or a wallpaper
/// accent that lands meanwhile is never lost.
pub(crate) fn with_draft<R>(cfg: &Config, shell: &crate::model::shell_config::ShellSettings, sample: BarSnapshot, f: impl FnOnce() -> R) -> R {
    use crate::model::shell_config::{EdgeState, Side};
    let t = tokens(cfg);
    let top = shell.edge(Side::Top);
    let widgets = if top.state == EdgeState::Band { top.widgets.clone() } else { Vec::new() };
    let atoms = [t.background, t.foreground, t.accent, t.muted, t.quiet, t.alarm, t.stroke, t.surface];
    let look = Look { style: cfg.frame.skin.dress(&cfg.bar_style), colours: t.colours(), widgets };
    DRAFT.with(|d| *d.borrow_mut() = Some(Draft { skin: cfg.frame.skin, look, palette: cfg.palette.clone(), atoms, sample }));
    let out = f();
    DRAFT.with(|d| *d.borrow_mut() = None);
    out
}

/// The shell's tokens as they are now: on Stickers' night page the paper is dark and the ink light.
fn tokens(cfg: &Config) -> crate::model::shell_palette::Tokens {
    let t = crate::model::shell_palette::resolve(cfg, *lock(&WALLPAPER_ACCENT));
    if cfg.frame.skin != crate::model::skin::Skin::Stickers {
        return t;
    }
    let c = crate::shell::frame::look::colours_now(cfg.frame.skin);
    crate::model::shell_palette::Tokens {
        background: c.ground,
        foreground: c.ink,
        accent: c.accent,
        on_accent: c.on,
        quiet: c.dim,
        surface: mix(c.ground, c.ink, 0.08),
        stroke: mix(c.ground, c.ink, 0.16),
        muted: mix(c.ground, c.ink, 0.28),
        ..t
    }
}

/// The page was turned to night or back: the tokens again, and a frame.
pub fn turn_page() {
    let Some(cfg) = lock(&CONFIG).clone() else { return };
    let colours = apply_tokens(&cfg);
    if let Some(l) = lock(&LOOK).as_mut() {
        l.colours = colours;
    }
    // The strips over tabbed columns are pages of the same book.
    crate::shell::curtain::strip_paint();
    crate::shell::frame::repaint_all();
}

/// The config the look was last resolved from, so a new wallpaper accent can resolve it again.
static CONFIG: Mutex<Option<Config>> = Mutex::new(None);

/// **The style's tokens, resolved once** (ADR 0008, ADR 0011): the one palette resolution
/// ([`crate::model::shell_palette::resolve`]) stored under the tokens' own names. Returns the
/// painters' colour roles.
fn apply_tokens(cfg: &Config) -> Colours {
    let t = tokens(cfg);
    for (atom, token) in [
        (&BACKGROUND, t.background),
        (&FOREGROUND, t.foreground),
        (&ACCENT, t.accent),
        (&MUTED, t.muted),
        (&QUIET, t.quiet),
        (&ALARM, t.alarm),
        (&STROKE, t.stroke),
        (&SURFACE, t.surface),
    ] {
        atom.store(token);
    }
    t.colours()
}

/// **The desktop picture's accent** (ADR 0008, decision 9): made by the pump from the same
/// picture the configurator's "From wallpaper" reads, and worn only by a style whose accent
/// token says `wallpaper`.
pub fn set_wallpaper_accent(accent: Option<u32>) {
    if std::mem::replace(&mut *lock(&WALLPAPER_ACCENT), accent) == accent {
        return;
    }
    let Some(mut l) = lock(&LOOK).clone() else { return };
    let Some(cfg) = lock(&CONFIG).clone() else { return };
    if l.style.accent != bs::Tint::Wallpaper {
        return;
    }
    l.colours = apply_tokens(&cfg);
    *lock(&LOOK) = Some(l);
    repaint_all();
}

/// Whether the look asks for the wallpaper's accent - the pump reads the picture only then.
pub fn wants_wallpaper_accent() -> bool {
    lock(&LOOK).as_ref().is_some_and(|l| l.style.accent == bs::Tint::Wallpaper)
}

/// Every bar, repainted - a reading changed, a panel opened under a button.
pub fn repaint_all() {
    for monitor in monitors() {
        crate::shell::curtain::bar_paint(monitor);
    }
}

/// Whether the bands look different with `b` than with `a`.
pub(crate) fn draws_apart(a: &crate::shell::bar_data::Data, b: &crate::shell::bar_data::Data) -> bool {
    let Some(cfg) = lock(&CONFIG).clone() else { return true };
    let shell = cfg.worn();
    let edges = crate::model::shell_config::SIDES.into_iter().map(|s| shell.edge(s)).filter(|e| e.state.is_on());
    let kinds: Vec<WKind> = edges.flat_map(|e| &e.widgets).filter(|w| w.enabled).map(|w| w.kind).collect();
    crate::shell::bar_data::drawn(a, kinds.iter().copied()) != crate::shell::bar_data::drawn(b, kinds.iter().copied())
}

/// The groups of readings a widget list shows.
pub(crate) fn data_groups(widgets: &[Widget]) -> u32 {
    use crate::shell::bar_data::Group as G;
    widgets
        .iter()
        .filter(|w| w.enabled)
        .map(|w| match w.kind {
            WKind::Media => G::Media as u32,
            WKind::Sysmon => G::System as u32,
            WKind::Keyboard => G::Keyboard as u32,
            WKind::QuickSettings => G::Audio as u32 | G::Radios as u32 | G::System as u32,
            // Wi-Fi, Bluetooth and the battery.
            WKind::Status => G::Radios as u32 | G::System as u32,
            WKind::Tasks if w.on_off("sound") || w.option("on-wheel") == "volume" || w.option("on-right") == "mute" => G::Voices as u32,
            _ => 0,
        })
        .fold(0, |a, b| a | b)
}

/// The style and widgets of the look, for the panel window.
pub fn style_now() -> (BarStyle, Colours) {
    let l = look();
    (l.style, l.colours)
}

/// The widget at `index` in the config's list.
pub(crate) fn widget(index: usize) -> Option<Widget> {
    look().widgets.get(index).cloned()
}

/// **The deafness glyph's switch, and the whole of its path to the pixels** (ticket 39).
/// Called from the tray, which is the floor: this file is the amplifier, and an
/// amplifier is told rather than asked.
///
/// Every bar is repainted, because hearing is one fact per program.
pub fn set_deaf(deaf: bool) {
    if DEAF.swap(deaf, Ordering::Relaxed) == deaf {
        return;
    }
    for monitor in monitors() {
        crate::shell::curtain::bar_paint(monitor);
    }
}

/// **One monitor's snapshot, arrived.** The whole of the model's say over what stands on
/// the bar: workspace pills, their labels and the columns in them. Nothing is merged with
/// what was there - a snapshot is the whole picture, exactly as an overlay hint list is.
pub fn show(snapshot: BarSnapshot) {
    crate::shell::frame::show(&snapshot);
    let monitor = snapshot.monitor;
    {
        let mut snaps = lock(&SNAPSHOTS);
        match snaps.iter_mut().find(|s| s.monitor == monitor) {
            Some(slot) => *slot = snapshot,
            None => snaps.push(snapshot),
        }
    }
    if lock(&BARS).iter().any(|b| b.monitor == monitor) {
        crate::shell::curtain::bar_paint(monitor);
    }
}

/// The layout was switched live: bars that stand the wrong way for it are made again.
pub fn reconcile() {
    if SYNCED.load(Ordering::Relaxed) {
        sync(&crate::shell::monitors::enumerate());
    }
}

/// Whether any bar is on screen (hosted or not): the clock then wakes the render thread.
pub(crate) fn visible() -> bool {
    !lock(&BARS).is_empty()
}

/// **Make or drop one bar per monitor**: the surface the top edge is drawn on and takes the
/// mouse by. Its reservation is [`crate::shell::appbars`]', asked for right after this.
pub fn sync(monitors: &[MonitorInfo]) {
    // The one call every run of the program makes before a bar window can exist, so it
    // is where the doorbell's address is taken and where [`configure`] starts applying
    // a reservation live.
    overlay::note_main_thread();
    SYNCED.store(true, Ordering::Relaxed);
    // No bar of its own: the top edge is off.
    if !ENABLED.load(Ordering::Relaxed) {
        drop_bars();
        crate::shell::frame::sync(monitors);
        return;
    }
    // The Bar layout stands on the monitor's window pair, which must exist before the bar is
    // placed.
    crate::shell::frame::sync(monitors);
    // A monitor that is gone takes its bar with it.
    let orphans: Vec<(MonitorId, isize)> = {
        let mut bars = lock(&BARS);
        let stale = |b: &Bar| !monitors.iter().any(|m| m.id == b.monitor);
        let gone: Vec<(MonitorId, isize)> = bars.iter().filter(|b| stale(b)).map(|b| (b.monitor, b.hwnd)).collect();
        bars.retain(|b| !stale(b));
        gone
    };
    for (monitor, h) in orphans {
        // A panel hanging from a bar that is gone goes with it.
        if crate::shell::frame::widget_open_from(monitor).is_some() {
            crate::shell::bar_panel::close();
        }
        preset::forget_region(monitor);
        crate::shell::bar_drop::revoke(hwnd(h));
    }
    for m in monitors {
        place(m);
    }
}

/// **The minute wake, felt here** (`spec.md` §8, ticket `look/20`): called once per pass
/// of the curtain's render thread rather than off the pump's own 1 s rescan, because that
/// thread now computes its own wait as a deadline at the next minute boundary while a bar
/// is visible - the wake that fact promised has to land on the clock it was promised for.
/// `crossed` is the shell's one minute tick ([`crate::model::beat::Minute`]), detected once
/// per pass by the curtain; a no-op otherwise.
pub fn tick(crossed: bool) {
    if !crossed {
        return;
    }
    preset::tick_clock();
    // Stickers turns its page by the clock.
    if crate::shell::bar_panel::skin() == crate::model::skin::Skin::Stickers && BACKGROUND.load() != crate::shell::dress::now().c.ground {
        turn_page();
    }
    for monitor in monitors() {
        crate::shell::curtain::bar_paint(monitor);
    }
}

/// Every monitor with a bar right now, for the four call sites above that repaint all
/// of them. Collected rather than iterated live: the paint command travels to a
/// different thread, and holding [`BARS`] across that send is not a lock discipline
/// this file wants to start.
fn monitors() -> Vec<MonitorId> {
    lock(&BARS).iter().map(|b| b.monitor).collect()
}

/// **Everything the bar's mouse has to say since the last call, as landings.** One left
/// click, one command: the bar is a navigation surface rather than a readout, and what
/// crosses the seam is the typed landing every other pointing surface speaks - three
/// names, never pixels.
///
/// The model is asked, not told. This file resolves the click against the rectangles it
/// last *drew* and hands over `(monitor, workspace, window)`; whether that workspace can
/// be switched to, whether that window still exists and what focusing it means are all
/// answered on the far side.
pub fn pump(at_ms: u64) -> Vec<DomainEvent> {
    preset::apply_regions();
    let mut out: Vec<DomainEvent> = std::mem::take(&mut *lock(&DRAGS))
        .into_iter()
        .map(|event| DomainEvent::ContentDrag { event, at_ms })
        .collect();
    for (monitor, action) in std::mem::take(&mut *lock(&ACTS)) {
        out.push(DomainEvent::Overlay {
            event: OverlayEvent { surface: OverlaySurface::Bar { monitor, spot: BarSpot::Act(action) }, phase: PointerPhase::Up, at: (0.0, 0.0) },
            at_ms,
        });
    }
    for (monitor, x, y, button) in drain() {
        // A tray icon's press goes to its program as Explorer would send it, bound or not.
        let found = crate::shell::frame::under_at(monitor, x as f32, y as f32);
        if let Some(Spot::Tray { key, .. }) = found.part {
            let b = match button {
                Button::Left => Some(crate::shell::frame::Button::Left),
                Button::Right => Some(crate::shell::frame::Button::Right),
                Button::Middle => Some(crate::shell::frame::Button::Middle),
                _ => None,
            };
            if let Some(b) = b {
                crate::shell::frame::tray_click(monitor, key, Some(crate::model::shell_config::Side::Top), b);
                continue;
            }
        }
        // **A binding wins** (ADR 0008): the widget under the pointer was given an action for
        // this button, and it crosses the seam as one, through the door a chord uses.
        // (A zone's "+N" pill is named by a hidden widget but has no bindings of its own.)
        let index = found.slot.as_ref().filter(|s| s.more.is_empty()).map(|s| s.index);
        if let Some(action) = index.and_then(widget).and_then(|w| w.action(button)) {
            let step = crate::shell::frame::state().settings.step;
            if crate::shell::levels::run(action, step) {
                continue;
            }
            out.push(DomainEvent::Overlay {
                event: OverlayEvent {
                    surface: OverlaySurface::Bar { monitor, spot: BarSpot::Act(action) },
                    phase: PointerPhase::Up,
                    at: (x as f64, y as f64),
                },
                at_ms,
            });
            continue;
        }
        // Unbound, only the left button has a meaning of its own.
        if button != Button::Left {
            if button == Button::Right {
                // As on any other edge: its zone's binding, else a menu.
                crate::shell::frame::edge_input(monitor, x as f32, y as f32, bw::Button::Right);
            }
            continue;
        }
        // The part under the pointer, else the widget behind it.
        let Some(spot) = found.part.or(found.slot.as_ref().map(|s| Spot::Widget { at: RECT::default(), index: s.index })) else {
            continue;
        };
        let spot = match spot {
            // A widget's own behaviour: its panel, or a custom button's command - the shell's
            // own business, nothing the model is told.
            Spot::Widget { .. } | Spot::Curtain { .. } => {
                if let Some(slot) = &found.slot {
                    own_click(monitor, slot, x as f32, y as f32);
                }
                continue;
            }
            // A pill's label names the workspace and nothing in it - the one way to
            // reach an empty workspace with the mouse.
            Spot::Workspace { ws, .. } => BarSpot::Land {
                workspace: ws,
                window: None,
            },
            // A column icon and a float icon are the same command with a different
            // name in it: switch to that workspace and focus that window, in one action.
            Spot::Column { ws, window, .. } | Spot::Float { ws, window, .. } => BarSpot::Land {
                workspace: ws,
                window: Some(window),
            },
            Spot::Indicator { .. } => BarSpot::Layer,
            // A readout, not a handle. Clicking deafness could only propose a remedy,
            // and the one remedy there is - running with administrator rights - is
            // never proposed on account of deafness (CONTEXT.md, *Deafness*).
            Spot::Shelf { .. } => BarSpot::Shelf,
            Spot::Deaf { .. } | Spot::Zone { .. } | Spot::Tray { .. } | Spot::More { .. } | Spot::Task { .. } | Spot::TasksMore { .. } => continue,
        };
        crate::shell::bar_panel::close();
        out.push(DomainEvent::Overlay {
            event: OverlayEvent {
                surface: OverlaySurface::Bar { monitor, spot },
                // The bar catches `WM_LBUTTONUP` and nothing else: it has no gesture,
                // and a press with no release on it is not a thing it can report.
                phase: PointerPhase::Up,
                at: (x as f64, y as f64),
            },
            at_ms,
        });
    }
    out
}

/// **The load's visit to a bar, from its OLE drop target** ([`crate::shell::bar_drop`]).
/// Queued like a click and for the same reason: the callback may not reach the model.
fn push_drag(event: ContentDragEvent) {
    let mut q = lock(&DRAGS);
    // Only the latest position carries anything, as for the mouse hook's moves.
    let over = matches!(event, ContentDragEvent::Over { .. });
    match q.last_mut() {
        Some(last @ ContentDragEvent::Over { .. }) if over => *last = event,
        _ => q.push(event),
    }
    drop(q);
    overlay::wake();
}

pub(crate) fn drag_enter(hwnd: HWND, shelvable: bool) {
    if let Some(monitor) = monitor_of(hwnd) {
        push_drag(ContentDragEvent::Enter { monitor, shelvable });
    }
}

/// `x`, `y`: screen pixels, as OLE gives them.
/// Returns whether the load is over the *Shelf* zone, the one place the bar takes a drop.
pub(crate) fn drag_over(hwnd: HWND, x: i32, y: i32) -> bool {
    let Some(monitor) = monitor_of(hwnd) else {
        return false;
    };
    let mut pt = POINT { x, y };
    let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
    let spot = match crate::shell::frame::under_at(monitor, pt.x as f32, pt.y as f32).part {
        Some(Spot::Zone { spot, .. }) => Some(spot),
        _ => None,
    };
    push_drag(ContentDragEvent::Over { monitor, spot });
    // The shelf's drawer takes a drop too, as its window did.
    spot == Some(ZoneSpot::Shelf) || (crate::shell::frame::shelf_ui::is_open() && crate::shell::frame::over_shelf(x, y))
}

/// The load entered overview's window on `monitor`.
pub(crate) fn drag_witness(monitor: MonitorId) {
    push_drag(ContentDragEvent::Witness { monitor });
}

pub(crate) fn drag_leave(hwnd: HWND) {
    if let Some(monitor) = monitor_of(hwnd) {
        push_drag(ContentDragEvent::Leave { monitor });
    }
}

pub(crate) fn drag_drop(hwnd: HWND, items: Vec<LoadItem>) {
    if let Some(monitor) = monitor_of(hwnd) {
        drag_drop_on(monitor, items);
    }
}

/// A drop on the shelf panel of `monitor`: the same drop as on the *Shelf* zone.
pub(crate) fn drag_drop_on(monitor: MonitorId, items: Vec<LoadItem>) {
    push_drag(ContentDragEvent::Drop { monitor, items });
}

/// A left click on a widget with a behaviour of its own: its panel opens or closes under
/// it, a custom button starts its command.
fn own_click(monitor: MonitorId, slot: &crate::model::shell_slots::Slot, x: f32, y: f32) {
    if !slot.more.is_empty() {
        return crate::shell::frame::open_overflow(monitor, slot);
    }
    if let Some(panel) = crate::model::shell_pointer::panel_under(slot, x, y) {
        // The drawer comes out of the widget's edge, placed by its zone and span (the monitor's pixels).
        crate::shell::bar_panel::toggle(monitor, slot.index, panel, slot.side, slot.zone, (slot.at.l, slot.at.r), "");
    } else {
        // What the same widget does on any other edge: a custom button's command, the launcher, the dashboard.
        crate::shell::bar_panel::close();
        crate::shell::frame::edge_input(monitor, x, y, bw::Button::Left);
    }
}

/// Actions a panel asked for, waiting for the pump like a bound click.
static ACTS: Mutex<Vec<(MonitorId, crate::model::actions::Action)>> = Mutex::new(Vec::new());

/// An action from a panel (overview), crossing the seam as the bar's own `Act`.
pub(crate) fn push_act(monitor: MonitorId, action: crate::model::actions::Action) {
    lock(&ACTS).push((monitor, action));
    overlay::wake();
}

/// Whether a screen point is on any bar: a press there is the bar's own click.
pub(crate) fn over_bar(x: i32, y: i32) -> bool {
    lock(&BARS).iter().any(|b| band(b.monitor).is_some_and(|at| (at.left..at.right).contains(&x) && (at.top..at.bottom).contains(&y)))
}

/// Lines for the log, from threads that hold no `Log`; the pump writes them.
static NOTES: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub(crate) fn note(line: String) {
    lock(&NOTES).push(line);
}

/// What the bar and its panels want logged since the last call.
pub fn take_notes() -> Vec<String> {
    std::mem::take(&mut *lock(&NOTES))
}

/// What the bar caught since the last call.
fn drain() -> Vec<(MonitorId, i32, i32, Button)> {
    std::mem::take(&mut *lock(&CLICKS))
}

/// Where the shelf panel hangs for `monitor`: the screen x of the Shelf button or zone (the
/// bar's centre when that is not on the bar), the y of the bar's bottom, and the bar's DPI.
/// `None` before the bar was ever placed there.
pub(crate) fn panel_anchor(monitor: MonitorId, from: PanelAnchor) -> Option<(i32, i32, u32)> {
    let dpi = lock(&BARS).iter().find(|b| b.monitor == monitor).map(|b| b.dpi)?;
    let bar = (lock(&BARS).iter().find(|b| b.monitor == monitor).and_then(band_of)?, dpi);
    let mine = preset::spots_of(monitor);
    let at = mine.iter().find_map(|s| match (s, from) {
        (Spot::Shelf { at }, PanelAnchor::Button) => Some(*at),
        (Spot::Zone { at, spot: ZoneSpot::Shelf, .. }, PanelAnchor::Zone) => Some(*at),
        _ => None,
    });
    let at = at.or_else(|| {
        let z = lock(&ZONE_AT);
        z.iter().find(|(m, _)| *m == monitor && from == PanelAnchor::Zone).map(|(_, r)| *r)
    });
    let x = at.map_or((bar.0.right - bar.0.left) / 2, |a| (a.left + a.right) / 2);
    Some((bar.0.left + x, bar.0.bottom, bar.1))
}

/// The shelf widget's place in the config's list: the one that lights while its drawer is out.
pub fn shelf_index() -> Option<usize> {
    look().widgets.iter().position(|w| w.kind == WKind::Shelf)
}

/// Whether a screen point is on a bar's shelf count: a press there is the count's own click,
/// not an outside press on the open panel.
pub(crate) fn over_shelf_count(x: i32, y: i32) -> bool {
    let bars = lock(&BARS);
    bars.iter().filter_map(|b| band_of(b).map(|at| (b, at))).any(|(b, bar_at)| {
        preset::spots_of(b.monitor).iter().any(|s| match s {
            Spot::Shelf { at } => {
                (bar_at.left + at.left..bar_at.left + at.right).contains(&x) && (bar_at.top + at.top..bar_at.top + at.bottom).contains(&y)
            }
            _ => false,
        })
    })
}

/// **`ABM_REMOVE`, on every exit path there is.** Returns whether anything was registered.
///
/// Four paths reach it: the exit chord and the tray's Exit item through
/// [`crate::shell::lifecycle::clean_exit`], the Windows session end and a `WM_CLOSE`
/// through the same function, and the elevated restart, which leaves by
/// `std::process::exit` without the cascade and therefore calls this itself.
///
/// The fifth - the process being killed - cannot be covered from inside it, and does not
/// need to be: Explorer drops the registration of a window that no longer exists. The
/// watchdog is no help there and is deliberately not asked, because it is another process
/// and cannot deregister a dead one's bar.
pub fn deregister() -> bool {
    drop_bars() | crate::shell::appbars::deregister()
}

/// The bars given back, whatever the layout wants now. Returns whether there was one.
fn drop_bars() -> bool {
    preset::forget_regions();
    let bars = std::mem::take(&mut *lock(&BARS));
    // Only a panel hanging from a bar goes with it: with none (the Frame), every rescan lands
    // here, and the frame's own panel must stay.
    if !bars.is_empty() {
        crate::shell::bar_panel::close();
    }
    for b in &bars {
        crate::shell::bar_drop::revoke(hwnd(b.hwnd));
    }
    !bars.is_empty()
}

// -------------------------------------------------------------------------------------
// The surface
// -------------------------------------------------------------------------------------

/// One monitor's bar, made known to the catcher it stands on. Its reservation is
/// [`crate::shell::appbars`]': the band's corner on the picture is where the shell answered.
fn place(m: &MonitorInfo) {
    let (corner, width) = ((m.bounds.left, m.bounds.top), m.bounds.right - m.bounds.left);
    let key = m.key.clone().unwrap_or_default();
    let known = lock(&BARS).iter().any(|b| b.monitor == m.id);
    let changed = if known {
        let mut bars = lock(&BARS);
        let b = bars.iter_mut().find(|b| b.monitor == m.id).unwrap();
        let moved = (b.corner, b.width, b.dpi) != (corner, width, m.dpi);
        (b.corner, b.width, b.dpi, b.key, b.device, b.primary) = (corner, width, m.dpi, key, m.device.clone(), m.primary);
        moved
    } else {
        let Some(catcher) = crate::shell::frame::catcher_of(m.id) else { return };
        crate::shell::bar_drop::register(hwnd(catcher));
        lock(&BARS).push(Bar { monitor: m.id, hwnd: catcher, corner, width, dpi: m.dpi, key, device: m.device.clone(), primary: m.primary });
        true
    };
    // The one Direct2D device context there is lives on the curtain's render thread, which
    // paints the band on the monitor's picture, never here.
    if changed {
        crate::shell::curtain::bar_paint(m.id);
    }
}

/// Where the shell put `monitor`'s top band on the screen: the `ABM_QUERYPOS` answer.
fn band(monitor: MonitorId) -> Option<RECT> {
    crate::shell::appbars::answered(monitor, crate::model::shell_config::Side::Top).map(|r| RECT { left: r.0, top: r.1, right: r.2, bottom: r.3 })
}

/// [`band`], or where one that hides itself stands when it is out: at the monitor's own corner.
fn band_of(b: &Bar) -> Option<RECT> {
    let high = (HIDDEN.load(Ordering::Relaxed) * b.dpi / 96) as i32;
    band(b.monitor).or_else(|| (high > 0).then(|| RECT { left: b.corner.0, top: b.corner.1, right: b.corner.0 + b.width, bottom: b.corner.1 + high }))
}

/// The band's corner on `monitor`'s picture: where the shell answered less the monitor's corner.
pub(crate) fn origin(monitor: MonitorId) -> (i32, i32) {
    let corner = lock(&BARS).iter().find(|b| b.monitor == monitor).map(|b| b.corner);
    match (band(monitor), corner) {
        (Some(r), Some(c)) => (r.left - c.0, r.top - c.1),
        _ => (0, 0),
    }
}

/// What a monitor's widgets filter on, as the last [`sync`] read it, for the painter.
pub(crate) fn facts_of(monitor: MonitorId) -> (String, String, bool) {
    lock(&BARS).iter().find(|b| b.monitor == monitor).map(|b| (b.key.clone(), b.device.clone(), b.primary)).unwrap_or_else(|| (String::new(), String::new(), true))
}

/// The catcher of `monitor`'s bar.
pub(crate) fn catcher(monitor: MonitorId) -> Option<isize> {
    lock(&BARS).iter().find(|b| b.monitor == monitor).map(|b| b.hwnd)
}

/// What the model last said `monitor`'s bar contains.
pub(crate) fn snapshot_of(monitor: MonitorId) -> Option<BarSnapshot> {
    if let Some(s) = DRAFT.with(|d| d.borrow().as_ref().map(|d| d.sample.clone()).filter(|s| s.monitor == monitor)) {
        return Some(s);
    }
    lock(&SNAPSHOTS).iter().find(|s| s.monitor == monitor).cloned()
}

// -------------------------------------------------------------------------------------
// The mouse
// -------------------------------------------------------------------------------------

/// The callback and the mouse. Painting is not this thread's: see the module doc.
pub(crate) unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        // The bar never takes the foreground, exactly as the overview overlay never does.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // **Left button only.** Middle and right are not recorded and not answered, so
        // they reach `DefWindowProcW` and the bar has nothing to say about them - which
        // is what "middle and right are silent" means in code rather than in a comment.
        WM_LBUTTONUP => {
            record(hwnd, l, Button::Left);
            LRESULT(0)
        }
        // **Right, middle and the wheel are recorded too** (ADR 0008), and stay silent unless
        // the widget under them was given an action for them in the config.
        WM_RBUTTONUP => {
            record(hwnd, l, Button::Right);
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            record(hwnd, l, Button::Middle);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((w.0 >> 16) & 0xFFFF) as u16 as i16;
            let mut pt = POINT { x: (l.0 & 0xFFFF) as u16 as i16 as i32, y: ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32 };
            let _ = unsafe { ScreenToClient(hwnd, &mut pt) };
            let at = LPARAM(((pt.y as u16 as isize) << 16) | (pt.x as u16 as isize));
            record(hwnd, at, if delta > 0 { Button::WheelUp } else { Button::WheelDown });
            LRESULT(0)
        }
        // **The price named in `spec.md` §8**: the bar caught no `WM_MOUSEMOVE` at all
        // before ticket `look/20`, so there was nothing hover could ever be an event on.
        // `TrackMouseEvent` is re-armed on every move because its own leave is one-shot.
        WM_MOUSEMOVE => {
            let x = (l.0 & 0xFFFF) as u16 as i16 as i32;
            let y = ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
            hover_move(hwnd, x, y);
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            hover_leave(hwnd);
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

/// One release, in window coordinates, queued for the pump. The window procedure may no
/// more reach the model than a hook's callback may, so the click waits exactly as the tab
/// strip's and the overview overlay's do - and rings the doorbell, because the pump is
/// asleep in `GetMessage` until something wakes it.
fn record(hwnd: HWND, l: LPARAM, button: Button) {
    let x = (l.0 & 0xFFFF) as u16 as i16 as i32;
    let y = ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32;
    let Some(monitor) = monitor_of(hwnd) else {
        return;
    };
    lock(&CLICKS).push((monitor, x, y, button));
    overlay::wake();
}

/// This window's monitor, by its `HWND` - shared by the click path and the hover path,
/// which both start from the same `wnd_proc` and both need it for the same reason.
fn monitor_of(hwnd: HWND) -> Option<MonitorId> {
    lock(&BARS)
        .iter()
        .find(|b| b.hwnd == hwnd.0 as isize)
        .map(|b| b.monitor)
}

/// **Exactly the target the click will hit, lit** (`spec.md` §7). Resolved against the
/// same hits a click resolves against - there is no second opinion about what the
/// pointer is over - and deafness, which [`hover_of`] maps to nothing, never lights.
fn hover_move(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        let _ = TrackMouseEvent(&mut tme);
    }
    let Some(monitor) = monitor_of(hwnd) else {
        return;
    };
    let found = crate::shell::frame::under_at(monitor, x as f32, y as f32);
    // An empty part of the band opens its edge's hover drawer; a widget opens nothing.
    crate::shell::frame::bar_hover(monitor, x as f32, y as f32);
    set_hover(monitor, hover_of(found.part, found.slot.as_ref()));
}

/// **Hover ends when the pointer leaves the surface** - including by the one route that
/// produces no further `WM_MOUSEMOVE`, which is exactly what `TrackMouseEvent` buys.
fn hover_leave(hwnd: HWND) {
    let Some(monitor) = monitor_of(hwnd) else {
        return;
    };
    set_hover(monitor, None);
    crate::shell::frame::bar_leave(monitor);
}

/// The monitors whose bar is drawn on the frame's picture.
pub(crate) fn hosted_monitors() -> Vec<MonitorId> {
    // An edge's widgets move with the top edge off too.
    crate::shell::frame::monitors()
}

// -------------------------------------------------------------------------------------

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

/// A poisoned lock here would mean a panic while the bar was half-placed. There is
/// nothing to recover and nothing to lose: take it anyway.
fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg_with_accent(accent: u32) -> Config {
        let mut c = Config::default();
        c.palette.accent = accent;
        c
    }

    fn sample() -> BarSnapshot {
        BarSnapshot {
            monitor: crate::shell::mock::MOCK_MONITOR,
            pills: vec![],
            floats: vec![],
            sunken: false,
            tasks: Default::default(),
            zones: vec![],
            shelf: None,
            motion: crate::model::intents::Motion::Workspace { dy: 0.0 },
        }
    }

    #[test]
    fn a_draft_is_drawn_from_itself_and_a_live_configure_meanwhile_is_kept() {
        let (live, draft, later) = (cfg_with_accent(0x112233), cfg_with_accent(0x445566), cfg_with_accent(0x778899));
        configure(&live);
        let before = ACCENT.load();
        let inside = with_draft(&draft, &draft.shell_settings(), sample(), || {
            let drawn = ACCENT.load();
            configure(&later);
            (drawn, ACCENT.load(), snapshot_of(crate::shell::mock::MOCK_MONITOR).is_some())
        });
        assert_ne!(inside.0, before, "the mock wears the draft's accent");
        assert_eq!(inside.0, inside.1, "and keeps it while a live configure lands");
        assert!(inside.2, "the sample is the mock monitor's snapshot");
        assert_eq!(ACCENT.load(), crate::model::shell_palette::resolve(&later, None).accent, "the live configure was not undone");
        assert!(snapshot_of(crate::shell::mock::MOCK_MONITOR).is_none());
    }
}
