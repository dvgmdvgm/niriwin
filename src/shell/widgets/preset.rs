//! **The preset look** of the one widget painter (unified-shell ticket 23; ADR 0011 decision 4):
//! the Bar layout's top edge as the style tokens draw it - the Plank, Islands and Rail shapes, the
//! acrylic backdrop and its clip region, the active stripe and slab, the width ladder with its
//! per-pill tweens and dying pills, every widget's slot glide and hover tone, the content-drag
//! zones, and `Icons::Text`. It is the one widget painter, entered by the shell's [`Preset`] per
//! edge; the band's registration is
//! [`crate::shell::appbars`]'s and its input is [`crate::shell::bar`]'s.
//!
//! The picture and the hit test are one walk: [`draw_bar`]'s spots are drawn and then kept as the
//! pointer resolution's input ([`HITS`], per monitor and edge), so a click resolves against the very rectangles the pixels came out of. A pill's
//! identity across two snapshots is its label, because nothing else is one; the hover target is
//! exactly what a click would hit.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};

use crate::model::bar::{BarSnapshot, Pill, Pip, Zone, ZoneState};
use crate::model::bar_style::{self as bs, ActiveMark, BarStyle, Icons, Shape};
use crate::model::bar_widgets::{self as bw, Kind as WKind, Widget, Zone as WZone};
use crate::model::config::mix;
use crate::model::ease::{Span, Tween};
use crate::model::intents::Motion;
use crate::model::tasks::{urgent, Live, Prog};
use crate::model::spring::Spring;
use crate::model::events::ZoneSpot;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::frame::Box2;
use crate::model::shell_config::{Side, SIDES};
use crate::model::shell_pointer::Part as HitPart;
use crate::model::shell_slots::{edge_slots, shown_columns, vertical_form, words_fit, Form, Natural, Slot, TextMeasurer, WhichMonitor};
use crate::shell::frame::gfx;
use crate::shell::bar::{look, Look, ACCENT, ALARM, BACKGROUND, DEAF, FOREGROUND, MUTED, QUIET, SURFACE};
use crate::shell::motion::{self, Language, Rider};
use crate::shell::paint::{Kit, VAlign, Weight};
use crate::shell::overlay;

/// What the Bar layout's edge is told: the monitor it stands on, the edge and its thickness in
/// device pixels (the layout's), its length along the edge, and the widget whose panel is out (for
/// its "open" look). The band's corner and height come back.
pub struct Preset {
    pub monitor: MonitorId,
    pub side: Side,
    pub thickness: i32,
    /// The edge's length: the picture's width on a horizontal edge, its height on a vertical one.
    pub width: i32,
    pub open: Option<usize>,
    /// The band's corner on the picture; `None`: the top bar's, where the shell answered.
    pub at: Option<(i32, i32)>,
    /// The edge's widgets, in its list's order; empty on the top, whose list is the bar look's.
    pub widgets: Vec<Widget>,
    /// Whether the zones of an open content drag stand on this edge: the one the Shelf stands on.
    pub zones: bool,
    pub band: std::cell::Cell<(i32, i32, i32)>,
}

/// A poisoned lock here would mean a panic while the bar was half-drawn: take it anyway.
pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut c_void)
}

/// **Something on some bar is moving right now** (ticket `look/20`) - the flag
/// [`animating`] reads and every retarget below sets.
static BAR_ANIMATING: AtomicBool = AtomicBool::new(false);

/// **One pill, animated.** A label is the only identity a pill has across two snapshots
/// (`spec.md` §7 knows no workspace id, only a name or a number), so that is the key: the
/// same label narrower is a shrink, a label that stops arriving is a death, a label that
/// starts arriving is a birth.
///
/// Only the **width** is a tween; the x position is not one of its own; it falls out
/// of a left-to-right sum of every pill's current width, so a neighbour shrinking or
/// growing pushes the rest for free, with no second rule for "the strip reflows."
///
/// ponytail: a dying pill is drawn first, at the strip's own left edge, rather than
/// interpolated back into the index it used to hold - the FLIP reflow that would take is
/// real work for a rectangle already shrinking to nothing and about to vanish. Upgrade if
/// a workspace disappearing from the middle of a busy bar ever reads as a jump rather
/// than "something at the edge went away."
struct PillAnim {
    label: String,
    width: Tween<1>,
    /// The last picture the model gave this pill. Kept so a dying entry - gone from the
    /// snapshot already - still has something to draw while it shrinks.
    pill: Pill,
    /// No longer in the model's snapshot. Its width tweens to zero and it is dropped
    /// the instant that settles ([`step`]).
    dying: bool,
}

/// **Exactly what the click under this point would hit** (`spec.md` §7) - hover lights
/// the same thing [`hit`] already answers a click with, so there is no second opinion
/// about what the pointer is over. Keyed by identity rather than by [`Spot`]'s own `at`:
/// a spot's rectangle moves under the ladder and the reflow, and rekeying on every pixel
/// would restart the fade on every frame instead of following the thing.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoverKey {
    /// The pill's own square - its label, and the air around its columns. `ws` is this
    /// snapshot's index, good for the length of one hover: a hover this brief outliving
    /// a reorder is not a case worth a sturdier identity.
    Workspace(usize),
    Column(WindowId),
    Float(WindowId),
    Indicator,
    /// A widget that is a button of its own (ADR 0008), by its place in the config's list.
    Widget(usize),
    /// A task of a Tasks widget, by its face.
    Task(u64),
}

/// One monitor's whole motion: its pills, its accent stripe, and its hover.
#[derive(Default)]
struct MonitorAnim {
    /// In draw order: any pill dying from a previous snapshot first (see [`PillAnim`]'s
    /// own note), then every pill of the current one, left to right.
    pills: Vec<PillAnim>,
    /// `[x, width]`, riding whichever pill is active - independent of any one pill's own
    /// spring, so it glides between two pills rather than jumping from one to the other
    /// the instant the active index changes.
    stripe: Option<Span>,
    /// Whether a pill has ever been shown on this monitor. `false` for exactly one
    /// [`reconcile_pills`] call: the first, whose pills are born at rest rather than flying in
    /// from nothing (`spec.md` §8, "a surface's first publication is not motion").
    shown_before: bool,
    /// The one thing under the cursor right now, or nothing.
    hovered: Option<HoverKey>,
    /// `0.0` idle, `1.0` lit. Only entries that are lit or still fading carry a spot here
    /// at all - [`step`] drops the rest the instant they settle at zero.
    hovers: Vec<(HoverKey, Tween<1>)>,
    /// **Every widget's left edge** (ADR 0008), keyed by its place in the config's list: a
    /// widget that moves - a preset changed the gaps, a neighbour appeared, the list was
    /// rearranged - glides there on the workspace movement's own spring instead of jumping.
    slots: Vec<(usize, Tween<1>)>,
    /// **Every task of the Tasks widgets**, by its face: where it stands along its widget, whether it is in
    /// front, how large the pointer makes it, how far it has come in.
    tasks: Vec<(u64, TaskMotion)>,
    /// Tasks were shown here before: what comes now comes in motion.
    tasks_before: bool,
    /// The layer icon's progress, `0` raised to `1` sunken, on the shell's shared spring.
    layer: Option<Spring<1>>,
}

#[derive(Clone)]
struct TaskMotion {
    x: Tween<1>,
    front: Tween<1>,
    grown: Tween<1>,
    here: Tween<1>,
}

impl TaskMotion {
    fn all(&mut self) -> [&mut Tween<1>; 4] {
        [&mut self.x, &mut self.front, &mut self.grown, &mut self.here]
    }
}

/// What a task is on this frame.
#[derive(Clone, Copy)]
struct TaskNow {
    x: f32,
    front: f32,
    grown: f32,
    here: f32,
}

/// The program started from a task last, and when: its icon hops until its window is there.
static STARTING: Mutex<Option<(String, usize, Instant)>> = Mutex::new(None);

/// A task's program is being started; `windows`: how many it has.
pub(crate) fn starting(exe: &str, windows: usize) {
    *lock(&STARTING) = Some((exe.to_lowercase(), windows, Instant::now()));
    BAR_ANIMATING.store(true, Ordering::Relaxed);
}

/// Whether `t` is being started now.
fn starts(t: &crate::model::tasks::Task) -> bool {
    let mut s = lock(&STARTING);
    let Some((exe, n, at)) = &*s else { return false };
    if t.exe.as_deref().is_none_or(|e| !e.eq_ignore_ascii_case(exe)) {
        return false;
    }
    // Eight seconds is a program that shows no window of its own.
    let on = t.windows.len() <= *n && at.elapsed().as_secs() < 8;
    if !on {
        *s = None;
    }
    on
}

/// One monitor's one edge: what the motion, the hover and the hits are kept by.
type Edge = (MonitorId, Side);

static ANIM: Mutex<Vec<(Edge, MonitorAnim)>> = Mutex::new(Vec::new());

/// The clock as it is currently painted. The one source: the repaint is asked for when
/// this changes, so the picture and the reason for it can never disagree.
static SHOWN: Mutex<String> = Mutex::new(String::new());

/// **Where everything on each monitor's edge stands**, as of the last time it was drawn, as the
/// pointer resolution takes it ([`crate::model::shell_pointer`]): the widgets' slots and the parts
/// inside them, in the monitor's pixels. The picture and the hit test are one walk whose result is
/// drawn and then kept, so a click resolves against the very rectangles the pixels came out of.
type Hits = ((MonitorId, Side), Vec<Slot>, Vec<HitPart<Spot>>);
static HITS: Mutex<Vec<Hits>> = Mutex::new(Vec::new());
/// The last Shelf zone rectangle each monitor's bar drew: a panel opened by a held load keeps
/// hanging there after a drop closes the zones.
pub(crate) static ZONE_AT: Mutex<Vec<(MonitorId, RECT)>> = Mutex::new(Vec::new());

/// **What the pointer lights**, from what it is over ([`crate::shell::frame::Found`]): the part under
/// it, else the widget behind it. Deafness is a readout, not a handle, and never lights; only a
/// widget that is a button of its own lights as a whole (ADR 0008).
pub(crate) fn hover_of(part: Option<Spot>, slot: Option<&Slot>) -> Option<(Side, HoverKey)> {
    let side = slot?.side;
    let key = match part {
        Some(Spot::Workspace { ws, .. }) => HoverKey::Workspace(ws),
        Some(Spot::Column { window, .. }) => HoverKey::Column(window),
        Some(Spot::Float { window, .. }) => HoverKey::Float(window),
        Some(Spot::Indicator { .. }) => HoverKey::Indicator,
        Some(Spot::Task { face, .. }) => HoverKey::Task(face),
        Some(_) => return None,
        None => HoverKey::Widget(slot?.index),
    };
    (!matches!(key, HoverKey::Widget(_)) || button_like(slot?.kind)).then_some((side, key))
}

/// **Hover and the arrival of deafness take the control constant** (`spec.md` §8): every
/// hover tone rides [`Language::Fast`], the same as a configurator glyph lighting up,
/// never the workspace movement's own knobs - turning `workspace` off must not touch it.
/// `over` is the one thing lit on `monitor`, on its edge; every other edge's tone fades.
pub(crate) fn set_hover(monitor: MonitorId, over: Option<(Side, HoverKey)>) {
    let mut changed = false;
    for side in SIDES {
        let key = over.filter(|(s, _)| *s == side).map(|(_, k)| k);
        changed |= with_anim((monitor, side), |anim| {
            if anim.hovered == key {
                return false;
            }
            if let Some(old) = anim.hovered {
                drive_hover(anim, old, 0.0);
            }
            if let Some(new) = key {
                match anim.hovers.iter_mut().find(|(k, _)| *k == new) {
                    Some((_, s)) => motion::glide(s, [1.0], Rider::Control(Language::Fast)),
                    None => anim.hovers.push((new, born_control([1.0]))),
                }
            }
            anim.hovered = key;
            true
        });
    }
    if changed {
        BAR_ANIMATING.store(true, Ordering::Relaxed);
        crate::shell::curtain::bar_paint(monitor);
    }
}

fn drive_hover(anim: &mut MonitorAnim, key: HoverKey, target: f32) {
    if let Some((_, s)) = anim.hovers.iter_mut().find(|(k, _)| *k == key) {
        motion::glide(s, [target], Rider::Control(Language::Fast));
    }
}

/// A control's spring, born growing from nothing under [`Language::Fast`] - unless the
/// system or the config already said no motion, in which case it is born on its target
/// like every first publication (`spec.md` §8).
fn born_control(target: [f32; 1]) -> Tween<1> {
    let curve = motion::curve(Rider::Control(Language::Fast));
    if motion::reduced() {
        Tween::new(target, target, curve)
    } else {
        Tween::new([0.0], target, curve)
    }
}

/// This monitor's tone for one key, `0.0` when it carries none at all - idle and settled
/// is indistinguishable from "never hovered," which is exactly why [`step`] drops it.
fn hover_amount(monitor: Edge, key: HoverKey) -> f32 {
    lock(&ANIM)
        .iter()
        .find(|(m, _)| *m == monitor)
        .and_then(|(_, a)| a.hovers.iter().find(|(k, _)| *k == key))
        .map(|(_, s)| s.pos()[0])
        .unwrap_or(0.0)
}

fn with_anim<R>(monitor: Edge, f: impl FnOnce(&mut MonitorAnim) -> R) -> R {
    let mut v = lock(&ANIM);
    if !v.iter().any(|(m, _)| *m == monitor) {
        v.push((monitor, MonitorAnim::default()));
    }
    let slot = v.iter_mut().find(|(m, _)| *m == monitor).unwrap();
    f(&mut slot.1)
}

// -------------------------------------------------------------------------------------
// The content
// -------------------------------------------------------------------------------------

/// One thing on the bar: where it stands, in window coordinates, and what it names. The
/// name is a **workspace and a window**, never an index into a picture: by the time a
/// finger comes down the strip may have been rearranged, and a position would then
/// address whatever moved into the slot.
#[derive(Clone, Copy)]
pub(crate) enum Spot {
    /// The pill of workspace `ws`, everywhere its columns are not - its label, and the
    /// air around them.
    Workspace { at: RECT, ws: usize },
    /// One column standing in workspace `ws`, named by its focused window. `col` is where
    /// to find its picture in the snapshot and is used for nothing else.
    Column {
        at: RECT,
        ws: usize,
        col: usize,
        window: WindowId,
    },
    /// One floating window of the workspace on screen, which is `ws` by construction.
    Float { at: RECT, ws: usize, window: WindowId },
    /// The floating layer's indicator - permanent, and the one thing here that names no
    /// window at all.
    Indicator { at: RECT },
    /// The deafness glyph: present exactly while the program cannot hear the keyboard,
    /// and the one thing on this surface the model did not put there. It names nothing
    /// and answers nothing - it is a readout, not a handle.
    Deaf { at: RECT },
    /// A transition zone of an open content drag - named by the model's [`ZoneSpot`].
    Zone { at: RECT, spot: ZoneSpot, words: bool },
    /// The shelf's count on the ordinary bar: a click opens its list.
    Shelf { at: RECT },
    /// A whole widget (ADR 0008), by its place in the config's list. Laid before the spots
    /// inside it, so the hit test finds a pill or an icon first and the widget behind it
    /// only where nothing else stands - which is where a binding is looked up.
    Widget { at: RECT, index: usize },
    /// A zone's "+N" pill: `index` is the first widget behind it, `mask` all of them (bit `i`: the
    /// edge's `i`th widget). Stands in for a [`Spot::Widget`].
    More { at: RECT, index: usize, mask: u64 },
    /// One icon of the tray widget, by the tray host's key: every button goes to its program.
    Tray { at: RECT, key: u64 },
    /// The tray widget's chevron: its curtain's door, always there so the widget has a place to press.
    Curtain { at: RECT },
    /// One task of a Tasks widget, with what a left click on it asks.
    /// The "+N" cell of a Tasks widget: the tasks past its first `shown` are in a list behind it.
    TasksMore { at: RECT, shown: usize },
    /// `face`: what its motion and hover are kept by; `many`: it stands for several windows.
    Task { at: RECT, face: u64, many: bool, request: Option<crate::model::tasks::Request>, new: Option<crate::model::tasks::Request>, up: Option<crate::model::tasks::Request>, down: Option<crate::model::tasks::Request>, key: Option<u64>, ident: crate::model::tasks::Ident },
}

impl Spot {
    pub(crate) fn at(&self) -> RECT {
        match self {
            Spot::Workspace { at, .. }
            | Spot::Column { at, .. }
            | Spot::Float { at, .. }
            | Spot::Indicator { at }
            | Spot::Deaf { at }
            | Spot::Zone { at, .. }
            | Spot::Shelf { at }
            | Spot::Tray { at, .. }
            | Spot::Curtain { at }
            | Spot::Task { at, .. }
            | Spot::TasksMore { at, .. }
            | Spot::More { at, .. }
            | Spot::Widget { at, .. } => *at,
        }
    }
}

/// Every distance the pills are drawn with, derived from the bar's height in one place -
/// with two exceptions that are not a derivation at all (ticket 19, §7): the pill's
/// radius and the accent stripe are constants of the visual language, 8 and 2 DIP,
/// converted to this monitor's device pixels by `scale` and kept beside the rest.
#[derive(Clone, Copy)]
struct Metrics {
    icon: i32,
    air: i32,
    pad: i32,
    dot: i32,
    /// How wide the gradient over a cut pill is.
    fade: i32,
    /// The pill's corner radius: 8 DIP, a constant of the language (ticket 19, §7).
    radius: f32,
    /// The active pill's accent stripe: 2 DIP, full width, clipped by `radius`.
    stripe: f32,
    /// The one font size everything on the bar is drawn at, derived from the height
    /// exactly as the retired GDI font was.
    font: f32,
}

fn font_size(h: i32) -> f32 {
    (h as f32 * 0.45).clamp(8.0, 64.0)
}

fn metrics(h: i32, scale: f32) -> Metrics {
    Metrics {
        icon: (h * 55 / 100).max(8),
        air: (h / 6).max(2),
        pad: (h / 4).max(3),
        dot: (h / 12).max(2),
        fade: (h * 3 / 4).max(8),
        radius: 8.0 * scale,
        stripe: 2.0 * scale,
        font: font_size(h),
    }
}

/// **The bar's frame, measured** (ADR 0008, "no regression"): how many frames were drawn and
/// how long they took on the render thread, layout and text included.
static PAINTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PAINT_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PAINT_MAX_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The measurement as lines for the diagnostic dump.
pub fn paint_census() -> String {
    let n = PAINTS.load(Ordering::Relaxed);
    let total = PAINT_US.load(Ordering::Relaxed);
    format!(
        "# bar frames: {n} drawn, mean {} us, max {} us
",
        if n == 0 { 0 } else { total / n },
        PAINT_MAX_US.load(Ordering::Relaxed)
    )
}

/// The colour behind the bar on the board, for the goldens' translucent presets: what the
/// system's backdrop would give (test seam, like [`fix_clock`]).
static DESK: Mutex<Option<u32>> = Mutex::new(None);

pub fn fix_desk(desk: Option<u32>) {
    *lock(&DESK) = desk;
}

/// The focused window's title, as the Focused title widget shows it (set by the widget painter).
static TITLE: Mutex<String> = Mutex::new(String::new());

pub fn set_title(title: &str) {
    let mut t = lock(&TITLE);
    if *t != title {
        *t = title.to_string();
    }
}

/// **The Bar layout's band, drawn on its monitor's picture** (`p.width` wide, at `scale` device
/// pixels per logical one). The band's corner and height are told back through `p.band`, which is
/// also where the catcher's region ends. Called from the curtain's render thread, the one that
/// owns the program's Direct2D device context.
pub(crate) fn paint_band(kit: &Kit, p: &Preset, scale: f32) {
    let started = std::time::Instant::now();
    p.band.set(paint_band_in(kit, p, scale));
    let us = started.elapsed().as_micros() as u64;
    PAINTS.fetch_add(1, Ordering::Relaxed);
    PAINT_US.fetch_add(us, Ordering::Relaxed);
    PAINT_MAX_US.fetch_max(us, Ordering::Relaxed);
}

fn paint_band_in(kit: &Kit, p: &Preset, scale: f32) -> (i32, i32, i32) {
    let (monitor, w, h, open) = (p.monitor, p.width, p.thickness, p.open);
    let vertical = matches!(p.side, Side::Left | Side::Right);
    let origin = p.at.unwrap_or_else(|| crate::shell::bar::origin(monitor));
    if h <= 0 {
        return (origin.0, origin.1, 0);
    }
    let snapshot = crate::shell::bar::snapshot_of(monitor);
    let desk = *lock(&DESK);
    // The band stands where the shell put it, which `ABM_QUERYPOS` may have moved off the corner.
    let dc = kit.dc();
    let mut before = windows_numerics::Matrix3x2::default();
    unsafe {
        dc.GetTransform(&mut before);
        dc.SetTransform(&(windows_numerics::Matrix3x2::translation(origin.0 as f32, origin.1 as f32) * before));
    }
    if let Some(desk) = desk {
        let (bw, bh) = if vertical { (h, w) } else { (w, h) };
        kit.fill_rect(0.0, 0.0, bw as f32, bh as f32, desk, 1.0);
    }
    let mut look = look();
    if p.side != Side::Top {
        look.widgets = p.widgets.clone();
    }
    // The system's acrylic is only known on a board that fixes the colour behind the bar.
    if let Some(spots) = draw_bar(kit, &look, w, h, monitor, scale, p.side, snapshot.as_ref(), desk.is_some(), open, p.zones) {
        keep_spots(monitor, p.side, origin, spots, &look.widgets);
    }
    unsafe { dc.SetTransform(&before) };
    (origin.0, origin.1, h)
}

/// Every widget's rectangle on `monitor`'s bar as last laid, by its place in the config's
/// list - what the offscreen tests read their pixels from.
pub fn widget_rects(monitor: MonitorId) -> Vec<(usize, (i32, i32, i32, i32))> {
    let (ox, oy) = crate::shell::bar::origin(monitor);
    hits(monitor).0.iter().map(|s| (s.index, (s.at.l as i32 - ox, s.at.t as i32 - oy, s.at.r as i32 - ox, s.at.b as i32 - oy))).collect()
}

/// **The widgets as the pointer resolution takes them** ([`crate::model::shell_pointer`]): each
/// widget a slot on its edge in its zone, each spot inside one a part of it, all in the monitor's
/// pixels (the band's corner added back); every edge the painter kept for `monitor`.
pub(crate) fn hits(monitor: MonitorId) -> (Vec<Slot>, Vec<HitPart<Spot>>) {
    let (mut slots, mut parts) = (Vec::new(), Vec::new());
    for (_, s, p) in lock(&HITS).iter().filter(|(k, ..)| k.0 == monitor) {
        let base = slots.len();
        slots.extend(s.iter().cloned());
        parts.extend(p.iter().map(|h| HitPart { slot: h.slot.map(|n| n + base), ..*h }));
    }
    (slots, parts)
}

/// Nothing of `monitor` is on its way anywhere: the next frame of it is drawn at rest.
pub fn forget_motion(monitor: MonitorId) {
    lock(&ANIM).retain(|((m, _), _)| *m != monitor);
}

/// The edges of `monitor` the painter draws now: the hits it kept for any other are stale.
pub(crate) fn keep_edges(monitor: MonitorId, sides: &[Side]) {
    lock(&HITS).retain(|(k, ..)| k.0 != monitor || sides.contains(&k.1));
}

/// **Where each tray icon stands** on `monitor`, by the host's key, in the monitor's pixels - what the
/// host is told so an icon's balloons and menus open beside it, on whichever edge the widget stands.
pub(crate) fn tray_rects(monitor: MonitorId) -> Vec<(u64, Box2)> {
    hits(monitor).1.into_iter().filter_map(|p| if let Spot::Tray { key, .. } = p.id { Some((key, p.at)) } else { None }).collect()
}

/// The spots inside `monitor`'s widgets (band-local), without the widgets themselves.
pub(crate) fn spots_of(monitor: MonitorId) -> Vec<Spot> {
    hits(monitor).1.into_iter().map(|p| p.id).collect()
}

/// The middle of `window`'s icon among the workspaces, for shots and tests.
pub fn column_at(monitor: MonitorId, window: WindowId) -> Option<(f32, f32)> {
    hits(monitor).1.into_iter().find(|p| matches!(p.id, Spot::Column { window: w, .. } if w == window)).map(|p| ((p.at.l + p.at.r) / 2.0, (p.at.t + p.at.b) / 2.0))
}

/// The clock's text fixed for offscreen shots, so two shots taken a minute apart compare.
pub fn fix_clock(text: &str) {
    *lock(&SHOWN) = text.to_string();
}

fn keep_spots(monitor: MonitorId, side: Side, (ox, oy): (i32, i32), spots: Vec<Spot>, widgets: &[Widget]) {
    if let Some(at) = spots.iter().find_map(|s| match s {
        Spot::Zone { at, spot: ZoneSpot::Shelf, .. } => Some(*at),
        _ => None,
    }) {
        let mut z = lock(&ZONE_AT);
        z.retain(|(m, _)| *m != monitor);
        z.push((monitor, at));
    }
    let b = |r: RECT| Box2::new((r.left + ox) as f32, (r.top + oy) as f32, (r.right + ox) as f32, (r.bottom + oy) as f32);
    let mut slots = Vec::new();
    let vertical = matches!(side, Side::Left | Side::Right);
    for s in &spots {
        match *s {
            Spot::Widget { at, index } => {
                let Some(w) = widgets.get(index) else { continue };
                let form = if vertical { vertical_form(w.kind) } else { Form::Inline };
                slots.push(Slot { index, kind: w.kind, side, zone: w.zone, form, at: b(at), step: 0, floats: 0, open: w.open_mode(), more: Vec::new() });
            }
            Spot::More { at, index, mask } => {
                let Some(w) = widgets.get(index) else { continue };
                let form = if vertical { Form::Stacked } else { Form::Inline };
                let more = (0..64).filter(|i| mask >> i & 1 == 1).collect();
                slots.push(Slot { index, kind: WKind::Custom, side, zone: w.zone, form, at: b(at), step: 0, floats: 0, open: bw::Open::Click, more });
            }
            _ => {}
        }
    }
    let parts = spots
        .iter()
        .filter(|s| !matches!(s, Spot::Widget { .. } | Spot::More { .. }))
        .map(|s| {
            let at = b(s.at());
            let slot = slots.iter().position(|sl| sl.at.contains((at.l + at.r) / 2.0, (at.t + at.b) / 2.0));
            HitPart { slot, at, id: *s }
        })
        .collect();
    let mut store = lock(&HITS);
    match store.iter_mut().find(|(k, ..)| *k == (monitor, side)) {
        Some(e) => (e.1, e.2) = (slots, parts),
        None => store.push(((monitor, side), slots, parts)),
    }
}

/// One frame of one edge's band on whatever target `kit` is bound to (`w` along the edge, `h`
/// across it); returns the spots it laid, which the caller keeps for the hit test.
#[allow(clippy::too_many_arguments)]
fn draw_bar(
    kit: &Kit,
    look: &Look,
    w: i32,
    h: i32,
    monitor: MonitorId,
    scale: f32,
    side: Side,
    snapshot: Option<&BarSnapshot>,
    backdrop: bool,
    // The widget whose panel is out: told by the caller, which may hold the frame's lock.
    open: Option<usize>,
    // Whether an open content drag puts its zones on this edge.
    zones_here: bool,
) -> Option<Vec<Spot>> {
    let edge = (monitor, side);
    let g = geo(&look.style, w, h, scale, side);
    let m = metrics_for(&look.style, g.ch, scale);
    // Inside the Frame shell the band under the bar is the frame's own surface: the bar
    // draws its widgets on the band and a background of two in 255 - invisible over the
    // band's own colour, yet not zero, which would let the pointer through the window
    // (frame-fixes §2.3).
    let alpha = bs::effective_alpha(&look.style, backdrop);
    // An open content drag: the zones stand where the pills would, on a plain plank of the
    // style's colours, with the clock where it always is.
    if let Some(snap) = snapshot.filter(|s| zones_here && !s.zones.is_empty()) {
        paint_plank(kit, look, side, w, h, alpha);
        let spots = if g.v {
            zone_spots_v(&snap.zones, w, h, &m)
        } else {
            let wall = paint_clock(kit, w, h);
            zone_spots(kit, &snap.zones, h, wall, &m)
        };
        draw_zones(kit, &snap.zones, &spots, &m);
        return Some(spots);
    }
    // A bar the model has not spoken to yet says nothing at all - not even the layer
    // indicator, which is permanent but is still a fact about a monitor rather than a
    // decoration. The first snapshot publishes one. The clock is the one exception.
    let Some(snap) = snapshot else {
        paint_plank(kit, look, side, w, h, alpha);
        if !g.v {
            paint_clock(kit, w, h);
        }
        return None;
    };
    let (key, device, primary) = crate::shell::bar::facts_of(monitor);
    let mut data = crate::shell::bar_data::current();
    if sampled(monitor) {
        // The configurator's picture shows every widget, the ones that wait for something too.
        data.media = data.media.filter(Option::is_some).or_else(|| Some(Some(crate::shell::bar_data::Media { title: "A song".into(), artist: "Somebody".into(), playing: true, ..Default::default() })));
    }
    // A Workspaces widget with a count of its own shows that page of the workspaces (story 27); the
    // spots below name them by the full snapshot's index again.
    let paged = look.widgets.iter().find(|w| w.kind == WKind::Workspaces && w.enabled);
    let trimmed;
    // On which workspaces a program stands, whatever of it the widget shows.
    let busy: Vec<bool> = snap.pills.iter().map(|p| !p.columns.is_empty()).collect();
    let (first, snap) = match paged {
        Some(w) => {
            let (first, page) = super::visible(snap, w);
            trimmed = BarSnapshot { pills: page.iter().map(|p| told(p, w)).collect(), ..snap.clone() };
            (first, &trimmed)
        }
        None => (0, snap),
    };
    let laid = lay_out(kit, look, &g, &m, edge, snap, &data, (&key, &device, primary));
    dress_band(kit, side, w, h, scale, &laid.items);
    // Only the top bar keeps the shapes of the old presets; every other edge is a plank.
    if side == Side::Top {
        paint_backdrop(kit, look, &g, &m, w, h, &laid.items, alpha);
        // **The system's acrylic fills the whole window**, so a shape of capsules clips the window
        // to them - the region travels to the bar's own thread, which owns the window.
        let clip = (backdrop && look.style.material == bs::Material::Acrylic && look.style.shape != Shape::Plank)
            .then(|| capsules(look, &g, w, &laid.items));
        want_region(monitor, clip, (look.style.radius as f32 * g.scale).round() as i32);
    } else {
        paint_plank(kit, look, side, w, h, alpha);
    }
    let mut spots: Vec<Spot> = laid
        .items
        .iter()
        .map(|(it, at)| if it.more == 0 { Spot::Widget { at: *at, index: it.index } } else { Spot::More { at: *at, index: it.index, mask: it.more } })
        .collect();
    spots.extend(laid.inner.iter().map(|s| match *s {
        Spot::Workspace { at, ws } => Spot::Workspace { at, ws: ws + first },
        Spot::Column { at, ws, col, window } => Spot::Column { at, ws: ws + first, col, window },
        Spot::Float { at, ws, window } => Spot::Float { at, ws: ws + first, window },
        other => other,
    }));
    // The pills are drawn as one set, in the first Workspaces widget's look.
    let ws = laid.items.iter().find(|(i, _)| i.kind == WKind::Workspaces).map(|(i, _)| i);
    draw(kit, edge, snap, &laid.inner, &laid.dying, laid.step, &g, ws.map_or(&m, |i| &i.m), ws.map_or(look, |i| &i.look), busy.get(first..).unwrap_or(&[]));
    for (it, at) in &laid.items {
        paint_widget(kit, edge, &g, it, *at, snap, open == Some(it.index));
    }
    Some(spots)
}

/// **The bodies the widgets stand on**, where no shader makes them: a skin with an anatomy of its own, and
/// the configurator's picture of any skin ([`crate::shell::dress`]).
fn dress_band(kit: &Kit, side: Side, w: i32, h: i32, scale: f32, items: &[(Item, RECT)]) {
    if crate::shell::skin::drawing().is_none() || crate::shell::skin::shaded() {
        return;
    }
    let v = matches!(side, Side::Left | Side::Right);
    let seats: Vec<crate::shell::dress::Seat> = items
        .iter()
        .map(|(it, at)| crate::shell::dress::Seat { kind: (it.more == 0).then_some(it.kind), zone: it.zone, span: if v { (at.top as f32, at.bottom as f32) } else { (at.left as f32, at.right as f32) } })
        .filter(|s| s.span.1 - s.span.0 > 1.0)
        .collect();
    let (bw, bh) = if v { (h, w) } else { (w, h) };
    crate::shell::dress::band(kit, &crate::shell::dress::now(), side, Box2::new(0.0, 0.0, bw as f32, bh as f32), &seats, scale);
}

/// The skin with an anatomy of its own whose frame this is, if it is one's.
fn own_skin() -> Option<crate::model::skin::Skin> {
    crate::shell::skin::drawing().map(|(k, _)| k).filter(|k| k.own())
}

/// Whether what is drawn is the configurator's picture: it has things in it that the desktop may lack now.
fn sampled(monitor: MonitorId) -> bool {
    monitor == crate::shell::mock::MOCK_MONITOR
}

/// The number a pill is known by: its name may come and go with the option `names`.
fn number(label: &str) -> &str {
    label.split(" \u{b7} ").next().unwrap_or(label)
}

/// `p` with what its widget shows of it: the name and the programs, each on the workspaces it was asked for.
fn told(p: &Pill, w: &Widget) -> Pill {
    let mut p = p.clone();
    if !w.shows_on("names", p.active) {
        p.label = number(&p.label).to_string();
    }
    if !w.shows_on("icons", p.active) {
        p.columns.clear();
        p.faded = false;
    }
    p
}

/// The face the skin being drawn writes its bands in; `None`: the kit's own.
fn face(weight: Weight) -> Option<(gfx::Face, u16)> {
    use crate::model::skin::Skin;
    let skin = own_skin().filter(|_| weight != Weight::Icon)?;
    Some(match skin {
        Skin::Stickers => (gfx::Face::Mono, 700),
        Skin::Drops => (gfx::Face::Segoe, 600),
        _ => (gfx::Face::Sans, 620),
    })
}

/// How wide a line is as the skin being drawn writes it.
fn text_width(kit: &Kit, s: &str, size: f32, weight: Weight) -> f32 {
    match face(weight) {
        Some((f, w)) if !s.is_empty() => gfx::measure(kit, s, gfx::Font::new(f, size, w)).0,
        _ => kit.text_width(s, size, weight),
    }
}

/// A line of a band. Shade writes straight on the wallpaper, with enough of a shadow to be read on a light one.
#[allow(clippy::too_many_arguments)]
fn put(kit: &Kit, x: f32, y: f32, w: f32, h: f32, s: &str, size: f32, weight: Weight, valign: VAlign, rgb: u32, alpha: f32) {
    let line = |d: f32, rgb: u32, alpha: f32| match face(weight) {
        Some((f, wt)) => gfx::text(kit, s, Box2::new(x, y + d, x + w, y + d + h), gfx::Font::new(f, size, wt), gfx::Align::Start, rgb, alpha),
        None => kit.text(x, y + d, w, h, s, size, weight, valign, rgb, alpha),
    };
    if own_skin() == Some(crate::model::skin::Skin::Shade) {
        line((size * 0.07).max(1.0), 0x05_1A_2A, 0.5 * alpha);
    }
    line(0.0, rgb, alpha);
}

#[allow(clippy::too_many_arguments)]
fn text_moving(kit: &Kit, x: f32, y: f32, w: f32, h: f32, s: &str, size: f32, weight: Weight, valign: VAlign, rgb: u32, alpha: f32) {
    match face(weight) {
        Some(_) => put(kit, x, y, w, h, s, size, weight, valign, rgb, alpha),
        None => kit.text_moving(x, y, w, h, s, size, weight, valign, rgb, alpha),
    }
}

/// The clock. Returns the leftmost pixel it claimed - the wall the pills stop at.
fn paint_clock(kit: &Kit, w: i32, h: i32) -> i32 {
    // Half the bar's height of air off the right edge: the one measurement in here, and
    // it is derived from the height like everything else.
    let right = w - h / 2;
    let text = shown();
    if text.is_empty() {
        return right;
    }
    let size = font_size(h);
    let width = text_width(kit, &text, size, Weight::Normal);
    put(kit, right as f32 - width,
        0.0,
        width,
        h as f32,
        &text,
        size,
        Weight::Normal,
        VAlign::Middle,
        FOREGROUND.load(),
        1.0,
    );
    right - width.ceil() as i32 - h / 2
}

// -------------------------------------------------------------------------------------
// The layout
// -------------------------------------------------------------------------------------

/// One pill's natural width with only its first `shown` columns counted - the number the
/// ladder searches over, and what a pill's own tween is retargeted to once it picks one.
fn pill_width_n(kit: &Kit, pill: &Pill, shown: usize, m: &Metrics, look: &Look, v: bool) -> i32 {
    if v {
        // A column's pill: its number, then its program icons one under another.
        let n = shown as i32;
        return pill_pad_v(m) * 2 + label_h(m) + if n > 0 { m.air + n * m.icon + (n - 1) * m.air } else { 0 };
    }
    let columns: i32 = pill.columns.iter().take(shown).map(|p| pip_width(p, m)).sum();
    let between = shown.saturating_sub(1) as i32 * m.air;
    let after_label = if shown == 0 { 0 } else { m.air };
    let label = text_width(kit, &say(&look.style, &pill.label), m.font, text_weight(&look.style)).ceil() as i32;
    m.pad * 2 + label + after_label + between + columns
}

/// A vertical pill's air at its ends, and its number's height.
fn pill_pad_v(m: &Metrics) -> i32 {
    (m.pad / 2).max(2)
}

fn label_h(m: &Metrics) -> i32 {
    (m.font * 1.3).ceil() as i32
}

fn width_at_step(kit: &Kit, pills: &[Pill], step: usize, m: &Metrics, look: &Look, v: bool) -> i32 {
    pills
        .iter()
        .map(|p| pill_width_n(kit, p, shown_columns(p, step), m, look, v) + m.air)
        .sum()
}

/// A width tween retargeted only when its target actually moved - the read [`drive`]
/// would otherwise pay every frame is `crate::model::ease::Tween::target`'s own reason
/// to exist (`look/15`'s doc comment on it).
fn retarget_width(tween: &mut Tween<1>, target: f32, rider: Rider) {
    if (tween.target()[0] - target).abs() > 0.5 {
        motion::glide(tween, [target], rider);
    }
}

/// **A pill's birth and death, and a shrink by the ladder - one update, one tuning**
/// (`spec.md` §8): every retarget below rides `rider`, which the caller has already built
/// from the snapshot's own `motion` field (§12) rather than guessed by diff.
///
/// Reorders `anim.pills` to dying entries first, then the current snapshot's pills in
/// its own order - the shape [`spots`]'s second pass walks to place everything left to
/// right and split the alive from the dying.
#[allow(clippy::too_many_arguments)]
fn reconcile_pills(kit: &Kit, anim: &mut MonitorAnim, snap: &BarSnapshot, step: usize, m: &Metrics, rider: Rider, look: &Look, v: bool) {
    let first_ever = !anim.shown_before;
    anim.shown_before = true;

    let mut pool: Vec<Option<PillAnim>> =
        std::mem::take(&mut anim.pills).into_iter().map(Some).collect();
    let mut next = Vec::with_capacity(snap.pills.len());
    for pill in &snap.pills {
        let natural = pill_width_n(kit, pill, shown_columns(pill, step), m, look, v) as f32;
        let claimed = pool
            .iter_mut()
            .find(|slot| slot.as_ref().is_some_and(|p| number(&p.label) == number(&pill.label)))
            .and_then(|slot| slot.take());
        let entry = match claimed {
            Some(mut p) => {
                p.dying = false;
                p.label = pill.label.clone();
                p.pill = pill.clone();
                retarget_width(&mut p.width, natural, rider);
                p
            }
            None => {
                // A surface's first publication is not motion (`spec.md` §8): every pill
                // the very first snapshot names is born at rest, not flying in from
                // nothing. A pill that arrives later really does fly in - that is one of
                // the bar's own five movements - unless the system or the config already
                // said no.
                let init = if first_ever || motion::reduced() { natural } else { 0.0 };
                PillAnim {
                    label: pill.label.clone(),
                    width: Tween::new([init], [natural], motion::curve(rider)),
                    pill: pill.clone(),
                    dying: false,
                }
            }
        };
        next.push(entry);
    }
    // Whatever the pool did not give up is no longer in the model's snapshot: it dies
    // here, keeping its last picture and springing its width to zero.
    let mut dying: Vec<PillAnim> = pool.into_iter().flatten().collect();
    for p in dying.iter_mut() {
        p.dying = true;
        retarget_width(&mut p.width, 0.0, rider);
    }
    dying.extend(next);
    anim.pills = dying;
}

// -------------------------------------------------------------------------------------
// The widgets (ADR 0008)
// -------------------------------------------------------------------------------------

/// The bar's band and its edges, in device pixels, for one style. A plank's band is the
/// whole window; every other shape stands `inset` off the screen's edges.
#[derive(Clone, Copy)]
struct Geo {
    top: i32,
    bottom: i32,
    ch: i32,
    pad: i32,
    inset: i32,
    x_right: i32,
    scale: f32,
    /// A vertical edge: `top`/`bottom` and the other measures across are then x, along is y.
    v: bool,
}

/// The rectangle of a thing `a0..a1` along the edge and `c0..c1` across it.
fn cell(v: bool, a0: i32, a1: i32, c0: i32, c1: i32) -> RECT {
    if v { RECT { left: c0, top: a0, right: c1, bottom: a1 } } else { RECT { left: a0, top: c0, right: a1, bottom: c1 } }
}

/// `(x, y, w, h)` of a box `a` along by `c` across, from `along`, `across` on the picture.
fn tr(v: bool, along: f32, across: f32, a: f32, c: f32) -> (f32, f32, f32, f32) {
    if v { (across, along, c, a) } else { (along, across, a, c) }
}

fn geo(style: &BarStyle, w: i32, h: i32, scale: f32, side: Side) -> Geo {
    let inset = if style.shape == Shape::Plank || side != Side::Top { 0 } else { ((style.inset as f32 * scale).round() as i32).min(h / 3) };
    let (top, bottom) = (inset, h - inset);
    let ch = (bottom - top).max(1);
    // Zero derives the air at each end from the height: half of it, as the old bar kept.
    let pad = if style.padding > 0 { (style.padding as f32 * scale).round() as i32 } else { ch / 2 };
    if let Some(skin) = own_skin() {
        // The lane is the skin's bodies' already; what stands on them keeps off their rim.
        let (rim, end) = (crate::shell::dress::rim_of(skin, h as f32), crate::shell::dress::end(skin, scale));
        let (top, bottom) = (rim.round() as i32, h - rim.round() as i32);
        let end = end.round() as i32;
        return Geo { top, bottom, ch: (bottom - top).max(1), pad: end, inset: 0, x_right: w - end, scale, v: matches!(side, Side::Left | Side::Right) };
    }
    Geo { top, bottom, ch, pad, inset, x_right: w - inset - pad, scale, v: matches!(side, Side::Left | Side::Right) }
}

/// The metrics for one style. A's are exactly the old ones: everything derived from the
/// band's height, the pill's radius 8.
fn metrics_for(style: &BarStyle, ch: i32, scale: f32) -> Metrics {
    // A skin of its own writes in one size, however deep the edge; Stickers' line is as high as its buttons.
    let own = own_skin();
    let mut m = metrics(if own.is_some() { ch.min((34.0 * scale).round() as i32) } else { ch }, scale);
    if own.is_some() {
        m.font = (m.font * 0.98).min(15.0 * scale);
    }
    if style.font_size > 0 {
        m.font = style.font_size as f32 * scale;
    }
    m.radius = style.pill_radius as f32 * scale;
    m
}

/// **A widget's own look on the bar** and the metrics it gives: the shell's tokens with the
/// widget's overrides on top (`bar_widgets::look_of`), the colours they resolve to.
fn own_look(look: &Look, w: &Widget, g: &Geo, m: &Metrics) -> (Look, Metrics) {
    let dressed = |mut c: bs::Colours| {
        // What a skin writes a widget in, on the body it gives it; a colour of the widget's own stays.
        if let Some((fg, quiet, accent, on)) = own_skin().map(|_| crate::shell::dress::ink_of(&crate::shell::dress::now(), w.kind)) {
            let own = |n: &str| w.look.contains_key(n);
            c.foreground = if own("foreground") { c.foreground } else { fg };
            c.muted = if own("muted") { c.muted } else { quiet };
            if !own("accent") {
                (c.accent, c.on_accent) = (accent, on);
            }
        }
        c
    };
    if w.look.is_empty() {
        return (Look { widgets: Vec::new(), colours: dressed(look.colours), ..look.clone() }, *m);
    }
    let mut style = bw::look_of(&look.style, w);
    // An override says how a widget looks, not what the skin leaves to the shader.
    if let Some((skin, _)) = crate::shell::skin::drawing() {
        style = skin.dress(&style);
    }
    let colours = bw::colours_of(look.colours, &look.style, &style, &crate::shell::bar::palette_now(), crate::shell::bar::wallpaper_accent());
    let wm = metrics_for(&style, g.ch, g.scale);
    (Look { style, colours: dressed(colours), widgets: Vec::new() }, wm)
}

fn text_weight(style: &BarStyle) -> Weight {
    if style.font == bs::Font::Mono { Weight::Mono } else { Weight::Normal }
}

fn say(style: &BarStyle, s: &str) -> String {
    if style.lowercase { s.to_lowercase() } else { s.to_string() }
}

/// A widget that is a button of its own: it lights under the pointer and has an open state.
pub(crate) fn button_like(kind: WKind) -> bool {
    matches!(
        kind,
        WKind::Clock | WKind::Media | WKind::Sysmon | WKind::Keyboard | WKind::QuickSettings | WKind::Actions | WKind::Power | WKind::Custom | WKind::Status | WKind::Logo | WKind::FocusedTitle
            | WKind::Weather | WKind::Dashboard | WKind::Notifications
    )
}

/// Glyphs of the system icon font, present in both Segoe Fluent Icons and Segoe MDL2 Assets.
mod glyph {
    pub const MUSIC: &str = "\u{E8D6}";
    pub const PLAY: &str = "\u{E768}";
    pub const PAUSE: &str = "\u{E769}";
    pub const VOLUME: &str = "\u{E767}";
    pub const MUTE: &str = "\u{E74F}";
    pub const WIFI: &str = "\u{E701}";
    pub const BLUETOOTH: &str = "\u{E702}";
    pub const POWER: &str = "\u{E7E8}";
    pub const ACTIONS: &str = "\u{ECA5}";
    /// Battery 0..10 by tenths, and charging.
    pub fn battery(percent: u8, charging: bool) -> String {
        let step = (u32::from(percent.min(100)) + 5) / 10;
        char::from_u32(if charging { 0xEBAB } else { 0xEBA0 } + step).map(String::from).unwrap_or_default()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ink {
    Fg,
    Muted,
    Accent,
}

/// One piece of a widget's content: measured and drawn by the same list.
#[derive(Clone)]
enum Part {
    Text(String, Ink),
    Glyph(String, Ink),
    /// A reading kept at the width of its widest value, so the bar does not jump.
    Fixed(String, &'static str, Ink),
    /// An icon by its name in the drawers' set.
    Named(String, Ink),
    /// The picture of what is playing.
    Cover,
    /// The five bars that say something plays.
    Beat(bool),
    Gap(i32),
}

/// What one widget shows, as parts. Readouts with no data show the canvas's dashes.
fn parts(look: &Look, w: &Widget, data: &crate::shell::bar_data::Data, m: &Metrics) -> Vec<Part> {
    use crate::shell::bar_data::Data;
    let s = &look.style;
    let text = s.icons == Icons::Text;
    let mono = s.font == bs::Font::Mono;
    let gap = (m.font * 0.35).round() as i32;
    let wide = (m.font * 0.8).round() as i32;
    let reading = |r: bw::Reading, template: &'static str| match r {
        bw::Reading::Value(v) => Part::Fixed(v, template, Ink::Fg),
        bw::Reading::NoData => Part::Fixed(bw::dashes(template, mono), template, Ink::Muted),
    };
    let _ = Data::default;
    match w.kind {
        WKind::Clock if w.on_off("date") => vec![Part::Text(date(), Ink::Muted), Part::Gap(wide), Part::Text(shown(), Ink::Fg)],
        WKind::Clock => vec![Part::Text(shown(), Ink::Fg)],
        WKind::Weather => {
            let sky = crate::shell::frame::sys_link::weather();
            let (icon, temp, words) = sky.map_or(("cloud".into(), "\u{2014}".into(), String::new()), |s| (s.icon, format!("{:.0}\u{b0}", s.temp), s.description));
            let mut v = vec![Part::Named(icon, Ink::Accent), Part::Gap(gap), Part::Text(temp, Ink::Fg)];
            if w.on_off("text") && !words.is_empty() {
                v.extend([Part::Gap(gap), Part::Text(words, Ink::Muted)]);
            }
            v
        }
        WKind::Dashboard => {
            let mut v = vec![Part::Named("dashboard".into(), Ink::Fg)];
            if w.on_off("text") {
                v.extend([Part::Gap(gap), Part::Text("Dashboard".into(), Ink::Fg)]);
            }
            v
        }
        WKind::Notifications => {
            let n = crate::shell::frame::notifs::list().iter().filter(|n| !n.leaving).count();
            let mut v = vec![Part::Named("notifications".into(), if n > 0 { Ink::Accent } else { Ink::Fg })];
            if n > 0 {
                v.extend([Part::Gap(gap), Part::Text(n.to_string(), Ink::Fg)]);
            }
            v
        }
        WKind::Media => match &data.media {
            // Nothing is playing: the widget steps aside.
            Some(None) => vec![],
            None => vec![Part::Glyph(glyph::MUSIC.into(), Ink::Muted), Part::Gap(gap), Part::Text("\u{2014}".into(), Ink::Muted)],
            Some(Some(md)) => {
                let cut = |t: &str, n: usize| {
                    if t.chars().count() > n { format!("{}\u{2026}", t.chars().take(n).collect::<String>()) } else { t.to_string() }
                };
                let mut v = vec![];
                if w.on_off("cover") {
                    v.extend([Part::Cover, Part::Gap(gap)]);
                } else if text {
                    v.push(Part::Text("\u{266A} ".into(), Ink::Muted));
                } else {
                    v.extend([Part::Glyph(glyph::MUSIC.into(), Ink::Muted), Part::Gap(gap)]);
                }
                match w.option("text").as_str() {
                    "none" => {}
                    "title" => v.push(Part::Text(cut(if md.title.is_empty() { &md.artist } else { &md.title }, 36), Ink::Fg)),
                    _ => {
                        v.push(Part::Text(cut(&md.artist, 28), Ink::Fg));
                        if !md.title.is_empty() {
                            v.push(Part::Text(format!(" \u{2014} {}", cut(&md.title, 36)), Ink::Muted));
                        }
                    }
                }
                v.push(Part::Gap(gap));
                if own_skin().is_some() {
                    v.extend([Part::Beat(md.playing), Part::Gap(gap)]);
                }
                if text {
                    v.push(Part::Text(if md.playing { "[ \u{2016} ]".into() } else { "[ \u{25B6} ]".into() }, Ink::Fg));
                } else {
                    v.push(Part::Glyph(if md.playing { glyph::PAUSE } else { glyph::PLAY }.into(), Ink::Fg));
                }
                v
            }
        },
        WKind::Sysmon => {
            let all = [("cpu", "CPU ", bw::percent(data.cpu), "100%"), ("ram", "RAM ", bw::percent(data.ram), "100%"), ("net", "\u{2193} ", bw::rate(data.down), "999 KB/s")];
            let mut v = vec![];
            for (key, name, now, widest) in all.into_iter().filter(|a| w.on_off(a.0)) {
                if !v.is_empty() {
                    v.push(Part::Gap(wide));
                }
                let _ = key;
                v.extend([Part::Text(name.into(), Ink::Muted), reading(now, widest)]);
            }
            v
        }
        WKind::Keyboard => {
            let mut v = vec![];
            if text {
                v.push(Part::Text("kbd ".into(), Ink::Muted));
            }
            v.push(match &data.layout {
                Some(l) => Part::Fixed(l.clone(), "EN", Ink::Fg),
                None => Part::Fixed(bw::dashes("EN", mono), "EN", Ink::Muted),
            });
            v
        }
        WKind::QuickSettings => {
            let battery = data.battery.flatten();
            if text {
                let mut v = vec![Part::Text("vol ".into(), Ink::Muted)];
                v.push(match data.volume {
                    Some((p, false)) => Part::Fixed(format!("{p}%"), "100%", Ink::Fg),
                    Some((_, true)) => Part::Fixed("mute".into(), "100%", Ink::Fg),
                    None => Part::Fixed(bw::dashes("100%", true), "100%", Ink::Muted),
                });
                if let Some(Some(on)) = data.wifi {
                    v.extend([Part::Gap(wide), Part::Text("wifi ".into(), Ink::Muted)]);
                    let name = data.network.clone().flatten().filter(|_| on).unwrap_or_else(|| if on { "on".into() } else { "off".into() });
                    v.push(Part::Text(name, Ink::Fg));
                }
                if let Some(Some(on)) = data.bluetooth {
                    v.extend([Part::Gap(wide), Part::Text("bt ".into(), Ink::Muted), Part::Text(if on { "on" } else { "off" }.into(), Ink::Fg)]);
                }
                if let Some(b) = battery {
                    v.extend([Part::Gap(wide), Part::Text("bat ".into(), Ink::Muted), Part::Text(format!("{}%", b.percent), Ink::Fg)]);
                }
                return v;
            }
            let ink = |known: bool| if known { Ink::Fg } else { Ink::Muted };
            let mut v = vec![Part::Glyph(
                if data.volume.is_some_and(|(_, muted)| muted) { glyph::MUTE } else { glyph::VOLUME }.into(),
                ink(data.volume.is_some()),
            )];
            if let Some(Some(on)) = data.wifi {
                v.extend([Part::Gap(gap), Part::Glyph(glyph::WIFI.into(), if on { Ink::Fg } else { Ink::Muted })]);
            }
            if let Some(Some(on)) = data.bluetooth {
                v.extend([Part::Gap(gap), Part::Glyph(glyph::BLUETOOTH.into(), if on { Ink::Fg } else { Ink::Muted })]);
            }
            if let Some(b) = battery {
                v.extend([Part::Gap(gap), Part::Glyph(glyph::battery(b.percent, b.charging), Ink::Fg), Part::Gap(gap / 2)]);
                v.push(Part::Text(format!("{}%", b.percent), Ink::Fg));
            }
            v
        }
        // Network, Bluetooth, battery: three cells, each the door of its own panel.
        WKind::Status => {
            let on = |r: Option<Option<bool>>| if r.flatten().unwrap_or(false) { Ink::Fg } else { Ink::Muted };
            let battery = data.battery.flatten();
            if text {
                return vec![Part::Text("net".into(), on(data.wifi)), Part::Gap(gap), Part::Text("bt".into(), on(data.bluetooth)), Part::Gap(gap), Part::Text("bat".into(), Ink::Fg)];
            }
            let (percent, charging, ink) = battery.map_or((100, false, Ink::Muted), |b| (b.percent, b.charging, Ink::Fg));
            vec![
                Part::Glyph(glyph::WIFI.into(), on(data.wifi)),
                Part::Gap(gap),
                Part::Glyph(glyph::BLUETOOTH.into(), on(data.bluetooth)),
                Part::Gap(gap),
                Part::Glyph(glyph::battery(percent, charging), ink),
            ]
        }
        WKind::Logo => {
            let mut v = if text { vec![Part::Text("win".into(), Ink::Accent)] } else { vec![Part::Glyph(APPS.into(), Ink::Accent)] };
            if w.on_off("text") {
                v.extend([Part::Gap(gap), Part::Text("Programs".into(), Ink::Fg)]);
            }
            v
        }
        WKind::FocusedTitle => {
            let t = lock(&TITLE);
            let t = t.trim();
            vec![Part::Text(if t.is_empty() { "Desktop".into() } else { t.chars().take(32).collect() }, Ink::Fg)]
        }
        WKind::Actions => {
            if text { vec![Part::Text("niri".into(), Ink::Accent)] } else { vec![Part::Glyph(glyph::ACTIONS.into(), Ink::Fg)] }
        }
        WKind::Power => {
            if text { vec![Part::Text("\u{23FB}".into(), Ink::Fg)] } else { vec![Part::Glyph(glyph::POWER.into(), Ink::Fg)] }
        }
        WKind::Custom => {
            let mut v = vec![];
            if !w.icon.is_empty() {
                v.push(Part::Glyph(w.icon.clone(), Ink::Fg));
            }
            if !w.label.is_empty() {
                if !v.is_empty() {
                    v.push(Part::Gap(gap));
                }
                v.push(Part::Text(w.label.clone(), Ink::Fg));
            }
            if v.is_empty() {
                v.push(if text { Part::Text("run".into(), Ink::Fg) } else { Part::Glyph(APPS.into(), Ink::Fg) });
            }
            v
        }
        _ => vec![],
    }
}

fn part_width(kit: &Kit, look: &Look, m: &Metrics, p: &Part) -> i32 {
    let tw = text_weight(&look.style);
    match p {
        Part::Text(s, _) => text_width(kit, &say(&look.style, s), m.font, tw).ceil() as i32,
        Part::Glyph(s, _) => text_width(kit, s, m.font, Weight::Icon).ceil() as i32,
        Part::Fixed(s, t, _) => {
            text_width(kit, &say(&look.style, s), m.font, tw).max(text_width(kit, &say(&look.style, t), m.font, tw)).ceil() as i32
        }
        Part::Named(..) => (m.font * 1.25).round() as i32,
        Part::Cover => m.icon,
        Part::Beat(_) => (m.font * 1.35).round() as i32,
        Part::Gap(px) => *px,
    }
}

/// One widget, placed: what it is, where it stands, and its parts.
struct Item {
    /// This widget's own look and the metrics it gives: the shell's tokens with its overrides.
    look: Look,
    m: Metrics,
    index: usize,
    kind: WKind,
    zone: WZone,
    width: i32,
    parts: Vec<Part>,
    /// Not zero: this is a zone's "+N" pill, and these are the widgets (bit `i` is the edge's
    /// `i`th) waiting behind it. shortcut: the first 64 widgets of an edge; a list when one holds more.
    more: u64,
    /// A Tasks widget: its folded tasks, its settings and how many of them stand after the cut.
    tasks: Vec<crate::model::tasks::Task>,
    tset: crate::model::tasks::Settings,
    shown: usize,
    /// The zone is short: this Tasks widget's titles gave way to icons (all at once).
    collapsed: bool,
}

/// One walk's result: every widget's rectangle, the spots inside the built-in ones, the
/// dying pills and the ladder's step.
struct Laid {
    items: Vec<(Item, RECT)>,
    inner: Vec<Spot>,
    dying: Vec<(RECT, Pill)>,
    step: usize,
}

/// What the model's one slot function needs of the Amber metrics: the band's measures, and a
/// style's own `gap` when it sets one (zero: the bar's rule, the pills and the marks an `air` apart,
/// the rest half a band).
struct Measure<'a> {
    look: &'a Look,
    g: &'a Geo,
    m: &'a Metrics,
    kit: &'a Kit,
}

impl TextMeasurer for Measure<'_> {
    fn width(&self, text: &str) -> f32 {
        text_width(self.kit, &say(&self.look.style, text), self.m.font, text_weight(&self.look.style)).ceil()
    }
    fn line(&self) -> f32 {
        self.g.ch as f32
    }
    fn icon(&self) -> f32 {
        self.m.icon as f32
    }
    fn air(&self) -> f32 {
        self.m.air as f32
    }
    fn pad(&self) -> f32 {
        self.g.pad as f32
    }
    fn gap(&self, _a: WKind, _b: WKind) -> Option<f32> {
        if let Some(skin) = own_skin() {
            return Some(crate::shell::dress::between(skin, self.look.style.gap as f32, self.g.scale).round());
        }
        (self.look.style.gap > 0).then(|| (self.look.style.gap as f32 * self.g.scale).round())
    }
}

#[allow(clippy::too_many_arguments)]
fn lay_out(
    kit: &Kit,
    look: &Look,
    g: &Geo,
    m: &Metrics,
    edge: Edge,
    snap: &BarSnapshot,
    data: &crate::shell::bar_data::Data,
    (key, device, primary): (&str, &str, bool),
) -> Laid {
    let side = edge.1;
    let v = g.v;
    let sample = sampled(edge.0);
    let deaf = DEAF.load(Ordering::Relaxed) || sample;
    let w_total = g.x_right + g.pad + g.inset;
    // Who stands here, in zone order and list order.
    let mut items: Vec<Item> = Vec::new();
    let eligible = if look.widgets.iter().any(|w| w.kind == WKind::Tasks && w.enabled) {
        crate::shell::task_windows::eligible()
    } else {
        crate::shell::task_windows::unused();
        Vec::new()
    };
    for (index, w) in look.widgets.iter().enumerate() {
        if !w.enabled || !w.monitors.includes(key, device, primary) {
            continue;
        }
        if (w.kind == WKind::Deaf && !deaf) || (w.kind == WKind::Shelf && snap.shelf.is_none()) {
            continue;
        }
        // The widget's own look: every measure and brush below reads it, not the shell's tokens.
        let (wl, wm) = own_look(look, w, g, m);
        let parts = parts(&wl, w, data, &wm);
        if button_like(w.kind) && parts.is_empty() {
            continue;
        }
        let tset = w.task_settings();
        let mut tasks = if w.kind == WKind::Tasks { crate::model::tasks::fold(&snap.tasks, &eligible, &tset, snap.monitor) } else { Vec::new() };
        if sample && tasks.is_empty() && w.kind == WKind::Tasks {
            tasks = snap.pills.iter().flat_map(|p| &p.columns).take(3).enumerate().map(|(i, p)| sample_task(i, p)).collect();
        }
        // The model knows no focus for a window it does not manage: the foreground says.
        if w.kind == WKind::Tasks && !sample {
            let front = crate::shell::task_windows::foreground();
            for t in tasks.iter_mut().filter(|t| !t.managed()) {
                t.focused = t.windows.first().is_some_and(|w| w.id == front);
            }
        }
        let width = match w.kind {
            WKind::Workspaces | WKind::Floats | WKind::Tasks => 0,
            // The clock stands as hours over minutes; every other widget on a column is its glyph.
            WKind::Clock if v => (2 + w.on_off("date") as i32) * (line_v(&wm) + wm.air) - wm.air,
            // Its three cells, one under another.
            WKind::Status if v => 3 * wm.icon + 2 * wm.air,
            _ if v => wm.icon,
            WKind::Layer | WKind::Deaf => wm.icon,
            WKind::Shelf => shelf_width_styled(kit, &wl, snap.shelf.map_or(0, |s| s.count), &wm, g.ch),
            _ => parts.iter().map(|p| part_width(kit, &wl, &wm, p)).sum(),
        };
        items.push(Item { look: wl, m: wm, index, kind: w.kind, zone: w.zone, width, parts, more: 0, tasks, tset, shown: 0, collapsed: false });
    }
    items.sort_by_key(|i| i.zone);
    // The pills are drawn as one set: the first Workspaces widget's look is theirs, and only theirs;
    // every other item, and the band's spacing, keeps its own (the shell's) look and metrics.
    let (ws_look, ws_m) = items.iter().find(|i| i.kind == WKind::Workspaces).map_or((look.clone(), *m), |i| (i.look.clone(), i.m));

    // **The ladder and the zones' placement** are the model's (`shell_slots::edge_slots`).
    let ws_w = |step: usize| (width_at_step(kit, &snap.pills, step, &ws_m, &ws_look, v) - ws_m.air).max(0) as f32;
    // Each Tray widget's own icons, by its own mode (`tray_place::Tray::place_in`).
    let tray_of = |index: usize| crate::shell::frame::tray_link::shown(look.widgets.get(index).and_then(|w| w.tray_mode).unwrap_or_default());
    let n_floats = if items.iter().any(|i| i.kind == WKind::Floats) { snap.floats.len() } else { 0 };
    // Tasks widgets whose titles collapse to icons because their zone is short (found by a first pass).
    let collapse = std::cell::RefCell::new(Vec::<usize>::new());
    let content = |w: &Widget, _vertical: bool| -> Option<Natural> {
        let index = look.widgets.iter().position(|x| std::ptr::eq(x, w))?;
        let it = items.iter().find(|i| i.index == index)?;
        Some(match it.kind {
            WKind::Workspaces => Natural::Pills([ws_w(0), ws_w(1), ws_w(2), ws_w(3)]),
            WKind::Tasks => {
                let (along, _) = task_size(g, it, collapse.borrow().contains(&index));
                Natural::Cells { n: it.tasks.len(), cell: along as f32, air: task_air(g, it) as f32 }
            }
            WKind::Floats => Natural::Cells { n: n_floats, cell: it.m.icon as f32, air: it.m.air as f32 },
            // The icons and the chevron after them.
            WKind::Tray => Natural::Cells { n: tray_of(index).len() + 1, cell: it.m.icon as f32, air: it.m.air as f32 },
            _ => Natural::Len(it.width as f32),
        })
    };
    // The band's box on the picture, an `inset` in off the window's ends.
    let rect = if v {
        Box2::new(g.top as f32, g.inset as f32, g.bottom as f32, (w_total - g.inset) as f32)
    } else {
        Box2::new(g.inset as f32, g.top as f32, (w_total - g.inset) as f32, g.bottom as f32)
    };
    let which = WhichMonitor { key, device, primary };
    let place = || edge_slots(side, rect, &look.widgets, &Measure { look, g, m, kit }, which, &content);
    let mut laid_slots = place();
    // **Overflow, first step**: a Tasks widget with titles that is cut gives every title up before any task goes.
    let cut: Vec<usize> = laid_slots
        .iter()
        .filter(|s| s.more.is_empty())
        .filter_map(|s| {
            let i = items.iter().find(|i| i.index == s.index)?;
            (i.kind == WKind::Tasks && !v && i.tset.label == crate::model::tasks::Label::IconTitle && s.floats < i.tasks.len()).then_some(s.index)
        })
        .collect();
    if !cut.is_empty() {
        *collapse.borrow_mut() = cut;
        laid_slots = place();
    }
    let collapsed = collapse.borrow().clone();
    // The widgets that did not fit stand behind their zone's "+N" pill, which is an item of its own.
    items = laid_slots
        .iter()
        .map(|s| {
            if s.more.is_empty() {
                let at = items.iter().position(|i| i.index == s.index).expect("a slot of a widget laid out");
                let mut it = items.remove(at);
                it.collapsed = collapsed.contains(&it.index);
                return it;
            }
            let text = format!("+{}", s.more.len());
            let width = (if v { s.at.b - s.at.t } else { s.at.r - s.at.l }) as i32;
            let more = s.more.iter().filter(|&&i| i < 64).fold(0u64, |a, &i| a | 1 << i);
            Item { look: Look { widgets: Vec::new(), ..look.clone() }, m: *m, index: s.index, kind: WKind::Custom, zone: s.zone, width, parts: vec![Part::Text(text, Ink::Fg)], more, tasks: Vec::new(), tset: Default::default(), shown: 0, collapsed: false }
        })
        .collect();
    let step = laid_slots.first().map_or(0, |s| s.step);
    let widths: Vec<i32> = laid_slots.iter().map(|s| if v { s.at.b - s.at.t } else { s.at.r - s.at.l } as i32).collect();
    let target: Vec<i32> = laid_slots.iter().map(|s| if v { s.at.t } else { s.at.l } as i32).collect();
    let counts: Vec<usize> = laid_slots.iter().map(|s| s.floats).collect();
    let rider = Rider::Mirror(snap.motion);
    let xs: Vec<i32> = with_anim(edge, |anim| {
        let first = anim.slots.is_empty();
        let mut kept: Vec<(usize, Tween<1>)> = Vec::new();
        let xs = items
            .iter()
            .zip(&target)
            .map(|(it, &t)| {
                let mut s = anim
                    .slots
                    .iter()
                    .position(|(k, _)| *k == it.index)
                    .map(|p| anim.slots.remove(p).1)
                    .unwrap_or_else(|| Tween::new([t as f32], [t as f32], motion::curve(rider)));
                if first || motion::reduced() {
                    s = Tween::new([t as f32], [t as f32], motion::curve(rider));
                }
                retarget_width(&mut s, t as f32, rider);
                let x = s.pos()[0].round() as i32;
                kept.push((it.index, s));
                x
            })
            .collect();
        anim.slots = kept;
        xs
    });

    let (top, bottom) = (g.top, g.bottom);
    let icon_top = |m: &Metrics| top + m.air / 2 + ((bottom - top - m.air) - m.icon).max(0) / 2;
    // A glyph's square `a` along the edge, centred across it.
    let sq = |m: &Metrics, a: i32| cell(v, a, a + m.icon, icon_top(m), icon_top(m) + m.icon);
    let mut inner = Vec::new();
    let mut dying = Vec::new();
    let mut placed = Vec::new();
    for (((mut it, x), width), shown) in items.into_iter().zip(xs).zip(widths).zip(counts) {
        let at = cell(v, x, x + width, top, bottom);
        if it.kind == WKind::Tasks {
            // Short of room, the last cell is the "+N" pill and the tasks before it are the first ones.
            it.shown = if shown < it.tasks.len() { shown.saturating_sub(1) } else { it.tasks.len() };
        }
        match it.kind {
            WKind::Tasks => {
                let (along, across) = task_size(g, &it, it.collapsed);
                let y = top + (bottom - top - across) / 2;
                let air = task_air(g, &it);
                crate::shell::task_windows::publish(&it.tasks, &it.tset);
                for (i, t) in it.tasks[..it.shown].iter().enumerate() {
                    use crate::model::tasks as mt;
                    let a = x + i as i32 * (along + air);
                    let s = &it.tset;
                    let preview = if s.on_group == mt::OnGroup::Panel && s.preview == mt::Preview::None { mt::Preview::Groups } else { s.preview };
                    inner.push(Spot::Task {
                        at: cell(v, a, a + along, y, y + across),
                        face: face_of(t, s, it.index),
                        many: t.windows.len() > 1,
                        request: mt::press(t, s),
                        new: mt::middle(t, s),
                        up: mt::turned(t, s, true),
                        down: mt::turned(t, s, false),
                        key: t.panel_key(preview),
                        ident: t.ident(),
                    });
                }
                if it.shown < it.tasks.len() {
                    let a = x + it.shown as i32 * (along + air);
                    inner.push(Spot::TasksMore { at: cell(v, a, a + along, y, y + across), shown: it.shown });
                }
            }
            WKind::Workspaces => {
                let (spots, d) = lay_pills(kit, edge, snap, x, step, top + ws_m.air / 2, bottom - ws_m.air / 2, &ws_m, &ws_look, v);
                inner.extend(spots);
                dying = d;
            }
            WKind::Floats => {
                let active = snap.pills.iter().position(|p| p.active).unwrap_or(0);
                let m = &it.m;
                let mut fx = x;
                for (id, _) in &snap.floats[snap.floats.len() - shown..] {
                    inner.push(Spot::Float {
                        at: sq(m, fx),
                        ws: active,
                        window: *id,
                    });
                    fx += m.icon + m.air;
                }
            }
            WKind::Layer => inner.push(Spot::Indicator { at: sq(&it.m, x) }),
            WKind::Deaf => inner.push(Spot::Deaf { at: sq(&it.m, x) }),
            WKind::Shelf => inner.push(Spot::Shelf { at }),
            WKind::Tray => {
                let m = &it.m;
                let tray = tray_of(it.index);
                let icons = shown.saturating_sub(1).min(tray.len());
                // The chevron on the side facing the band's middle, as Windows keeps it at the
                // tray's start when the tray stands at the bar's right (or bottom) end.
                let first = x + width / 2 >= w_total / 2;
                let mut tx = x;
                if shown > 0 && first {
                    inner.push(Spot::Curtain { at: sq(m, tx) });
                    tx += m.icon + m.air;
                }
                for item in &tray[tray.len() - icons..] {
                    inner.push(Spot::Tray { at: sq(m, tx), key: item.key });
                    tx += m.icon + m.air;
                }
                if shown > 0 && !first {
                    inner.push(Spot::Curtain { at: sq(m, tx) });
                }
            }
            _ => {}
        }
        placed.push((it, at));
    }
    // Something moved and has not arrived: the frame loop keeps running.
    if lock(&ANIM).iter().find(|(mo, _)| *mo == edge).is_some_and(|(_, a)| {
        a.pills.iter().any(|p| !p.width.settled())
            || a.stripe.as_ref().is_some_and(|s| !s.settled())
            || a.hovers.iter().any(|(_, s)| !s.settled())
            || a.slots.iter().any(|(_, s)| !s.settled())
            || a.tasks.iter().any(|(_, t)| !t.clone().all().iter().all(|s| s.settled()))
            || a.layer.as_ref().is_some_and(|s| !s.settled())
    }) {
        BAR_ANIMATING.store(true, Ordering::Relaxed);
    }
    Laid { items: placed, inner, dying, step }
}

/// **The pills, left to right from `x0`**, each at its own spring's width - the second
/// half of the old walk, unchanged but for its origin.
#[allow(clippy::too_many_arguments)]
fn lay_pills(
    kit: &Kit,
    monitor: Edge,
    snap: &BarSnapshot,
    x0: i32,
    step: usize,
    top: i32,
    bottom: i32,
    m: &Metrics,
    look: &Look,
    v: bool,
) -> (Vec<Spot>, Vec<(RECT, Pill)>) {
    let mut out = Vec::new();
    let rider = Rider::Mirror(snap.motion);
    let (alive, dying) = with_anim(monitor, |anim| {
        reconcile_pills(kit, anim, snap, step, m, rider, look, v);

        let mut x = x0 as f32;
        let mut alive: Vec<(RECT, usize)> = Vec::new();
        let mut dying: Vec<(RECT, Pill)> = Vec::new();
        let mut stripe_target: Option<[f32; 2]> = None;
        let mut ws = 0usize;
        for p in anim.pills.iter() {
            let w = p.width.pos()[0].max(0.0);
            let at = cell(v, x.round() as i32, (x + w).round() as i32, top, bottom);
            if p.dying {
                dying.push((at, p.pill.clone()));
            } else {
                if p.pill.active {
                    stripe_target = Some([x, w]);
                }
                alive.push((at, ws));
                ws += 1;
            }
            x += w + m.air as f32;
        }
        if let Some([x, w]) = stripe_target {
            match anim.stripe.as_mut() {
                Some(s) => {
                    let (l, r) = s.target();
                    if (l - x).abs() > 0.5 || (r - (x + w)).abs() > 0.5 {
                        if motion::reduced() {
                            s.snap(x, x + w);
                        } else {
                            s.aim(x, x + w, motion::anim_scale());
                        }
                    }
                }
                None => anim.stripe = Some(Span::new(x, x + w)),
            }
        }
        (alive, dying)
    });

    for (at, ws) in alive {
        out.push(Spot::Workspace { at, ws });
        let pill = &snap.pills[ws];
        if v {
            // Under the number, one icon to a column, centred across the pill.
            let mut cy = at.top + pill_pad_v(m) + label_h(m) + m.air;
            let cx = (at.left + at.right - m.icon) / 2;
            for (col, pip) in pill.columns.iter().take(shown_columns(pill, step)).enumerate() {
                out.push(Spot::Column { at: RECT { left: cx, top: cy, right: cx + m.icon, bottom: cy + m.icon }, ws, col, window: window_of(pip) });
                cy += m.icon + m.air;
            }
            continue;
        }
        // The columns stand after the label, and this is the arithmetic the label is
        // drawn with - one expression, so the icon and the click share it.
        let mut cx = at.left + m.pad + text_width(kit, &say(&look.style, &pill.label), m.font, text_weight(&look.style)).ceil() as i32 + m.air;
        for (col, pip) in pill.columns.iter().take(shown_columns(pill, step)).enumerate() {
            let pw = pip_width(pip, m);
            out.push(Spot::Column { at: RECT { left: cx, top, right: cx + pw, bottom }, ws, col, window: window_of(pip) });
            cx += pw + m.air;
        }
    }
    (out, dying)
}

/// The plank under an open content drag and under a bar with no snapshot yet: the style's
/// background over the whole window, whatever the shape.
fn paint_plank(kit: &Kit, look: &Look, side: Side, w: i32, h: i32, alpha: f32) {
    // A skin makes its own band.
    if crate::shell::skin::drawing().is_some() {
        return;
    }
    let (bw, bh) = if matches!(side, Side::Left | Side::Right) { (h, w) } else { (w, h) };
    kit.fill_rect(0.0, 0.0, bw as f32, bh as f32, look.colours.background, alpha);
    if look.style.hairline {
        // On the side facing the desktop.
        let (x, y, lw, lh) = match side {
            Side::Top => (0, h - 1, w, 1),
            Side::Bottom => (0, 0, w, 1),
            Side::Left => (h - 1, 0, 1, w),
            Side::Right => (0, 0, 1, w),
        };
        kit.fill_rect(x as f32, y as f32, lw as f32, lh as f32, look.colours.stroke, 1.0);
    }
}

/// The rectangles a shape of capsules stands in: one bar, one per zone, or one per widget.
fn capsules(look: &Look, g: &Geo, w: i32, items: &[(Item, RECT)]) -> Vec<RECT> {
    let band = |a: i32, b: i32| RECT { left: a, top: g.top, right: b, bottom: g.bottom };
    match look.style.shape {
        Shape::Plank => vec![band(0, w)],
        Shape::Floating => vec![band(g.inset, w - g.inset)],
        Shape::Islands => [WZone::Left, WZone::Center, WZone::Right]
            .iter()
            .filter_map(|z| {
                items.iter().filter(|(it, _)| it.zone == *z).fold(None, |acc: Option<(i32, i32)>, (_, at)| {
                    Some(acc.map_or((at.left, at.right), |(a, b)| (a.min(at.left), b.max(at.right))))
                })
            })
            .map(|(a, b)| band(a - g.pad, b + g.pad))
            .collect(),
        Shape::Rail => items.iter().filter(|(_, at)| at.right > at.left).map(|(_, at)| band(at.left - g.pad, at.right + g.pad)).collect(),
    }
}

/// Each monitor's window region as last asked (`None`: the whole window), and whether the
/// bar's thread has applied it.
static REGIONS: Mutex<Vec<(MonitorId, Option<Vec<RECT>>, i32, bool)>> = Mutex::new(Vec::new());

/// A monitor's region is no longer asked for (its bar is gone), or none is.
pub(crate) fn forget_region(monitor: MonitorId) {
    lock(&REGIONS).retain(|(m, ..)| *m != monitor);
}

pub(crate) fn forget_regions() {
    lock(&REGIONS).clear();
}

/// The minute crossed: the clock reads the system's time again.
pub(crate) fn tick_clock() {
    *lock(&SHOWN) = clock();
}

fn want_region(monitor: MonitorId, rects: Option<Vec<RECT>>, radius: i32) {
    let mut r = lock(&REGIONS);
    match r.iter_mut().find(|(m, ..)| *m == monitor) {
        Some(slot) if slot.1 == rects && slot.2 == radius => return,
        Some(slot) => *slot = (monitor, rects, radius, false),
        None if rects.is_none() => return,
        None => r.push((monitor, rects, radius, false)),
    }
    drop(r);
    overlay::wake();
}

/// The regions asked for since the last call, applied to the windows - on the bar's thread.
pub(crate) fn apply_regions() {
    use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRoundRectRgn, DeleteObject, SetWindowRgn, HRGN, RGN_OR};
    let pending: Vec<(MonitorId, Option<Vec<RECT>>, i32)> = lock(&REGIONS)
        .iter_mut()
        .filter(|(.., done)| !*done)
        .map(|slot| {
            slot.3 = true;
            (slot.0, slot.1.clone(), slot.2)
        })
        .collect();
    for (monitor, rects, radius) in pending {
        let Some(h) = crate::shell::bar::catcher(monitor) else { continue };
        unsafe {
            let region = rects.map(|rs| {
                let all = CreateRoundRectRgn(0, 0, 0, 0, 0, 0);
                for r in rs {
                    let one = CreateRoundRectRgn(r.left, r.top, r.right + 1, r.bottom + 1, radius * 2, radius * 2);
                    CombineRgn(Some(all), Some(all), Some(one), RGN_OR);
                    let _ = DeleteObject(one.into());
                }
                all
            });
            // The system owns a region once it is set; it is not deleted here.
            SetWindowRgn(hwnd(h), region.map(|r: HRGN| r), true);
        }
    }
}

/// **The bar's own backdrop, by shape**: a plank edge to edge with its hairline (A's,
/// exactly), one floating bar, a capsule per zone, or a capsule per widget - each under a
/// soft shadow when the style asks for one.
#[allow(clippy::too_many_arguments)]
fn paint_backdrop(kit: &Kit, look: &Look, g: &Geo, _m: &Metrics, w: i32, h: i32, items: &[(Item, RECT)], alpha: f32) {
    let s = &look.style;
    let c = &look.colours;
    let r = s.radius as f32 * g.scale;
    let capsule = |x0: i32, x1: i32| {
        let (x, y, cw, ch) = (x0 as f32, g.top as f32, (x1 - x0) as f32, g.ch as f32);
        if s.shadow {
            kit.shadow(x, y, cw, ch, r, 6.0 * g.scale, (0.0, 2.0 * g.scale), 0x00_00_00, 0.35);
        }
        kit.fill_round_rect(x, y, cw, ch, r, c.background, alpha);
    };
    match s.shape {
        Shape::Plank => paint_plank(kit, look, Side::Top, w, h, alpha),
        Shape::Floating => capsule(g.inset, w - g.inset),
        Shape::Islands => {
            for z in [WZone::Left, WZone::Center, WZone::Right] {
                let span = items.iter().filter(|(it, _)| it.zone == z).fold(None, |acc: Option<(i32, i32)>, (_, at)| {
                    Some(acc.map_or((at.left, at.right), |(a, b)| (a.min(at.left), b.max(at.right))))
                });
                if let Some((a, b)) = span {
                    capsule(a - g.pad, b + g.pad);
                }
            }
        }
        Shape::Rail => {
            for (_, at) in items.iter().filter(|(_, at)| at.right > at.left) {
                capsule(at.left - g.pad, at.right + g.pad);
            }
        }
    }
}

/// The box a button-like widget lights in: a little outside it along the edge, into the gap, and
/// inset across it.
fn pad_box(g: &Geo, m: &Metrics, at: RECT) -> (f32, f32, f32, f32) {
    if let Some(skin) = own_skin() {
        // The whole of the body the skin gives it.
        let pad = crate::shell::dress::air(skin) * g.scale - 2.0 * g.scale;
        let (l, t, r, b) = (at.left as f32, at.top as f32, at.right as f32, at.bottom as f32);
        return if g.v { (l, t - pad, r - l, b - t + 2.0 * pad) } else { (l - pad, t, r - l + 2.0 * pad, b - t) };
    }
    let bpad = (g.ch / 5).max(3);
    if g.v {
        ((at.left + m.air / 2) as f32, (at.top - bpad) as f32, (at.right - at.left - m.air) as f32, (at.bottom - at.top + 2 * bpad) as f32)
    } else {
        ((at.left - bpad) as f32, (at.top + m.air / 2) as f32, (at.right - at.left + 2 * bpad) as f32, (at.bottom - at.top - m.air) as f32)
    }
}

/// The corner of the tone a widget lights with: its body's under a skin of its own, never more than a half.
fn tone_radius(m: &Metrics, w: f32, h: f32) -> f32 {
    own_skin().map_or(m.radius, |k| crate::shell::dress::corner(k) * crate::shell::dress::unit()).min(w / 2.0).min(h / 2.0)
}

/// The state box of an open widget, a little outside it, into the gap, so the content never
/// moves when it lights - the clock keeps its old place to the pixel. Whether it is the accent
/// (the content then wears its on-accent ink).
fn open_box(kit: &Kit, look: &Look, g: &Geo, m: &Metrics, at: RECT) -> bool {
    let c = &look.colours;
    let (bx, by, bw_, bh) = pad_box(g, m, at);
    let mut on_accent = false;
    // On a skin its panel grows out of it: that is mark enough.
    if crate::shell::skin::drawing().is_some() {
        return false;
    }
    {
        match look.style.active {
            ActiveMark::Stripe => {
                kit.fill_round_rect(bx, by, bw_, bh, m.radius, c.surface, 1.0);
                kit.clip(bx, by + bh - m.stripe, bw_, m.stripe, || kit.fill_round_rect(bx, by, bw_, bh, m.radius, c.accent, 1.0));
            }
            ActiveMark::Fill => {
                kit.fill_round_rect(bx, by, bw_, bh, m.radius, c.accent, 1.0);
                on_accent = true;
            }
            ActiveMark::Underline => kit.fill_round_rect(bx, by, bw_, bh, m.radius, c.surface, 1.0),
        }
    }
    on_accent
}

/// One widget's own pixels: the built-in ones that are not spots of their own (the shelf,
/// the clock) and every button-like widget, over its hover or open state.
#[allow(clippy::too_many_arguments)]
/// A task's box in device pixels, `(along the edge, across it)`: the canvas's 26 DIP high, 13 wider than its
/// icon, 29 when a count stands beside it, 160 with the title. A column stacks icons only.
fn task_size(g: &Geo, it: &Item, collapsed: bool) -> (i32, i32) {
    let sc = g.scale;
    let across = (g.ch - (6.0 * sc) as i32).max(it.m.icon + 4);
    let icon = task_icon(g, it) as f32 / sc;
    let along = if g.v {
        icon + 20.0
    } else if it.tset.label == crate::model::tasks::Label::IconTitle && !collapsed {
        it.tset.item_width.map_or(160.0, |w| w as f32)
    } else if it.tset.count && counts_beside(it) && it.tasks.iter().any(|t| t.windows.len() > 1) {
        icon + 29.0
    } else {
        icon + 13.0
    };
    ((along * sc).round() as i32, across)
}

/// Whether how many windows a task has is a number beside its icon: a dock says it with its dots.
fn counts_beside(it: &Item) -> bool {
    it.tset.style != crate::model::tasks::Style::Dock
}

/// The side of a task's icon at rest, device px, as much of what was asked for as the band holds. The canvas
/// has a column's larger.
fn task_icon(g: &Geo, it: &Item) -> i32 {
    let asked = if g.v && it.tset.icon == crate::model::tasks::ICON { 24 } else { it.tset.icon };
    ((asked as f32 * g.scale) as i32).min((g.ch - ((6.0 + 2.0 * mark_room(it)) * g.scale) as i32).max(8))
}

/// How far a task's icon is lifted off its middle, DIP: a tile's foot is thin enough to lie over it, the marks of
/// the other styles stand under it.
fn mark_room(it: &Item) -> f32 {
    if it.tset.style == crate::model::tasks::Style::Tile { 0.0 } else { 2.5 }
}

/// Between two tasks, device px.
fn task_air(g: &Geo, it: &Item) -> i32 {
    it.m.air + (it.tset.spacing as f32 * g.scale) as i32
}

/// What a task is known by from one frame to the next: its program where that is what a task is, or its window;
/// in the `index`th widget of its edge, two of which may show the same one.
fn face_of(t: &crate::model::tasks::Task, s: &crate::model::tasks::Settings, index: usize) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    index.hash(&mut h);
    match (&t.exe, t.windows.iter().map(|w| w.id.0).min()) {
        (Some(e), id) if s.group == crate::model::tasks::Group::Program || id.is_none() => e.to_lowercase().hash(&mut h),
        (_, id) => id.hash(&mut h),
    }
    h.finish()
}

/// **The tasks of `it` in motion**, `step` px from one to the next: each on its way to its place, to the front,
/// under the pointer. One that is new grows in, one that is gone is gone.
fn move_tasks(edge: Edge, it: &Item, step: f32) -> Vec<TaskNow> {
    let faces: Vec<u64> = it.tasks[..it.shown].iter().map(|t| face_of(t, &it.tset, it.index)).collect();
    with_anim(edge, |anim| {
        let still = !it.tset.lively || motion::reduced() || !anim.tasks_before;
        let over = match anim.hovered {
            Some(HoverKey::Task(f)) if it.tset.zoom > 100 => faces.iter().position(|x| *x == f),
            _ => None,
        };
        let quick = Rider::Control(Language::Fast);
        let mut moving = false;
        let out = it.tasks[..it.shown]
            .iter()
            .zip(&faces)
            .enumerate()
            .map(|(i, (t, face))| {
                let grown = over.map_or(0.0, |o| [1.0, 0.45, 0.12].get(o.abs_diff(i)).copied().unwrap_or(0.0));
                let to = [i as f32 * step, t.focused as u8 as f32, grown, 1.0];
                let at = anim.tasks.iter().position(|(f, _)| f == face).unwrap_or_else(|| {
                    let new = |v: f32, to: f32| Tween::new([v], [to], motion::curve(quick));
                    let from = if still { 1.0 } else { 0.0 };
                    anim.tasks.push((*face, TaskMotion { x: new(to[0], to[0]), front: new(to[1], to[1]), grown: new(0.0, grown), here: new(from, 1.0) }));
                    anim.tasks.len() - 1
                });
                for (s, to) in anim.tasks[at].1.all().into_iter().zip(to) {
                    if still {
                        *s = Tween::new([to], [to], motion::curve(quick));
                    } else if s.target()[0] != to {
                        motion::glide(s, [to], Rider::Control(Language::Ordinary));
                    }
                    moving |= !s.settled();
                }
                let [x, front, grown, here] = anim.tasks[at].1.all().map(|s| s.pos()[0]);
                TaskNow { x, front: front.clamp(0.0, 1.0), grown: grown.clamp(0.0, 1.2), here: here.clamp(0.0, 1.2) }
            })
            .collect();
        anim.tasks_before = true;
        if anim.tasks.len() > 64 {
            anim.tasks.retain(|(f, _)| faces.contains(f));
        }
        if moving {
            BAR_ANIMATING.store(true, Ordering::Relaxed);
        }
        out
    })
}

/// The Tasks widget (spec shell-taskbar, the accepted canvas): a rounded box per task, filled
/// in the surface where the task is on the workspace on screen and in the accent where it is
/// focused, the icon, the title when asked for, the count of its windows, and the foot mark. The other
/// styles ([`crate::model::tasks::Style`]) have the same parts and other boxes and marks.
fn paint_tasks(kit: &Kit, edge: Edge, g: &Geo, it: &Item, at: RECT) {
    use crate::model::tasks::{Attention, Minimized, Style};
    let (look, m) = (&it.look, &it.m);
    let c = &look.colours;
    let (along, across) = task_size(g, it, it.collapsed);
    let y0 = g.top + (g.ch - across) / 2;
    let tw = text_weight(&look.style);
    let sc = g.scale;
    let start = if g.v { at.top } else { at.left };
    let step = along + task_air(g, it);
    if it.shown < it.tasks.len() && (if g.v { at.bottom - at.top } else { at.right - at.left }) > 0 {
        // The rest stand behind a pill of the zone's own look, in the last cell.
        let a = start + it.shown as i32 * step;
        let (x, y, w, h) = tr(g.v, a as f32, y0 as f32, along as f32, across as f32);
        let text = format!("+{}", it.tasks.len() - it.shown);
        let nw = text_width(kit, &text, m.font, tw);
        kit.fill_round_rect(x, y, w, h, m.radius, c.foreground, 0.12);
        put(kit, x + (w - nw) / 2.0, y, nw + 1.0, h, &text, m.font, tw, VAlign::Middle, c.foreground, 1.0);
    }
    let voices = if it.tset.sound { crate::shell::bar_data::current().voices } else { Vec::new() };
    let motion = move_tasks(edge, it, step as f32);
    for (t, now) in it.tasks[..it.shown].iter().zip(motion) {
        let (x, y, w, h) = tr(g.v, start as f32 + now.x, y0 as f32, along as f32, across as f32);
        let tile = it.tset.style == Style::Tile;
        // Only a tile is filled with the accent; every other style keeps the band's ink.
        let slab = tile && now.front > 0.5;
        let (ink, ground) = if slab { (c.on_accent, c.accent) } else { (c.foreground, c.background) };
        let hover = hover_amount(edge, HoverKey::Task(face_of(t, &it.tset, it.index)));
        let lift = if starts(t) {
            BAR_ANIMATING.store(true, Ordering::Relaxed);
            (pulse_t() * std::f32::consts::PI * 1.7).sin().abs()
        } else {
            0.0
        };
        let isz = task_icon(g, it);
        // The icon grows from its foot and stays on the band.
        let most = (across as f32 + 4.0 * sc) / isz as f32;
        let grow = (1.0 + (it.tset.zoom as f32 / 100.0 - 1.0) * now.grown).min(most.max(1.0)) * now.here;
        let picture = |kit: &Kit, bx: f32, by: f32, side: f32, ink: u32, up: f32| {
            let s = side * grow;
            let (cx, foot) = (bx + side / 2.0, by + side + (s - side) / 2.0 - up * 5.0 * sc);
            paint_icon(kit, &t.exe, (cx - s / 2.0).floor() as i32, (foot - s).floor() as i32, s.round() as i32, ink);
        };
        // A pin that is not running: the icon alone, no fill, no foot, no title, no count.
        if !t.running() {
            if hover > 0.001 {
                kit.fill_round_rect(x, y, w, h, m.radius, c.foreground, 0.06 * hover);
            }
            picture(kit, x + (w - isz as f32) / 2.0, y + (h - isz as f32) / 2.0 - if g.v { 0.0 } else { mark_room(it) * sc }, isz as f32, c.muted, lift);
            continue;
        }
        let lives: Vec<Live> = t.windows.iter().map(|w| crate::shell::tasks::live(w.id.0 as isize)).collect();
        let live = urgent(&lives);
        let indeterminate = matches!(live.progress, Some((Prog::Indeterminate, _)));
        if (live.flash && it.tset.attention != Attention::Still) || indeterminate {
            BAR_ANIMATING.store(true, Ordering::Relaxed);
        }
        match it.tset.style {
            Style::Tile => {
                if now.front > 0.001 {
                    kit.fill_round_rect(x, y, w, h, m.radius, c.accent, now.front);
                }
                let quiet = if t.current && !t.focused { 0.08 } else { 0.0 } + if t.focused { 0.0 } else { 0.06 * hover };
                if quiet > 0.001 {
                    kit.fill_round_rect(x, y, w, h, m.radius, c.foreground, quiet);
                }
            }
            Style::Windows | Style::Line => {
                let fill = 0.10 * now.front + 0.07 * hover;
                if fill > 0.001 {
                    kit.fill_round_rect(x, y, w, h, if it.tset.style == Style::Line { 0.0 } else { 5.0 * sc }, c.foreground, fill);
                }
            }
            Style::Dock => {}
        }
        let hop = live.flash && it.tset.attention == Attention::Bounce;
        if live.flash && it.tset.attention != Attention::Bounce {
            // A pulsing accent glow until the window is focused: 15 -> 55 % over the fill, the glow 2 -> 10 DIP.
            let f = if it.tset.attention == Attention::Still { 1.0 } else { pulse() };
            let g = (2.0 + 8.0 * f) * sc;
            for k in 1..=3 {
                let grow = g * k as f32 / 3.0;
                kit.stroke_round_rect(x - grow + g / 6.0, y - grow + g / 6.0, w + 2.0 * grow - g / 3.0, h + 2.0 * grow - g / 3.0, m.radius + grow, g / 3.0, c.accent, 0.7 * f * (1.0 - (k - 1) as f32 / 3.0));
            }
            kit.fill_round_rect(x, y, w, h, m.radius, c.accent, 0.15 + 0.4 * f);
        }
        let lift = if hop { (pulse_t() * std::f32::consts::PI * 1.2).sin().abs() } else { lift };
        let titled = !g.v && !it.collapsed && it.tset.label == crate::model::tasks::Label::IconTitle;
        let count = (it.tset.count && counts_beside(it) && t.windows.len() > 1).then(|| t.windows.len().to_string());
        let beside = titled || (count.is_some() && !g.v);
        let tx = if beside { x + 8.0 * sc } else { x + (w - isz as f32) / 2.0 };
        let iy = y + (h - isz as f32) / 2.0 - if g.v { 0.0 } else { mark_room(it) * sc };
        match (t.minimized(), it.tset.minimized) {
            (true, Minimized::Small) => {
                let small = isz as f32 * 0.68;
                picture(kit, tx + (isz as f32 - small) / 2.0, iy + (isz as f32 - small) / 2.0, small, ink, lift);
            }
            (away, _) => {
                picture(kit, tx, iy, isz as f32, ink, lift);
                if away {
                    // The icon under a 60 % veil of what it stands on.
                    let over = (isz as f32 * (grow - 1.0)).max(0.0) / 2.0;
                    kit.fill_round_rect(tx - over, iy - over, isz as f32 + 2.0 * over, isz as f32 + 2.0 * over, 3.5 * sc, ground, 0.6);
                }
            }
        }
        if let Some((side, px)) = t.windows.iter().find_map(|w| crate::shell::tasks::overlay(w.id.0 as isize)) {
            // The program's own bitmap on the icon's corner, ringed in the band.
            let d = 10.0 * sc;
            let (bx, by) = (tx + isz as f32 + 4.0 * sc - d, iy + isz as f32 + 4.0 * sc - d);
            kit.fill_round_rect(bx - 1.5 * sc, by - 1.5 * sc, d + 3.0 * sc, d + 3.0 * sc, d / 2.0 + 1.5 * sc, c.background, 1.0);
            crate::shell::frame::gfx::image(kit, &format!("overlay@{}", px.as_ptr() as usize), side, side, &px, Box2::new(bx, by, bx + d, by + d), 1.0, Some(d / 2.0));
        }
        if let Some(v) = t.exe.as_deref().and_then(|e| voices.iter().find(|v| v.is(e))).filter(|v| v.muted || v.sounding) {
            // Heard, or kept quiet: on the icon's other corner, ringed as the program's own badge is.
            let d = 11.0 * sc;
            let (bx, by) = (tx - 3.5 * sc, iy - 3.5 * sc);
            kit.fill_round_rect(bx, by, d, d, d / 2.0, ground, 1.0);
            gfx::icon_ex(kit, if v.muted { "volume_off" } else { "volume_up" }, bx + d / 2.0, by + d / 2.0, 9.0 * sc, if slab { ink } else { c.accent }, 1.0, true);
        }
        if let (true, Some(n)) = (g.v, &count) {
            // On a column the count is a badge on the icon's top right corner.
            let nw = text_width(kit, n, m.font * 0.75, tw).max(8.0 * sc);
            let (bw, bx) = (nw + 6.0 * sc, x + w - nw - 6.0 * sc - 2.0 * sc);
            kit.fill_round_rect(bx, y + 2.0 * sc, bw, 14.0 * sc, 7.0 * sc, ink, 0.16);
            put(kit, bx + 3.0 * sc, y + 2.0 * sc, nw + 1.0, 14.0 * sc, n, m.font * 0.75, tw, VAlign::Middle, ink, 1.0);
        }
        let icon_x = tx;
        let tx = tx + isz as f32 + 6.0 * sc;
        let right = x + w - 8.0 * sc;
        if let (false, Some(n)) = (g.v, &count) {
            let nw = text_width(kit, n, m.font * 0.85, tw);
            let at_x = if titled { right - nw } else { tx };
            let quiet = if slab { c.on_accent } else { c.muted };
            put(kit, at_x, y, nw + 1.0, h, n, m.font * 0.85, tw, VAlign::Middle, quiet, 1.0);
            if titled {
                task_title(kit, it, t, tx, y, (right - nw - 6.0 * sc - tx).max(0.0), h, ink, c.muted, tw);
            }
        } else if titled {
            task_title(kit, it, t, tx, y, (right - tx).max(0.0), h, ink, c.muted, tw);
        }
        if let (Some((p, v)), crate::model::tasks::ProgressStyle::Ring) = (live.progress, it.tset.progress) {
            // The ring: 2 DIP, 4 DIP outside the icon, from twelve o'clock; a quarter arc turns while it runs.
            let (cx, cy, r) = (icon_x + isz as f32 / 2.0, iy + isz as f32 / 2.0, isz as f32 / 2.0 + 2.75 * sc);
            crate::shell::frame::gfx::arc(kit, cx, cy, r, -90.0, 359.9, 2.0 * sc, ink, 0.18);
            let (from, sweep) = if p == Prog::Indeterminate { (-90.0 + 360.0 * (pulse_t() / 1.4).fract(), 90.0) } else { (-90.0, 360.0 * v) };
            crate::shell::frame::gfx::arc(kit, cx, cy, r, from, sweep.min(359.9), 2.0 * sc, progress_ink(p, slab, c), 1.0);
        }
        if let (Some((p, v)), crate::model::tasks::ProgressStyle::Bar) = (live.progress, it.tset.progress) {
            // The bar, 3 DIP at the foot over a track of the ink at 18 %, coloured by state.
            let (tl, tw_) = (x + 6.0 * sc, w - 12.0 * sc);
            let ty = y + h - if g.v { 6.0 } else { 5.0 } * sc;
            kit.fill_round_rect(tl, ty, tw_, 3.0 * sc, 1.5 * sc, ink, 0.18);
            let (from, len) = if p == Prog::Indeterminate { ((pulse_t() / 1.4).fract() * 0.7, 0.3) } else { (0.0, v) };
            kit.fill_round_rect(tl + tw_ * from, ty, tw_ * len, 3.0 * sc, 1.5 * sc, progress_ink(p, slab, c), 1.0);
            continue;
        }
        // The foot: where the task is, at the bottom (the left on a column); `long` along the edge, `thick` across.
        let foot = |off: f32, long: f32, thick: f32, rgb: u32, a: f32| {
            let (fx, fy, fw, fh) = if g.v { (x + 2.0 * sc, y + h / 2.0 + (off - long / 2.0) * sc, thick * sc, long * sc) } else { (x + w / 2.0 + (off - long / 2.0) * sc, y + h - (thick + 2.0) * sc, long * sc, thick * sc) };
            kit.fill_round_rect(fx, fy, fw, fh, thick * sc / 2.0, rgb, a);
        };
        let mark = mix(c.muted, c.accent, now.front);
        match it.tset.style {
            Style::Tile => foot(0.0, 8.0, 2.0, if slab { c.on_accent } else { c.muted }, 1.0),
            Style::Windows => foot(0.0, 6.0 + 10.0 * now.front, 3.0, mark, 1.0),
            Style::Line => foot(0.0, (along as f32 / sc - 4.0) * (0.55 + 0.25 * hover * (1.0 - now.front) + 0.45 * now.front).min(1.0), 2.0, mark, 1.0),
            Style::Dock => {
                let n = if it.tset.count { t.windows.len().min(3) } else { 1 };
                for i in 0..n {
                    let first = i == 0;
                    let off = (i as f32 - (n - 1) as f32 / 2.0) * 6.0;
                    foot(off, 4.0, 4.0, if first { mark } else { c.muted }, 1.0);
                }
            }
        }
    }
}

/// The colour of a task's progress.
fn progress_ink(p: Prog, slab: bool, c: &bs::Colours) -> u32 {
    match p {
        Prog::Error => ALARM.load(),
        Prog::Paused => paused(c),
        _ if slab => c.on_accent,
        _ => c.accent,
    }
}

/// Seconds on the one motion clock the pulse and the running segment ride; a test fixes it.
static PULSE_AT: Mutex<Option<f32>> = Mutex::new(None);

pub fn fix_pulse(seconds: Option<f32>) {
    *lock(&PULSE_AT) = seconds;
}

fn pulse_t() -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    (*lock(&PULSE_AT)).unwrap_or_else(|| START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32())
}

/// The flash's pulse, 0 to 1 and back every 1.2 s (0 at `t = 0`).
fn pulse() -> f32 {
    0.5 - 0.5 * (pulse_t() / 1.2 * std::f32::consts::TAU).cos()
}

/// The paused bar's yellow: the canvas's constant, one for a dark band and one for a light.
fn paused(c: &bs::Colours) -> u32 {
    use crate::model::settings::contrast_ratio;
    if contrast_ratio(c.background, 0xFFFFFF) > contrast_ratio(c.background, 0x000000) { 0xECD24A } else { 0x8F7200 }
}

#[allow(clippy::too_many_arguments)]
fn task_title(kit: &Kit, it: &Item, t: &crate::model::tasks::Task, x: f32, y: f32, w: f32, h: f32, ink: u32, quiet: u32, tw: Weight) {
    let title = say(&it.look.style, &t.windows[0].title);
    put(kit, x, y, w, h, &title, it.m.font, tw, VAlign::Middle, if t.minimized() { quiet } else { ink }, 1.0);
}

fn paint_widget(kit: &Kit, monitor: Edge, g: &Geo, it: &Item, at: RECT, snap: &BarSnapshot, open: bool) {
    if it.kind == WKind::Tasks {
        return paint_tasks(kit, monitor, g, it, at);
    }
    if g.v {
        return paint_widget_v(kit, monitor, g, it, at, open);
    }
    let (look, m) = (&it.look, &it.m);
    let c = &look.colours;
    match it.kind {
        WKind::Shelf => {
            let on_accent = open && open_box(kit, look, g, m, at);
            paint_shelf_styled(kit, look, snap.shelf.map_or(0, |s| s.count), at, m, if on_accent { c.on_accent } else { c.accent });
            return;
        }
        k if !button_like(k) => return,
        _ => {}
    }
    let on_accent = open && open_box(kit, look, g, m, at);
    let (bx, by, bw_, bh) = pad_box(g, m, at);
    let hover = hover_amount(monitor, HoverKey::Widget(it.index));
    // A "+N" pill is a pill at rest; every other button only lights.
    if it.more != 0 {
        kit.fill_round_rect(bx, by, bw_, bh, tone_radius(m, bw_, bh), if on_accent { c.on_accent } else { c.foreground }, 0.12);
    }
    if hover > 0.001 {
        let ink = if on_accent { c.on_accent } else { c.foreground };
        kit.fill_round_rect(bx, by, bw_, bh, tone_radius(m, bw_, bh), ink, 0.08 * hover.clamp(0.0, 1.0));
    }
    let tw = text_weight(&look.style);
    let colour = |ink: Ink| match (on_accent, ink) {
        (true, _) => c.on_accent,
        (_, Ink::Fg) => c.foreground,
        (_, Ink::Muted) => c.muted,
        (_, Ink::Accent) => c.accent,
    };
    let (y, h) = (at.top as f32, (at.bottom - at.top) as f32);
    let mut x = at.left as f32;
    if it.more != 0 {
        let total: i32 = it.parts.iter().map(|p| part_width(kit, look, m, p)).sum();
        x += (((at.right - at.left) - total) as f32 / 2.0).max(0.0).floor();
    }
    // The clock keeps the old arithmetic exactly: right-aligned on its own measured width.
    if it.kind == WKind::Clock && it.parts.len() == 1 {
        let time = shown();
        let wdt = text_width(kit, &time, m.font, tw);
        // (A hair wider than measured: a face with old-style figures would lose its last to an ellipsis.)
        put(kit, at.right as f32 - wdt, y, wdt + 2.0, h, &say(&look.style, &time), m.font, tw, VAlign::Middle, colour(Ink::Fg), 1.0);
        return;
    }
    for p in &it.parts {
        let pw = part_width(kit, look, m, p) as f32;
        match p {
            Part::Text(s, ink) | Part::Fixed(s, _, ink) => {
                put(kit, x, y, pw + 1.0, h, &say(&look.style, s), m.font, tw, VAlign::Middle, colour(*ink), 1.0)
            }
            Part::Glyph(s, ink) => put(kit, x, y, pw + 1.0, h, s, m.font, Weight::Icon, VAlign::Middle, colour(*ink), 1.0),
            Part::Named(s, ink) => gfx::icon_ex(kit, s, x + pw / 2.0, y + h / 2.0, pw * 0.92, colour(*ink), 1.0, own_skin().is_some()),
            Part::Cover => paint_cover(kit, Box2::new(x, y + (h - pw) / 2.0, x + pw, y + (h + pw) / 2.0), c),
            Part::Beat(on) => {
                for (i, k) in [0.45, 1.0, 0.65, 0.85, 0.35].into_iter().enumerate() {
                    let (bar, tall) = (pw / 7.2, m.font * if *on { k } else { 0.22 });
                    kit.fill_round_rect(x + i as f32 * pw / 5.0, y + (h - tall) / 2.0, bar, tall, bar / 2.0, colour(Ink::Accent), 1.0);
                }
            }
            Part::Gap(_) => {}
        }
        x += pw;
    }
}

/// The picture of what is playing, or a plate with a note.
fn paint_cover(kit: &Kit, b: Box2, c: &bs::Colours) {
    let r = b.h() * 0.24;
    match crate::shell::frame::sys_link::cover() {
        Some((w, h, px)) => gfx::clip_rrect(kit, b, r, || {
            let k = (b.w() / w as f32).max(b.h() / h as f32);
            let (cx, cy, hw, hh) = ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0, w as f32 * k / 2.0, h as f32 * k / 2.0);
            gfx::image(kit, &format!("cover:{:p}", px.as_ptr()), w, h, &px, Box2::new(cx - hw, cy - hh, cx + hw, cy + hh), 1.0, None);
        }),
        None => {
            gfx::fill_rrect(kit, b, r, c.accent, 1.0);
            gfx::icon_ex(kit, "music_note", (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, b.h() * 0.62, c.on_accent, 1.0, true);
        }
    }
}

/// The day of the week and the date, as the clock's option says them.
fn date() -> String {
    let t = crate::shell::frame::local_time();
    let (day, month) = (crate::shell::frame::look::DAYS[t.weekday as usize % 7], crate::shell::frame::look::MONTHS[(t.month as usize + 11) % 12]);
    format!("{} {} {}", &day[..3], t.day, &month[..3])
}

/// A task of the configurator's picture where this machine has none to show.
fn sample_task(i: usize, p: &Pip) -> crate::model::tasks::Task {
    use crate::model::tasks::{Task, TaskWindow};
    let exe = match p {
        Pip::Same { exe, .. } => exe.clone(),
        Pip::Mixed { exes, .. } => exes.first().cloned().flatten(),
    };
    Task { exe, windows: vec![TaskWindow { id: window_of(p), title: "A window".into(), minimized: false, managed: true }], focused: i == 1, current: true, pinned: false }
}

/// A vertical edge's widget: its box lit as on a row, and its content - the clock as hours over
/// minutes, anything else its glyph - centred across the band.
fn paint_widget_v(kit: &Kit, monitor: Edge, g: &Geo, it: &Item, at: RECT, open: bool) {
    let (look, m) = (&it.look, &it.m);
    let c = &look.colours;
    let is_shelf = it.kind == WKind::Shelf;
    if !is_shelf && !button_like(it.kind) {
        return;
    }
    let on_accent = open && open_box(kit, look, g, m, at);
    let (bx, by, bw_, bh) = pad_box(g, m, at);
    let hover = hover_amount(monitor, HoverKey::Widget(it.index));
    if it.more != 0 {
        kit.fill_round_rect(bx, by, bw_, bh, tone_radius(m, bw_, bh), if on_accent { c.on_accent } else { c.foreground }, 0.12);
    }
    if hover > 0.001 {
        let ink = if on_accent { c.on_accent } else { c.foreground };
        kit.fill_round_rect(bx, by, bw_, bh, tone_radius(m, bw_, bh), ink, 0.08 * hover.clamp(0.0, 1.0));
    }
    let ink = if on_accent { c.on_accent } else if is_shelf { c.accent } else { c.foreground };
    let width = (at.right - at.left) as f32;
    let centred = |text: &str, y: f32, h: f32, weight: Weight| {
        let tw = text_width(kit, text, m.font, weight);
        put(kit, at.left as f32 + (width - tw) / 2.0, y, tw + 1.0, h, text, m.font, weight, VAlign::Middle, ink, 1.0);
    };
    if it.more != 0 {
        centred(&format!("+{}", it.more.count_ones()), at.top as f32, (at.bottom - at.top) as f32, Weight::Normal);
    } else if it.kind == WKind::Clock {
        let (hh, mm) = crate::shell::widgets::clock();
        let line = line_v(m) as f32;
        centred(&hh, at.top as f32, line, Weight::Normal);
        centred(&mm, at.top as f32 + line + m.air as f32, line, Weight::Normal);
        if it.parts.len() > 1 {
            centred(&crate::shell::frame::local_time().day.to_string(), at.top as f32 + 2.0 * (line + m.air as f32), line, Weight::Normal);
        }
    } else if it.kind == WKind::Status {
        // Its three cells down the column: network, Bluetooth, battery.
        let cell = (at.bottom - at.top) as f32 / 3.0;
        for (i, p) in it.parts.iter().filter(|p| !matches!(p, Part::Gap(_))).enumerate() {
            let (text, weight) = match p {
                Part::Glyph(g, _) => (g.as_str(), Weight::Icon),
                Part::Text(t, _) | Part::Fixed(t, _, _) => (t.as_str(), Weight::Normal),
                _ => continue,
            };
            centred(text, at.top as f32 + cell * i as f32, cell, weight);
        }
    } else if let Some(Part::Named(name, _)) = it.parts.first() {
        gfx::icon_ex(kit, name, (at.left + at.right) as f32 / 2.0, (at.top + at.bottom) as f32 / 2.0, m.font * 1.2, if it.kind == WKind::Weather { c.accent } else { ink }, 1.0, own_skin().is_some());
    } else {
        let glyph = match it.kind {
            WKind::Shelf => PACKAGE,
            WKind::Media => glyph::MUSIC,
            WKind::Sysmon => "\u{E9D9}",
            WKind::Keyboard => "\u{E765}",
            WKind::QuickSettings => glyph::VOLUME,
            WKind::Actions => glyph::ACTIONS,
            WKind::Power => glyph::POWER,
            _ => it.parts.iter().find_map(|p| if let Part::Glyph(g, _) = p { Some(g.as_str()) } else { None }).unwrap_or(APPS),
        };
        // Text-icon mode: the word the horizontal edge writes (`parts`), icon-only where it does not fit across.
        let word = (look.style.icons == Icons::Text)
            .then(|| if is_shelf { Some("Shelf".to_string()) } else { it.parts.iter().find_map(|p| if let Part::Text(t, _) = p { Some(t.trim().to_string()) } else { None }) })
            .flatten()
            .map(|t| say(&look.style, &t))
            .filter(|t| !t.is_empty() && text_width(kit, t, m.font, text_weight(&look.style)) <= width - 2.0 * m.pad as f32);
        match word {
            Some(w) => centred(&w, at.top as f32, (at.bottom - at.top) as f32, text_weight(&look.style)),
            None => centred(glyph, at.top as f32, (at.bottom - at.top) as f32, Weight::Icon),
        }
    }
}

/// A line of a stacked widget's text.
fn line_v(m: &Metrics) -> i32 {
    (m.font * 1.25).ceil() as i32
}

/// The shelf's button in the style's words: the old icon and "Shelf 7" in the accent, or on
/// a text-only style "shelf 7".
fn shelf_width_styled(kit: &Kit, look: &Look, count: usize, m: &Metrics, ch: i32) -> i32 {
    if look.style.icons == Icons::Text {
        let tw = text_weight(&look.style);
        let s = if count > 0 { format!("Shelf {count}") } else { "Shelf".into() };
        return text_width(kit, &say(&look.style, &s), m.font, tw).ceil() as i32;
    }
    let mut width = text_width(kit, PACKAGE, m.font, Weight::Icon);
    if count > 0 {
        width += (ch / 8) as f32 + text_width(kit, &format!("Shelf {count}"), m.font, text_weight(&look.style));
    }
    width.ceil() as i32
}

fn paint_shelf_styled(kit: &Kit, look: &Look, count: usize, at: RECT, m: &Metrics, accent: u32) {
    let (y, h) = (at.top as f32, (at.bottom - at.top) as f32);
    let tw = text_weight(&look.style);
    if look.style.icons == Icons::Text {
        let s = say(&look.style, &if count > 0 { format!("Shelf {count}") } else { "Shelf".into() });
        put(kit, at.left as f32, y, (at.right - at.left) as f32 + 1.0, h, &s, m.font, tw, VAlign::Middle, accent, 1.0);
        return;
    }
    let iw = text_width(kit, PACKAGE, m.font, Weight::Icon);
    put(kit, at.left as f32, y, iw + 1.0, h, PACKAGE, m.font, Weight::Icon, VAlign::Middle, accent, 1.0);
    if count > 0 {
        let text = format!("Shelf {count}");
        let t = text_width(kit, &text, m.font, tw);
        put(kit, at.right as f32 - t, y, t + 1.0, h, &text, m.font, tw, VAlign::Middle, accent, 1.0);
    }
}

/// **The zones of an open content drag, laid out**: centred in the free span. Drawn and
/// hit-tested from the one list.
fn zone_spots(kit: &Kit, zones: &[Zone], h: i32, wall: i32, m: &Metrics) -> Vec<Spot> {
    let (top, bottom) = (m.air / 2, h - m.air / 2);
    let (left, right) = (h / 2, wall - h / 2);
    let mut out = Vec::new();
    let middle: Vec<(ZoneSpot, usize)> = zones.iter().map(|z| (z.spot, z.count)).collect();
    let gap = m.air * 2;
    let icon_w = |s: ZoneSpot| text_width(kit, zone_icon(s), m.font, Weight::Icon).ceil() as i32;
    let full: Vec<i32> = middle
        .iter()
        .map(|(s, n)| {
            let word = text_width(kit, &zone_label(*s, *n), m.font, Weight::Normal).ceil() as i32;
            icon_w(*s) + m.pad + word + m.pad * 4
        })
        .collect();
    // The narrow-bar rule is decided here, once, and drawn as laid.
    let words = words_fit(&full, gap, right - left);
    let widths: Vec<i32> = if words {
        full
    } else {
        middle.iter().map(|(s, _)| icon_w(*s) + m.pad * 4).collect()
    };
    let total: i32 = widths.iter().sum::<i32>() + (middle.len() as i32 - 1).max(0) * gap;
    let mut x = (left + (right - left - total) / 2).max(left);
    for ((spot, _), w) in middle.into_iter().zip(widths) {
        out.push(Spot::Zone { at: RECT { left: x, top, right: x + w, bottom }, spot, words });
        x += w + m.air * 2;
    }
    out
}

/// The zones of an open content drag on a column: one plate each, stacked, centred along the edge.
fn zone_spots_v(zones: &[Zone], len: i32, thick: i32, m: &Metrics) -> Vec<Spot> {
    let plate = m.icon + m.pad * 2;
    let gap = m.air * 2;
    let n = zones.len() as i32;
    let total = n * plate + (n - 1).max(0) * gap;
    let mut y = ((len - total) / 2).max(0);
    zones
        .iter()
        .map(|z| {
            let at = RECT { left: m.air / 2, top: y, right: thick - m.air / 2, bottom: y + plate };
            y += plate + gap;
            Spot::Zone { at, spot: z.spot, words: false }
        })
        .collect()
}

/// System icon font points present in both Segoe Fluent Icons and Segoe MDL2 Assets.
const PACKAGE: &str = "\u{E7B8}";
/// A widget with no icon of its own wears the apps glyph.
const APPS: &str = "\u{E71D}";

fn zone_icon(spot: ZoneSpot) -> &'static str {
    match spot {
        ZoneSpot::Shelf => PACKAGE,
    }
}

fn zone_label(spot: ZoneSpot, count: usize) -> String {
    match spot {
        ZoneSpot::Shelf if count > 0 => format!("Shelf {count}"),
        ZoneSpot::Shelf => "Shelf".into(),
    }
}

/// A zone is a plate with its word centred on it: idle on the `surface` tone, held
/// toward the accent, refused in the quiet ink.
fn draw_zones(kit: &Kit, zones: &[Zone], laid: &[Spot], m: &Metrics) {
    for s in laid {
        let Spot::Zone { at, spot, words } = *s else { continue };
        let zone = zones.iter().find(|z| z.spot == spot);
        let state = zone.map_or(ZoneState::Idle, |z| z.state);
        let fill = match state {
            ZoneState::Held => mix(SURFACE.load(), ACCENT.load(), 0.6),
            _ => SURFACE.load(),
        };
        let ink = match state {
            ZoneState::Refused => QUIET.load(),
            _ => FOREGROUND.load(),
        };
        let (w, h) = ((at.right - at.left) as f32, (at.bottom - at.top) as f32);
        kit.fill_round_rect(at.left as f32, at.top as f32, w, h, m.radius, fill, 1.0);
        let label = &zone_label(spot, zone.map_or(0, |z| z.count));
        let icon = zone_icon(spot);
        let (iw, tw) = (text_width(kit, icon, m.font, Weight::Icon), text_width(kit, label, m.font, Weight::Normal));
        let tw = if words { tw } else { 0.0 };
        let gap = if iw > 0.0 && tw > 0.0 { m.pad as f32 } else { 0.0 };
        let mut x = at.left as f32 + (w - iw - gap - tw) / 2.0;
        if iw > 0.0 {
            put(kit, x, at.top as f32, iw + 1.0, h, icon, m.font, Weight::Icon, VAlign::Middle, ink, 1.0);
            x += iw + gap;
        }
        if tw > 0.0 {
            put(kit, x, at.top as f32, tw + 1.0, h, label, m.font, Weight::Normal, VAlign::Middle, ink, 1.0);
        }
    }
}

/// The list, drawn in the order it was laid out - a dying pill first (it is not in
/// `laid` at all, since a click may not land on one), then a pill, then the columns
/// standing in it, so the icons land on top of the pill rather than under it.
fn draw(
    kit: &Kit,
    monitor: Edge,
    snap: &BarSnapshot,
    laid: &[Spot],
    dying: &[(RECT, Pill)],
    step: usize,
    g: &Geo,
    m: &Metrics,
    look: &Look,
    // Which of the pills have a program on them, shown or not.
    busy: &[bool],
) {
    let v = g.v;
    let band = laid.iter().find_map(|s| match s {
        Spot::Workspace { at, .. } if v => Some((at.left, at.right)),
        Spot::Workspace { at, .. } => Some((at.top, at.bottom)),
        _ => None,
    });
    for (at, pill) in dying {
        // Always in motion - a dying pill is on screen for exactly as long as its width
        // has not yet settled at zero - and never hoverable, since it is not a spot.
        paint_pill(kit, pill, *at, m, 0.0, true, look, v, false);
    }
    // **The accent slab rides the stripe's spring** (B, D, E): drawn under the pills, so
    // it glides between two of them on a workspace change exactly as A's stripe does.
    if look.style.active == ActiveMark::Fill {
        if let Some((top, bottom)) = band {
            paint_mark(kit, monitor, top, bottom, m, look, ActiveMark::Fill, v);
        }
    }
    for s in laid {
        if let Spot::Workspace { at, ws } = *s {
            let hover = hover_amount(monitor, HoverKey::Workspace(ws));
            let moving = pill_moving(monitor, &snap.pills[ws].label);
            paint_pill(kit, &snap.pills[ws], at, m, hover, moving, look, v, busy.get(ws).copied().unwrap_or(false));
        }
    }
    // What a pointer at an icon puts under it lies under every icon: it is wider than the one it is for. The
    // picture itself comes last, over its neighbours.
    let d = crate::shell::dress::now();
    let touched: Vec<Option<Touch>> = laid.iter().map(|s| touch_of(monitor, s, snap, m, look, v)).collect();
    for t in touched.iter().flatten() {
        crate::shell::dress::touch_under(kit, &d, t.face, t.room, t.inks, t.a);
    }
    let mut order: Vec<usize> = (0..laid.len()).collect();
    order.sort_by_key(|i| touched[*i].is_some());
    for (s, t) in order.into_iter().map(|i| (&laid[i], &touched[i])) {
        let lifted = |draw: &dyn Fn()| match t {
            Some(t) => crate::shell::dress::touch(kit, &d, t.face, t.a, draw),
            None => draw(),
        };
        match *s {
            Spot::Workspace { .. } => {}
            Spot::Column { at, ws, col, .. } => {
                let pill = &snap.pills[ws];
                lifted(&|| {
                    if v {
                        let exe = match &pill.columns[col] {
                            Pip::Same { exe, .. } => exe.clone(),
                            Pip::Mixed { exes, .. } => exes.first().cloned().flatten(),
                        };
                        paint_icon(kit, &exe, at.left, at.top, m.icon, ink(pill, look));
                    } else {
                        paint_pip(kit, &pill.columns[col], at.left, at, m, ink(pill, look));
                    }
                });
            }
            Spot::Float { at, window, .. } => {
                let exe = snap
                    .floats
                    .iter()
                    .find(|(id, _)| *id == window)
                    .and_then(|(_, e)| e.clone());
                lifted(&|| paint_icon(kit, &exe, at.left, at.top, m.icon, FOREGROUND.load()));
            }
            Spot::Indicator { at } => {
                let p = layer_progress(monitor, snap.sunken);
                lifted(&|| paint_layer(kit, at, p));
            }
            Spot::Deaf { at } => paint_deaf(kit, at),
            Spot::Tray { at, key } => {
                let item = crate::shell::frame::tray_link::items().into_iter().find(|i| i.key == key);
                // The picture (cut to its drawn part by the host) fills the glyphs' em, centred in
                // the cell, so every icon and every font glyph beside it stand the same size.
                let (cx, cy, half) = ((at.left + at.right) as f32 / 2.0, (at.top + at.bottom) as f32 / 2.0, (m.font.min((at.right - at.left) as f32) / 2.0).round());
                let b = crate::model::frame::Box2::new(cx - half, cy - half, cx + half, cy + half);
                match item.and_then(|i| i.bgra.map(|p| (i.key, p))) {
                    Some((key, p)) => crate::shell::widgets::tray_picture(kit, key, &p, b, look.colours.background, look.colours.foreground),
                    None => kit.fill_rect(at.left as f32, at.top as f32, (at.right - at.left) as f32, (((at.bottom - at.top) / 2 - 1).max(2)) as f32, MUTED.load(), 1.0),
                }
            }
            Spot::Curtain { at } => {
                // Pointing in, toward the screen, as the popout's chevron does.
                let chevron = match monitor.1 {
                    Side::Top => "\u{E70D}",
                    Side::Bottom => "\u{E70E}",
                    Side::Left => "\u{E76C}",
                    Side::Right => "\u{E76B}",
                };
                let (w, h) = ((at.right - at.left) as f32, (at.bottom - at.top) as f32);
                put(kit, at.left as f32, at.top as f32, w, h, chevron, m.font, Weight::Icon, VAlign::Middle, FOREGROUND.load(), 1.0);
            }
            Spot::Zone { .. } | Spot::Shelf { .. } | Spot::Widget { .. } | Spot::More { .. } | Spot::Task { .. } | Spot::TasksMore { .. } => {}
        }
    }
    if let Some((top, bottom)) = band {
        match look.style.active {
            // On a skin the mark lies under the pills whatever its form.
            ActiveMark::Fill => {}
            mark => paint_mark(kit, monitor, top, bottom, m, look, mark, v),
        }
    }

    // **One truncation mark for both causes** (`spec.md` §7): the model's own `faded`,
    // set when an inactive pill showed only its first five, and the shell's own shrink,
    // set when the ladder showed fewer than that. The eye has no reason to tell them
    // apart, so there is exactly one flag by the time this asks it and exactly one
    // gradient that answers. Drawn last, over the icons it is cutting: underneath them
    // it would only fade the pill's own background.
    // (A column has no room for the cut's gradient: its pills just show fewer icons.)
    // (Nor on a skin: its pills stand on a body of their own, and the bar's colour on it is a dark slab.)
    for s in laid.iter().filter(|_| !v && crate::shell::skin::drawing().is_none()) {
        if let Spot::Workspace { at, ws } = *s {
            let pill = &snap.pills[ws];
            let shrunk = shown_columns(pill, step) < pill.columns.len();
            if pill.faded || shrunk {
                kit.fade_rect(
                    (at.right - m.fade) as f32,
                    at.top as f32,
                    m.fade as f32,
                    (at.bottom - at.top) as f32,
                    BACKGROUND.load(),
                    false,
                );
            }
        }
    }

    // **The floating row's own left end, the side facing the pills** (`spec.md` §7): the
    // one shape this row can be cut in, drawn only when [`spots`] actually dropped one.
    let floats: Vec<RECT> = laid
        .iter()
        .filter_map(|s| if let Spot::Float { at, .. } = s { Some(*at) } else { None })
        .collect();
    if let (Some(first), true, false) = (floats.first(), floats.len() < snap.floats.len(), v) {
        let left = floats.iter().map(|r| r.left).min().unwrap_or(first.left);
        kit.fade_rect(
            left as f32,
            first.top as f32,
            m.fade as f32,
            (first.bottom - first.top) as f32,
            BACKGROUND.load(),
            true,
        );
    }
}

/// **The accent stripe, ridden independently of any one pill's rectangle** (`spec.md`
/// §7 and §8): it glides between two pills under its own spring instead of jumping from
/// one to the other the instant the active index changes - the curtain's own ring rides
/// a stand-in for the same reason. Clipped to the full pill height it would occupy so the
/// visible sliver still picks up the language's own 8 DIP corner rounding.
#[allow(clippy::too_many_arguments)]
fn paint_mark(kit: &Kit, monitor: Edge, top: i32, bottom: i32, m: &Metrics, look: &Look, mark: ActiveMark, v: bool) {
    let Some((x, w)) = lock(&ANIM)
        .iter()
        .find(|(mo, _)| *mo == monitor)
        .and_then(|(_, a)| a.stripe.as_ref())
        .map(|s| {
            let (l, r) = s.edges();
            (l, r - l)
        })
    else {
        return;
    };
    if w <= 0.5 {
        return;
    }
    let h = (bottom - top) as f32;
    let accent = look.colours.accent;
    let b = |along: f32, across: f32, a: f32, c: f32| tr(v, along, across, a, c);
    let whole = b(x, top as f32, w, h);
    if crate::shell::skin::mark(kit, whole.0, whole.1, whole.2, whole.3) {
        return;
    }
    match mark {
        ActiveMark::Stripe => {
            let (cx, cy, cw, ch) = b(x, top as f32 + h - m.stripe, w, m.stripe);
            let (fx, fy, fw, fh) = b(x, top as f32, w, h);
            kit.clip(cx, cy, cw, ch, || kit.fill_round_rect(fx, fy, fw, fh, m.radius, accent, 1.0));
        }
        ActiveMark::Fill => {
            let (fx, fy, fw, fh) = b(x, top as f32, w, h);
            kit.fill_round_rect(fx, fy, fw, fh, m.radius, accent, 1.0)
        }
        // A short bar under the pill's centre: 16 by 3 DIP, as the Glass board draws it.
        ActiveMark::Underline => {
            let (bw_, bh) = (m.stripe * 8.0, m.stripe * 1.5);
            let (fx, fy, fw, fh) = b(x + (w - bw_) / 2.0, top as f32 + h - bh - m.stripe / 2.0, bw_, bh);
            kit.fill_round_rect(fx, fy, fw, fh, bh / 2.0, accent, 1.0);
        }
    }
}

/// The pointer on one icon of the row ([`crate::shell::dress::touch`]).
struct Touch {
    /// The picture, without the dots under it.
    face: Box2,
    /// From where to where the body it stands on reaches, across the edge's text.
    room: (f32, f32),
    /// What it stands on, and what is written there.
    inks: (u32, u32),
    a: f32,
}

/// What of the pointer `s` feels now; `None`: nothing, or it is no icon.
fn touch_of(monitor: Edge, s: &Spot, snap: &BarSnapshot, m: &Metrics, look: &Look, v: bool) -> Option<Touch> {
    let band = (look.colours.background, look.colours.accent);
    let (at, key, inks, dots, alone) = match *s {
        Spot::Column { at, ws, col, window } => {
            let pill = &snap.pills[ws];
            let on = pill.active && look.style.active == ActiveMark::Fill;
            let dots = !v && matches!(&pill.columns[col], Pip::Same { dots, .. } if *dots > 0);
            (at, HoverKey::Column(window), if on { (look.colours.accent, look.colours.on_accent) } else { band }, dots, !on)
        }
        Spot::Float { at, window, .. } => (at, HoverKey::Float(window), band, false, true),
        Spot::Indicator { at } => (at, HoverKey::Indicator, band, false, true),
        _ => return None,
    };
    let a = hover_amount(monitor, key);
    if a <= 0.001 {
        return None;
    }
    let (l, r, icon) = (at.left as f32, at.right as f32, m.icon as f32);
    let mid = (at.top + at.bottom) as f32 / 2.0 - if dots { m.dot as f32 } else { 0.0 };
    let high = icon.min((at.bottom - at.top) as f32);
    // In a pill that is filled it has the pill; else what the pill lies on, a skin's body being wider than it.
    let pill = alone && crate::shell::skin::drawing().is_some();
    let air = (icon / 2.0 + m.air as f32 / 2.0 - (at.bottom - at.top) as f32 / 2.0).max(if pill { m.air as f32 / 2.0 } else { 0.0 }) - 1.0;
    Some(Touch { face: Box2::new(l, mid - high / 2.0, r, mid + high / 2.0), room: (at.top as f32 - air, at.bottom as f32 + air), inks, a })
}

/// Whether this pill's own width is still travelling - what earns its label
/// [`Kit::text_moving`] instead of [`Kit::text`] (`spec.md` §8: a moving glyph wants
/// `NO_SNAP`, a stationary one wants the pixel grid).
fn pill_moving(monitor: Edge, label: &str) -> bool {
    lock(&ANIM)
        .iter()
        .find(|(m, _)| *m == monitor)
        .is_some_and(|(_, a)| a.pills.iter().any(|p| number(&p.label) == number(label) && !p.width.settled()))
}

/// The column's focused window, whichever form the column took. What a click on it lands
/// on, and the one thing both forms have in common.
fn window_of(pip: &Pip) -> WindowId {
    match pip {
        Pip::Same { window, .. } | Pip::Mixed { window, .. } => *window,
    }
}

fn pip_width(pip: &Pip, m: &Metrics) -> i32 {
    match pip {
        Pip::Same { .. } => m.icon,
        Pip::Mixed { exes, more, .. } => {
            let n = exes.len().max(1) as i32;
            let inner = m.icon * 8 / 10;
            4 + n * inner + (n - 1) * 2 + if *more > 0 { m.icon } else { 0 }
        }
    }
}

/// What a pill's own marks are drawn in (ticket 19, §7). The rule "the active pill is
/// written in the background colour" died with the accent fill that carried it and has
/// been rewritten wholesale: the **active** label takes `foreground` - full strength,
/// the same as the clock - and an **inactive** one takes `secondary`. `muted` no longer
/// participates in ink at all.
fn ink(pill: &Pill, look: &Look) -> u32 {
    match (pill.active, look.style.active) {
        // On the accent slab the ink is whichever of the two reads better on it.
        (true, ActiveMark::Fill) => look.colours.on_accent,
        (true, _) => FOREGROUND.load(),
        _ if own_skin().is_some() => look.colours.foreground,
        _ => QUIET.load(),
    }
}

/// One pill's own pixels: its fill and its label. The columns standing in it are spots
/// of their own and are drawn after it, on top of it; so is the cut. The active pill's
/// accent stripe is [`paint_stripe`]'s, drawn once for the whole bar rather than per
/// pill, because it now glides between two pills rather than belonging to either.
///
/// **Every pill wears the `surface` tone** (ticket 19, §7) - active or not, an empty
/// workspace's pill differs in nothing but its columns. `hover` lifts that toward
/// `foreground` by the tone this pill's own square carries right now (`spec.md` §7: a
/// label lights the *whole* pill, not a square inside it); `moving` is whether this
/// pill's width is still travelling, which is the label's own claim on
/// [`Kit::text_moving`] (`spec.md` §8).
#[allow(clippy::too_many_arguments)]
fn paint_pill(kit: &Kit, pill: &Pill, at: RECT, m: &Metrics, hover: f32, moving: bool, look: &Look, v: bool, busy: bool) {
    let w = (at.right - at.left) as f32;
    let h = (at.bottom - at.top) as f32;
    let hover = hover.clamp(0.0, 1.0);
    // A's every pill wears the surface tone; a style without it fills only the lifted
    // active pill (C) and lets the accent slab carry the active one (B, D, E).
    let surface = crate::shell::skin::drawing().is_none() && if pill.active { look.style.active != ActiveMark::Fill } else { look.style.inactive_fill };
    if surface {
        let fill = mix(SURFACE.load(), FOREGROUND.load(), 0.07 * hover);
        kit.fill_round_rect(at.left as f32, at.top as f32, w, h, m.radius, fill, 1.0);
    } else if hover > 0.001 {
        kit.fill_round_rect(at.left as f32, at.top as f32, w, h, m.radius, FOREGROUND.load(), 0.08 * hover);
    }
    if !pill.active && pill.columns.is_empty() && number(&pill.label) == pill.label && own_skin().is_some_and(crate::shell::dress::dots) {
        // Nothing to say of it but that it is there: these skins say it with a dot, a ring where nothing stands.
        let (cx, cy, r) = ((at.left + at.right) as f32 / 2.0, (at.top + at.bottom) as f32 / 2.0, m.font * (0.24 + 0.08 * hover));
        let c = if busy { look.colours.foreground } else { look.colours.muted };
        return if busy { gfx::fill_circle(kit, cx, cy, r, c, 1.0) } else { gfx::arc(kit, cx, cy, r, 0.0, 359.9, m.font * 0.1, c, 1.0) };
    }
    let label = say(&look.style, &pill.label);
    let weight = match (look.style.font, pill.active) {
        (bs::Font::Mono, _) => Weight::MonoBold,
        _ => Weight::Normal,
    };
    // The label: the workspace's number, and its name behind it when it has one
    // (`3 · web`, the model's word). Never absent - a pill of icons
    // alone would leave a named empty workspace mute.
    // On a column the number alone, centred over the icons.
    let label = if v { label.split_whitespace().next().unwrap_or("").to_string() } else { label };
    let (x, y, tw, th) = if v {
        (at.left as f32 + (w - text_width(kit, &label, m.font, weight)) / 2.0, (at.top + pill_pad_v(m)) as f32, w, label_h(m) as f32)
    } else {
        (at.left as f32 + m.pad as f32, at.top as f32, w - m.pad as f32, h)
    };
    if moving {
        text_moving(kit, x, y, tw, th, &label, m.font, weight, VAlign::Middle, ink(pill, look), 1.0);
    } else {
        put(kit, x, y, tw, th, &label, m.font, weight, VAlign::Middle, ink(pill, look), 1.0);
    }
}

/// The layer icon's progress this frame: born at rest on the layer's state (a first
/// publication is not motion), then retargeted on the shared strip spring when it toggles -
/// snapped under reduced motion, so the first frame is the final one.
fn layer_progress(monitor: Edge, sunken: bool) -> f32 {
    let to = [sunken as u8 as f32];
    let (p, moving) = with_anim(monitor, |a| match a.layer.as_mut() {
        Some(s) => {
            if s.target() != to {
                motion::drive(s, to, Rider::Mirror(Motion::Strip));
            }
            (s.pos()[0], !s.settled())
        }
        None => {
            a.layer = Some(Spring::new(to, to, motion::tuning(Rider::Mirror(Motion::Strip))));
            (to[0], false)
        }
    });
    if moving {
        BAR_ANIMATING.store(true, Ordering::Relaxed);
    }
    p
}

/// One rounded rectangle of the layer icon, on its 24 grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rr {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

/// **The layer icon at progress `p` on the canvas's 24 grid** (`design-source/canvas/layer-icon`):
/// three columns that never move, and a card that dives as `sin(pi p)` - shrunk to 55 % and 4
/// below its rest place, so at `p = 0.5` it sits wholly under the columns, where its depth
/// flips. `over` is the card on top (ringed in the background), else under (the columns ringed).
pub struct LayerShape {
    pub columns: [Rr; 3],
    pub ring: Rr,
    pub card: Rr,
    pub over: bool,
}

pub fn layer_shape(p: f32) -> LayerShape {
    let p = p.clamp(0.0, 1.0);
    let k = (std::f32::consts::PI * p).sin();
    let s = 1.0 - 0.45 * k;
    let (w, h, cy) = (14.0 * s, 11.0 * s, 15.5 + 4.0 * k);
    let card = Rr { x: 12.0 - w / 2.0, y: cy - h / 2.0, w, h, r: 1.5 * s };
    let ring = Rr { x: card.x - 1.5, y: card.y - 1.5, w: w + 3.0, h: h + 3.0, r: card.r + 1.5 };
    let columns = [2.0, 9.5, 17.0].map(|x| Rr { x, y: 2.0, w: 5.0, h: 12.0, r: 1.0 });
    LayerShape { columns, ring, card, over: p < 0.5 }
}

/// **The floating layer's icon**: the strip's columns with the layer's card above them
/// (raised, muted) or beneath (sunken, accent), walking between the two at `p`.
fn paint_layer(kit: &Kit, at: RECT, p: f32) {
    let sh = layer_shape(p);
    let u = (at.right - at.left) as f32 / 24.0;
    let (bg, muted) = (BACKGROUND.load(), MUTED.load());
    let draw = |r: Rr, c: u32| kit.fill_round_rect(at.left as f32 + r.x * u, at.top as f32 + r.y * u, r.w * u, r.h * u, r.r * u, c, 1.0);
    let ink = mix(muted, ACCENT.load(), p.clamp(0.0, 1.0));
    if sh.over {
        sh.columns.iter().for_each(|c| draw(*c, muted));
        draw(sh.ring, bg);
        draw(sh.card, ink);
    } else {
        draw(sh.card, ink);
        for c in sh.columns {
            draw(Rr { x: c.x - 1.0, y: 1.0, w: 7.0, h: 14.0, r: 2.0 }, bg);
            draw(c, muted);
        }
    }
}

/// **The deafness glyph**: the layer icon's own columns in `alarm`, with no card - the strip
/// with nothing on it, which is what a program that hears nothing has. Same box and grid as the
/// layer icon, so the two read as one family; the colour is the role of a state the user did
/// not ask for.
///
/// The whole of its presence is the ticket's statement said in pixels: there is a spot
/// for it exactly while the program is deaf, so "drawn" and "true" cannot disagree.
fn paint_deaf(kit: &Kit, at: RECT) {
    let u = (at.right - at.left) as f32 / 24.0;
    for c in layer_shape(0.0).columns {
        kit.fill_round_rect(at.left as f32 + c.x * u, at.top as f32 + c.y * u, c.w * u, c.h * u, c.r * u, ALARM.load(), 1.0);
    }
}

/// One column. The two forms are the model's and are not decided here - all this file
/// knows is that one of them has dots under a single icon and the other has a frame
/// around several. **Neither says anything about the display mode**, because the
/// snapshot carries no word for it.
fn paint_pip(kit: &Kit, pip: &Pip, x: i32, at: RECT, m: &Metrics, ink: u32) {
    let height = at.bottom - at.top;
    match pip {
        Pip::Same { exe, dots, .. } => {
            let block = m.icon + if *dots > 0 { m.dot * 2 } else { 0 };
            let top = at.top + (height - block).max(0) / 2;
            paint_icon(kit, exe, x, top, m.icon, ink);
            if *dots > 0 {
                let step = m.dot * 2;
                let span = *dots as i32 * step - m.dot;
                let mut dx = x + (m.icon - span) / 2;
                let dy = top + m.icon + m.dot / 2;
                for _ in 0..*dots {
                    kit.fill_rect(dx as f32, dy as f32, m.dot as f32, m.dot as f32, ink, 1.0);
                    dx += step;
                }
            }
        }
        Pip::Mixed { exes, more, .. } => {
            let inner = m.icon * 8 / 10;
            let top = at.top + (height - m.icon).max(0) / 2;
            let framed = RECT {
                left: x,
                top,
                right: x + pip_width(pip, m) - if *more > 0 { m.icon } else { 0 },
                bottom: top + m.icon,
            };
            kit.stroke_round_rect(
                framed.left as f32,
                framed.top as f32,
                (framed.right - framed.left) as f32,
                (framed.bottom - framed.top) as f32,
                0.0,
                1.0,
                ink,
                1.0,
            );
            let mut ix = framed.left + 2;
            let iy = top + (m.icon - inner) / 2;
            for exe in exes {
                paint_icon(kit, exe, ix, iy, inner, ink);
                ix += inner + 2;
            }
            if *more > 0 {
                let text = format!("+{more}");
                put(kit, (framed.right + 1) as f32,
                    at.top as f32,
                    (at.right - framed.right - 1) as f32,
                    height as f32,
                    &text,
                    m.font,
                    Weight::Normal,
                    VAlign::Middle,
                    ink,
                    1.0,
                );
            }
        }
    }
}

/// A program's icon, or the window glyph while it has none: a blank reads as nothing there at all.
fn paint_icon(kit: &Kit, exe: &Option<String>, x: i32, y: i32, size: i32, ink: u32) {
    let (x, y, size) = (x as f32, y as f32, size as f32);
    let cell = crate::model::frame::Box2::new(x, y, x + size, y + size);
    crate::shell::widgets::program_icon(kit, size / 19.0, exe.as_deref(), cell, ink);
}

// -------------------------------------------------------------------------------------
// The clock
// -------------------------------------------------------------------------------------

/// **The time, in the user's own locale format.** `GetTimeFormatEx` with the user default
/// locale, no seconds, and no format string of ours - there is no format knob, because
/// the OS already holds the answer and a second spelling of it is a setting that can
/// disagree with the clock the user is already looking at.
fn clock() -> String {
    let mut buf = [0u16; 96];
    // A null locale name *is* `LOCALE_NAME_USER_DEFAULT`; a null format *is* "whatever
    // the locale says". Both are the point of the call.
    let n = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_NOSECONDS,
            None,
            PCWSTR::null(),
            Some(&mut buf),
        )
    };
    match n {
        // The count includes the terminating null, which must not be handed to
        // `String::from_utf16_lossy`.
        n if n > 1 => String::from_utf16_lossy(&buf[..n as usize - 1]),
        _ => String::new(),
    }
}

/// What is on the bar right now, primed on first use so a bar raised between two ticks
/// is not blank for a second.
fn shown() -> String {
    let mut s = lock(&SHOWN);
    if s.is_empty() {
        *s = clock();
    }
    s.clone()
}


/// **Something on some bar is moving.** Read by the curtain's frame loop, which will not
/// block while it is true - this file's share of the one "something is moving" predicate
/// (`spec.md` §8).
pub fn animating() -> bool {
    BAR_ANIMATING.load(Ordering::Relaxed)
}

/// **One frame of every bar's motion**, stepped by the curtain's clock and by no other.
/// Returns whether the caller should now paint every bar - `false` at rest, which is what
/// lets that thread go back to sleep. A pill that finished dying or a hover tone that
/// finished fading to idle is dropped here, the instant its spring settles.
pub fn step(dt: f32) -> bool {
    if !BAR_ANIMATING.load(Ordering::Relaxed) {
        return false;
    }
    let mut settled = true;
    for (_, anim) in lock(&ANIM).iter_mut() {
        for p in anim.pills.iter_mut() {
            p.width.step(dt);
            settled &= p.width.settled();
        }
        if let Some(s) = anim.stripe.as_mut() {
            s.step(dt);
            settled &= s.settled();
        }
        for (_, s) in anim.hovers.iter_mut() {
            s.step(dt);
            settled &= s.settled();
        }
        for (_, s) in anim.slots.iter_mut() {
            s.step(dt);
            settled &= s.settled();
        }
        for s in anim.tasks.iter_mut().flat_map(|(_, t)| t.all()) {
            s.step(dt);
            settled &= s.settled();
        }
        if let Some(s) = anim.layer.as_mut() {
            s.step(dt);
            settled &= s.settled();
        }
        anim.pills.retain(|p| !(p.dying && p.width.settled()));
        let current = anim.hovered;
        anim.hovers.retain(|(k, s)| Some(*k) == current || !s.settled() || s.pos()[0] > 0.001);
    }
    if settled {
        BAR_ANIMATING.store(false, Ordering::Relaxed);
    }
    true
}

