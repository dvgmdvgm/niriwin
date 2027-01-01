//! The layout engine: **domain events in, placement intents out**. This is the model
//! side of the seam, and the only place in the program that decides where a window
//! goes.
//!
//! What v0's first end-to-end slice does, and deliberately no more: every managed
//! window becomes its own column at the 1/3 preset on the strip of the monitor it was
//! found on, in the desktop's own left-to-right order; columns that do not fit the
//! viewport park dead beyond the virtual desktop edge; a window that fights three
//! times inside one episode is given up to the floating layer. There is no scrolling,
//! no focus and no curtain here - those are later tickets, and none of them changes
//! the shape of this module: they move the viewport offset that is currently pinned
//! at zero.
//!
//! Three rules carry the whole file and none of them may be simplified away:
//!
//! * **A window is never placed on the strip directly.** Even a lone window is a
//!   column, with no special casing anywhere (CONTEXT.md).
//! * **A size travels only with the call that brings a window into the viewport.**
//!   Parked windows are given a position and nothing else - the DPI order rule of
//!   issue 13, enforced by [`target_for`].
//! * **A minimized window is minimized, not parked**, and it keeps its column slot.
//!   The two are told apart by the iconic flag only, never by coordinates (issue 18).
//!   It keeps the slot and nothing else: it spends none of its column's height, and a
//!   column whose windows are *all* minimized spends none of the strip's width either -
//!   the room is the desktop's again until the taskbar hands the window back, and the
//!   slot is what it is handed back **into**.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::actions::Action;
use crate::model::attrs::{WindowAttrs, WS_EX_TOPMOST, WS_MAXIMIZE, WS_MAXIMIZEBOX, WS_THICKFRAME};
use crate::model::automaton::PlacementAutomaton;
use crate::model::bar::{self, BarSnapshot};
use crate::model::tasks;
use crate::model::classify::{self, Classified, Directory};
use crate::model::column::{self, Column, Fullscreen};
use crate::model::config::{self, Config, CornerShape, DefaultWidth};
use crate::model::curtain::{self, Curtains};
use crate::model::dormancy::Dormancy;
use crate::model::episode::{DRAG_TIMEOUT_MS, MATCH_EPS};
use crate::model::edge_scroll;
use crate::model::events::{
    BarSpot, CarryEnd, ContentDragEvent, DomainEvent, DragEndCause, LoadItem, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, ShelfItem, ShelfSpot,
    ZoneSpot,
    PointerInput, PointerPhase,
};
use crate::model::floating::Floating;
use crate::model::geom::Rect;
use crate::model::height::{distribute, AssignedHeight, HeightInput};
use crate::model::ids::{MonitorId, WindowId};
use crate::model::lent::LENT;
use crate::model::input::{self, Bindings};
use crate::model::intents::{Diagnostic, DragLevel, Motion, OverlayHint, PlacementIntent, Target};
use crate::model::overview::{self, Carry, CarryTarget, DropTarget};
use crate::model::pointer::{self, Act, Pointer};
use crate::model::predicate::{Intake, IntakeChange, Placement, RefusalRing};
use crate::model::resync;
use crate::model::rules::{Anchor, Rule};

/// A rule's birth rectangle: the size, and the position with what it is counted from.
type SeedRect = (Option<(i32, i32)>, Option<((i32, i32), Option<Anchor>)>);
use crate::model::presence::{
    park_point, presence, target_for, Presence, PresenceInput,
};
use crate::model::seam_veil;
use crate::model::strip::{column_rect, follow_offset, positions, window_rect};
use crate::model::tabbed;
use crate::model::width::{
    self, plan_column_widths, AssignedWidth, ColumnWidth, WidthPlan, WidthPreset,
};
use crate::model::workspace::Workspaces;

/// The seats and the overview session are moves out of this file and nothing more
/// (ticket 07): both are `impl Layout` blocks over the same private fields, and both
/// are reached through the interface below exactly as before.
mod seats;
mod session;

pub use seats::Seat;

/// **A press that has not travelled this far is a click, not a drag.** Eight logical
/// pixels is the smallest number that survives a hand resting on a mouse button.
///
/// It lives here because the machine it belongs to does: the tab strip and overview
/// each kept their own copy of that machine in the shell, and the two had already
/// drifted apart by the time they were merged.
pub const DRAG_PX: f64 = 8.0;
/// A drag lifts once the pointer has travelled this far on screen from the press, at every zoom (the strip's threshold).
pub const LIFT_PX: f64 = 16.0;
/// The insert hint's width on a seam next to a column, in logical px ([`curtain::seam_hint`]).
const SEAM_BAR: f64 = 8.0;

/// **The one lift check**, for the strip's frame and overview's pointer alike: `travel` screen px
/// from where the carry was taken lifts it.
pub fn lifts(travel: f64) -> bool {
    travel >= LIFT_PX
}
/// How far, in pixels on either axis, the pointer must get from a hot corner it fired before
/// that corner re-arms: closer is a resting hand's jitter.
const CORNER_REARM_PX: f64 = 16.0;

/// Whether the hot corner can have anything to do with the pointer at `p`: it is by a monitor's corner, or
/// off every screen. The mouse hook wakes the pump for these, and for the first move away from them, alone:
/// a mouse moves a thousand times a second, and each move was a pass of the model.
pub fn corner_hears(p: (f64, f64), monitors: &[Rect]) -> bool {
    let by = |v: f64, a: f64, b: f64| (v - a).abs() <= CORNER_REARM_PX || (v - b).abs() <= CORNER_REARM_PX;
    !monitors.iter().any(|m| m.holds(p)) || monitors.iter().any(|m| by(p.0, m.x, m.right()) && by(p.1, m.y, m.bottom()))
}
/// The largest text one clipboard-history entry keeps, in bytes (audit F-CLIP-1).
const CLIPBOARD_TEXT_MAX: usize = 1024 * 1024;

/// Whether two loads are one entry of the history. The byte total does not make two file sets differ.
fn same_load(a: &LoadItem, b: &LoadItem) -> bool {
    match (a, b) {
        (LoadItem::Files(a, _, _), LoadItem::Files(b, _, _)) => a == b,
        _ => bar::url_of(a).is_some_and(|u| bar::url_of(b) == Some(u)) || a == b,
    }
}
/// The most of the work area a preset-sized float may take along either axis.
const FLOAT_FIT: f64 = 0.8;

/// The overview's three mouse choices (`[overview]` in the config).
#[derive(Clone, Copy, Default)]
struct OverviewMouse {
    left_drag: config::LeftDrag,
    shift_wheel: config::ShiftWheel,
    load_hold: config::LoadHold,
}

/// A left button that is down on one of our overlay surfaces, and what it took hold of.
/// **One machine for both surfaces** - a press cannot be on two of them at once, so one
/// slot is the whole of the state.
#[derive(Clone, Copy, Debug)]
struct Gesture {
    surface: OverlaySurface,
    at: (f64, f64),
    /// Resolved **at the press**, not at the release: overview lifts what was under
    /// the finger when it came down, and the picture moves under it after.
    payload: Catch,
    /// Past the threshold. Once true it stays true for the life of the press.
    holding: bool,
    /// **This press has already been answered.** `Esc` cancelled the drag while the
    /// button was still down, so the release that eventually arrives means nothing: it
    /// is neither a drop nor a click, and must not be read as either.
    spent: bool,
    /// Overview: where the drop is aimed, set by right and middle presses before the lift, and
    /// the lift starts with it (the strip keeps it on its pre-lift carry).
    target: CarryTarget,
    /// The tab strip the press began on: its monitor and its column's first window.
    strip: Option<(MonitorId, WindowId)>,
}

/// What a press on an overlay surface took hold of. Named apart from [`Grab`] below -
/// that one is the resize gesture's own memory, a different machine entirely.
#[derive(Clone, Copy, Debug)]
enum Catch {
    /// The tab strip, and an overview press over empty space. Its meaning is unchanged
    /// and load-bearing: this gesture can only ever be a click, however far it
    /// travels.
    Nothing,
    Window(WindowId),
    Column {
        monitor: MonitorId,
        workspace: usize,
        at: usize,
    },
    /// A press on a monitor's zoom bar: `Some(offset)` is how far below the thumb's centre it
    /// took hold (a drag in hand); `None` is the track, answered at the press.
    Bar { monitor: MonitorId, grab: Option<f64> },
}

/// What the layout remembers about one managed window. Deliberately tiny: presence is
/// derived, geometry is computed, and the only stored numbers are reality's own facts.
#[derive(Clone, Debug)]
struct Managed {
    monitor: MonitorId,
    /// Where its frame was when it was adopted. The strip's order at startup is the
    /// desktop's own left-to-right order, and a new window joins where it was born.
    entry_x: f64,
    /// The width it landed at when it was asked for less - reality's fact, like its
    /// title, never resistance (issue 17). Zero means "no floor worth speaking of".
    floor_w: f64,
    floor_h: f64,
    /// Auto, or a fixed share of the viewport's height set by the mouse (ticket 28).
    /// It **dies with the window's membership of the column**, and the one funnel every
    /// departure passes through is [`Layout::forget_share`].
    height: AssignedHeight,
    /// Reality's authorship. The model never minimizes and never restores on its own.
    minimized: bool,
    /// Maximization is the model's: entering a column strips it.
    maximized: bool,
    /// The size its frame had when it was adopted, before any column resized it - the
    /// size a fixed-size window goes back to when the user floats it.
    birth: (f64, f64),
    /// `WS_THICKFRAME` and `WS_MAXIMIZEBOX`, re-read on every observation. Missing either,
    /// the window's own size is the only one it has, and the float toggle keeps it: Qt's
    /// fixed-size dialogs keep the thick frame, drop the maximize box, and snap back to
    /// their size the moment they are dragged.
    resizable: bool,
    /// The last frame reality reported. Read by the floating layer, which has to write down
    /// the rectangle it will have to put back, and by [`Layout::park_size`].
    last_frame: Rect,
    /// **The full path of the window's executable**, off identity (ticket 20). The one
    /// reader is the bar's snapshot, and it reads it for one purpose: whether two
    /// windows of a column are the same program. A class lies about Chromium-shaped
    /// programs and a title lies about everything, so the executable is the only honest
    /// answer - and it is reality's, re-read on every observation like the rest.
    exe: Option<String>,
    /// **What the model itself last put down for each seeding aspect** - the whole of
    /// how [`Layout::reseed`] tells "nobody has touched this" from "the user has".
    seeded: Seeded,
}

/// The value the model wrote for each of a window's three seeding aspects, as it wrote
/// it. `None` in a field means the aspect is not the rule's to re-assert at all: a seat
/// put it there, or a gesture did, and neither is the model's authorship to overwrite.
#[derive(Clone, Debug, Default, PartialEq)]
struct Seeded {
    /// Its column's width.
    width: Option<ColumnWidth>,
    /// Where it stands: the monitor, which workspace of that monitor, and the name of
    /// the column it is in. One aspect and not three, because moving a window to
    /// another workspace necessarily moves it out of its column as well.
    place: Option<(MonitorId, usize, Option<String>)>,
    /// A float's rectangle, which is the only geometry the model ever stores.
    float: Option<Rect>,
}

/// **What one resize gesture has hold of**, read at the press and held to the release:
/// the column or the float, and which of its edges the hand is on. A window frame
/// answers the same question the same way everywhere else - the half of the body you
/// grabbed names the edge that follows you.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grab {
    mon: MonitorId,
    idx: usize,
    left: bool,
    /// The window of that column the press landed on - the one the eye says is in
    /// hand, which is not always the column's focused one.
    win: usize,
    /// The press landed on the top half. For a column that names the seam the window
    /// shares with the one **above** it; for a float it is simply the edge in hand.
    top: bool,
    /// **The float in hand**, when the press landed on one. A float is above the strip,
    /// so it is hit first - and when it is hit, `idx` and `win` name nothing: the
    /// gesture has one window's own rectangle, not a column's share of the viewport.
    float: Option<WindowId>,
}

/// What a drop opens a column for: a window (born at the default width) or a whole column (at its own).
#[derive(Clone, Copy)]
enum Newcomer<'a> {
    Window(WindowId),
    Column(&'a Column),
}

/// Where a lifted window lands and the hint drawn for it: a new column at a seam, or slot
/// `slot` of column `col`.
enum DropPlace {
    Seam { hint: OverlayHint, target: DropTarget },
    /// `slot` is the one in the column; `target` carries the slot among its edges (what a hold remembers).
    Join { col: usize, slot: usize, target: DropTarget, hint: OverlayHint },
}

/// Sticky (CONTEXT.md, *Sticky*): pinned on top, or a rule said so.
fn is_sticky(floating: &Floating, intake: &Intake, id: WindowId) -> bool {
    floating.is_pinned(id) || intake.is_sticky(id)
}

/// The drag thumbnail never gets narrower than this (logical px), and is drawn at this opacity while aimed at the strip.
const THUMB_MIN_W: f64 = 320.0;
const THUMB_OPACITY: f64 = 0.9;

/// See [`Layout::return_to`].
#[derive(Clone, Copy, Debug)]
struct ReturnTo {
    newborn: WindowId,
    prev: WindowId,
    offset: f64,
    armed: bool,
}

/// A drop's flight into its slot: the window, and a column's other visible windows flying with it
/// in overview (none for a window).
struct Flight {
    id: WindowId,
    mates: Vec<WindowId>,
}

/// The whole model, as one object: intake, strips, and the placement automaton.
pub struct Layout {
    monitors: Vec<MonitorDesc>,
    desktop: Rect,
    /// Every monitor's vertical list of workspaces, and which one each viewport looks
    /// at. All of its logic lives in [`crate::model::workspace`]; every mention of
    /// "the strip" below means the strip of the workspace the monitor is *showing*.
    workspaces: Workspaces,
    /// The focused window. Focus picks the column every keyboard action addresses; the
    /// cursor picks nothing here, it only matters to the mouse.
    focused: Option<WindowId>,
    /// The flat chord table. Hardcoded defaults until ticket 33 overwrites rows.
    bindings: Bindings,
    /// The mouse. All of its logic lives in [`crate::model::pointer`]; this module
    /// only performs what that module decided, with what only the layout knows.
    pointer: Pointer,
    /// The live resize gesture's grab, latched at the press and held until the button
    /// comes up: which column is in hand, and which of its edges. `None` between
    /// gestures.
    grab: Option<Grab>,
    managed: BTreeMap<WindowId, Managed>,
    /// The last target each window was given. A target that did not change is not
    /// re-assigned: without this every observation of our own landing would open a
    /// fresh episode and the strip would never stop writing.
    assigned: BTreeMap<WindowId, Target>,
    /// Windows that must enter their column through a placement-restore call rather
    /// than a plain move: a maximized one (a plain move cannot strip maximization).
    pending_restore: BTreeSet<WindowId>,
    /// Minimized windows the user asked back by a click on their tab (ADR 0014), until
    /// reality reports them minimized or restored: they may be a tabbed column's visible
    /// tab while still minimized, and are laid even though minimized, so that the
    /// placement-restore can be said at the visible tab's rectangle.
    restoring: BTreeSet<WindowId>,
    /// The one-shot handoff of an intentional restart (ticket 39), consumed one window
    /// at a time by adoption. Empty on every ordinary start, and empty again the moment
    /// the last handed-over window has been taken in.
    handoff: BTreeMap<WindowId, Seat>,
    /// The windows that shared a column, keyed by the seat's `(monitor, workspace,
    /// column)`. Read - never consumed - while seats are being adopted: the first of
    /// these that is already standing is the column the next one **joins**, which is
    /// the whole of how a column with more than one window comes back. A leader that
    /// never returns simply lets the next window in the list lead instead.
    handoff_columns: BTreeMap<(MonitorId, usize, usize), Vec<WindowId>>,
    automaton: PlacementAutomaton,
    intake: Intake,
    /// The curtain, per monitor. All of its logic lives in [`crate::model::curtain`];
    /// this module only tells it what the layout just decided.
    curtains: Curtains,
    /// **Which movement the next pass is** (ticket 36), and the whole of what this
    /// module knows about animation. Set by the two or three verbs whose movement is
    /// not a movement along the strip, read once by [`Layout::relayout`] and cleared on
    /// the same line - an episode's kind belongs to that episode and to no later one.
    ///
    /// The knobs themselves are not here and never arrive: [`Layout::configure`] does
    /// not read them, because the model does not branch on `enabled` and a spring is
    /// not a decision this side of the seam.
    motion: Motion,
    /// The monitor a workspace movement in `motion` is on: it slides even with no window
    /// to stand in, since the shell slides the desktop with it. Spent with `motion`.
    switched: Option<MonitorId>,
    /// Which native desktop we are on. All of its logic lives in
    /// [`crate::model::dormancy`]; this module only asks it whether to answer at all.
    dormancy: Dormancy,
    /// The floating layer's place in the per-monitor stack. All of its logic lives in
    /// [`crate::model::floating`]; **membership and geometry are not here and not there**
    /// - they live in `Workspace::floats`, and [`Layout::float_window`] is the funnel.
    floating: Floating,
    /// The two things config changes about placement itself (ticket 33). Everything
    /// else it says is applied to the modules that own it - the chord table, the
    /// pointer's calibration - and never mirrored here.
    default_width: DefaultWidth,
    /// **The rungs the width cycle walks**, in order, always ending in full width
    /// (ticket 32). [`crate::model::width::CYCLE`] on a bare [`Layout::new`]; config
    /// orders and subsets it, and cannot invent a fifth step.
    width_cycle: Vec<WidthPreset>,
    /// **The lone-column rule** (config `full-width-when-alone`): a workspace holding
    /// exactly one column lends it the full width. All of it is
    /// [`Layout::width_when_alone`] plus the three states on [`ColumnWidth`]; no verb
    /// that adds or drops a column knows the rule exists.
    full_width_when_alone: bool,
    /// `[layout] stay-on-empty-workspace` - read by [`Layout::stays_on_emptied`].
    stay_on_empty: bool,
    /// `[layout] open-on-pointer-monitor`, and the monitor the shell last saw the pointer
    /// on - told just before each observation, so it is the pointer at the window's birth.
    open_on_pointer: bool,
    pointer_monitor: Option<MonitorId>,
    /// `[layout] center-focused-column`, and the window [`Layout::follow`] last followed:
    /// its column is where focus came from, which `on-overflow` measures against.
    center_focused: config::CenterFocusedColumn,
    /// `[layout] drag-thumbnail-scale`.
    thumb_scale: f64,
    followed: Option<WindowId>,
    /// The scroll a press's activation would have made, kept until the button comes up: the press may
    /// be the grab of a drag whose lift takes the window off the strip, and the neighbours must move once.
    follow_owed: Option<WindowId>,
    /// The experimental toggle: with it off a native frame resize is resistance like
    /// any other foreign geometry change, and with it on the closed drag frame is read
    /// as a resize command.
    native_resize: bool,
    /// The two distances of the **layout area** (issue 16), in logical pixels: between
    /// columns, and around the strip. Zero on a bare [`Layout::new`] and 8/8 in
    /// [`Config::default`] - config carries the air in through [`Layout::configure`],
    /// which the shell performs at startup whether or not a file exists. Nothing else
    /// writes them: they are read afresh on every pass, because the configurator
    /// applies live and a stored inset cannot be re-inset. Logical here and device
    /// pixels only once a monitor is named - see [`Layout::device`].
    gap: f64,
    margin: config::Margin,
    /// The overview session. All of its logic lives in [`crate::model::overview`]; this
    /// module only performs what that module resolved, with what only the layout knows.
    /// While it is open the layout **mutates and emits nothing** - see [`Layout::relayout`].
    overview: overview::Session,
    /// The press in progress on an overlay surface, if any. See [`Gesture`]: this is
    /// the whole of the press-threshold-drag machine's state, and it is on this side of
    /// the seam because telling a click from a drag is a decision.
    gesture: Option<Gesture>,
    /// The focus ring's thickness in logical pixels (ticket 25). Zero on a bare
    /// [`Layout::new`] and 4 in [`Config::default`], exactly as the gap and the margin
    /// are: config carries appearance in through [`Layout::configure`]. **Zero is how
    /// the ring is turned off** and there is no second switch.
    ///
    /// The one distance that leaves the model still logical: nothing here measures
    /// against it - it is read for that `> 0` and for the hint - so it is converted by
    /// the surface that draws it rather than travelling through [`Layout::device`].
    ring_px: f64,
    /// `floating-width` x `floating-height`, logical pixels (see [`Layout::centre_float`]).
    float_size: (f64, f64),
    /// Where the ring goes, as the last pass computed it: the monitor, whose ring it
    /// is, and the focused window's own rectangle. `None` is no ring at all - the whole
    /// life table collapses into this one field.
    ring: Option<(MonitorId, WindowId, Rect)>,
    /// `[window] corners`, and what the rules said per window at its last observation.
    /// `corners_told` is what the shell was last told, so only a change is said again.
    corners: CornerShape,
    rule_corners: BTreeMap<WindowId, CornerShape>,
    /// What the rules said a window's floating size is (`floating-size`), at its last
    /// observation: the size a flip to the floating layer shows the thumbnail at.
    rule_float_size: BTreeMap<WindowId, (i32, i32)>,
    corners_told: BTreeMap<WindowId, CornerShape>,
    /// `[window] active-opacity` / `inactive-opacity`, and the opacity (percent) the shell was
    /// last told per window; absent means 100, so only a change - or an adoption off 100 - speaks.
    active_opacity: u8,
    inactive_opacity: u8,
    /// What the rules said per window at its last observation: (active, inactive).
    rule_opacity: BTreeMap<WindowId, (Option<u8>, Option<u8>)>,
    /// Who each window was at its last observation, so a reload can re-ask the new rules.
    rule_identity: BTreeMap<WindowId, crate::model::attrs::Identity>,
    opacity_told: BTreeMap<WindowId, u8>,
    /// The drag seam, while a drag frame is open: whose gesture it belongs to, which
    /// monitor it is on, and where. Held rather than emitted so that the overlay family
    /// has **one** publisher - see [`Layout::decorations`].
    seam: Option<(WindowId, MonitorId, OverlayHint)>,
    /// **What is in hand**, in either mode: the strip window an open drag frame carries, or
    /// what overview's pointer took. One state, two feeds; see [`Carry`].
    carry: Option<Carry>,
    /// The window whose drop is still being flown into its slot: kept hidden until the shell
    /// reports the flight settled.
    flight: Option<Flight>,
    /// When the last drag frame opened, for any window; `None` once it ended. A frame is
    /// open for `DRAG_TIMEOUT_MS` at most, as the latch is.
    frame_since: Option<u64>,
    /// The tab strip's height in logical pixels; zero is how it is turned off, exactly
    /// as `ring_px` is. It has **one** reader, [`Layout::strip_band`], which converts it
    /// and ceilings it; the band the column gives up and the rectangle the strip is
    /// drawn in are one number because they are one call. Unlike the ring it is
    /// converted on this side, through [`Layout::device`], for that reason: the layout
    /// measures against it, so the shell cannot be the one to scale it.
    strip_px: f64,
    /// **The tab strip**, decided in the same pass and by the same table as the ring.
    /// A list, one entry per published strip (every stacked tabbed column shown, ADR 0017), and a
    /// monitor that lost its strip is answered by the diff below rather than by a
    /// second field remembering it.
    strips: Vec<(MonitorId, OverlayHint)>,
    /// The seam cuts of the last pass, each with the monitor that shows its window.
    cuts: Vec<(MonitorId, OverlayHint)>,
    /// What each monitor's overlay was last told. The ring is republished by passes that
    /// changed no placement at all - focus moved, a layer sank, overview opened - so
    /// without this memo every such pass would speak, and a pass that places nothing is
    /// supposed to be silent.
    overlays: BTreeMap<MonitorId, Vec<OverlayHint>>,
    /// The insert hint last published, so a move to the same target says nothing.
    /// Overview's insert hint: the one tenant of the overlay family's publisher that overview writes.
    insert_hint: Option<(MonitorId, OverlayHint)>,
    /// What each monitor's **bar** was last told, for the reason the memo above exists
    /// and no other: the snapshot is recomputed by every pass, and a pass that placed
    /// nothing is supposed to be silent. Deliberately a second map rather than a field
    /// of the first - the two lists have different lifetimes on screen, and the overlay
    /// list is put out by overview while the bar goes on speaking through it.
    bars: BTreeMap<MonitorId, BarSnapshot>,
    /// Managed windows, most recently focused first: the Tasks widget's last-active order.
    recent: Vec<WindowId>,
    /// **The content drag's switches**, as config last said them.
    drag_switches: config::ContentDrag,
    /// The zoom an overview session opens at (`[overview] zoom`), as a factor.
    overview_zoom: f64,
    /// The three overview mouse choices, as config last said them.
    overview_mouse: OverviewMouse,
    /// The `[shelf]` keys: the panel's grid and whether a hold opens it.
    shelf_cfg: config::Shelf,
    shelf_button: config::ShelfButton,
    /// **An open content drag** (ADR 0006): the bars the load has entered, each with
    /// whether the load was shelvable. Entered only by a bar's *enter*, closed only by
    /// the button coming up or `Esc`. Empty is *idle*.
    drag_bars: BTreeMap<MonitorId, bool>,
    /// Overview's window witnessed the load: *known* without any bar being entered.
    drag_seen: bool,
    /// **The shelf**: what drops on *Shelf* kept, in order. Memory only, so it is empty
    /// after a restart; `next_shelf_id` never reuses an id.
    shelf: Vec<ShelfItem>,
    next_shelf_id: u64,
    /// The monitor whose bar the shelf's list stands under, if it is open.
    shelf_open: Option<MonitorId>,
    /// Why it is open: a click, or a load held over *Shelf*.
    shelf_why: bar::PanelOpen,
    /// Where it hangs: a panel a held load opened stays at the zone after a drop makes it a click one.
    shelf_anchor: bar::PanelAnchor,
    /// The item the last drop made, while the panel is to flash it.
    shelf_new: Option<u64>,
    /// The cards the panel selected (shelf or history ids). Lives only while the panel is up.
    shelf_selected: Vec<u64>,
    /// **Clipboard history**, newest first. Memory only; ids come from `next_shelf_id`, so
    /// they never collide with the shelf's.
    clipboard: Vec<ShelfItem>,
    clipboard_on: bool,
    clipboard_size: usize,
    /// The monitor of a held-open panel the drag's end just closed: a drop that reaches the
    /// model after the button-up still belongs to it.
    held_closed: Option<MonitorId>,
    /// Whether the load is over a bar right now (its *enter*/*over* heard, no *leave*
    /// since): a release there lands on no window.
    drag_over_bar: bool,
    /// **The hold running**: the zone the load is over, on which monitor, and since when.
    /// Reset by leaving the zone; an arrow re-arms it (`since` moves) after each step.
    drag_hold: Option<(MonitorId, ZoneSpot, u64)>,
    /// Overview was opened by a hold on its zone, so the drag's end closes it; an overview
    /// the user opened is not the drag's to close.
    drag_overview: bool,
    /// **The hot corners**: the global set, the per-monitor overrides by key, and the
    /// corner pixel the pointer stands in now (an arrival fires once, leaving re-arms).
    hot_corners: config::Corners,
    monitor_corners: Vec<config::MonitorCorners>,
    corner_in: Option<(MonitorId, usize)>,
    /// What a firing corner shows (`hot-corner-effects`).
    corner_effects: config::CornerEffects,
    /// **The guess** (*guessed*, ADR 0006): a load is probably being carried, though
    /// no bar has said so. Becomes *known* (`drag_bars`) when a bar is entered.
    drag_guess: bool,
    /// Where the left button went down, while it is held and nothing has closed the drag.
    drag_press: Option<(f64, f64)>,
    /// **The live strip's edge scroll** (the numbers, the clock running, and the monitor it
    /// has carried, so the drag's end can settle that strip).
    edge_view: edge_scroll::Edge,
    edge_workspace: edge_scroll::Edge,
    edge_clock: edge_scroll::Clock,
    edge_scrolled: Option<MonitorId>,
    /// **The hold over a window on the live strip**: which window the load rests on, since when
    /// (`u64::MAX` once it has activated it).
    live_hold: Option<(WindowId, u64)>,
    /// **The active monitor** (issue 15): the monitor of the most recent external
    /// activation, and the one piece of state that cannot be derived - the model does
    /// not remember foreign windows, so it cannot be asked which screen one is on.
    ///
    /// The cursor picks the monitor for a gesture, *this* picks the monitor for the
    /// keyboard, and focus picks the column. `None` until the first activation is seen.
    active_monitor: Option<MonitorId>,
    /// The window of the most recent external activation. Read for one purpose only:
    /// telling a **fresh** activation from the same one said twice, which is what makes
    /// everything hanging off the observed-focus event idempotent. It is not a
    /// "was it ours or foreign" discriminator - it cannot answer that question and is
    /// never asked it.
    activation: Option<WindowId>,
    /// **The first full observation has finished** - the startup rescan ends with a
    /// tick, so the first tick the model ever hears is that moment. Two rules of the
    /// core are narrowed by it (issue 15): before it a column lands where its window
    /// physically stands, after it a newborn lands to the right of the active column
    /// on the active monitor.
    fully_observed: bool,
    /// Columns adopted after the gate and not yet laid out - they **open** on the next
    /// pass rather than fly in (`window-opening` spec). Before the gate adoption is the
    /// takeover, and the takeover keeps its flight.
    opening: BTreeSet<WindowId>,
    /// niri's `activate_prev_column_on_removal`: a column born right of the focused one
    /// remembers that column and the viewport offset, and closing it while it still
    /// holds focus goes back there. Armed once the newborn is focused; forgotten the
    /// moment focus is anywhere else.
    return_to: Option<ReturnTo>,
    /// **The window rules**, in file order (issue 20). Consulted afresh on every single
    /// observation and cached nowhere: a predicate property is re-evaluated exactly like
    /// the predicate it overrides, which is what makes a window that goes fullscreen -
    /// and loses the frame that kept it tileable - keep obeying its rule.
    rules: Vec<Rule>,
    /// **The declared column names** (ticket 23), replaced wholesale by config exactly
    /// as the rule set beside it is. Held here rather than resolved once at load, for
    /// the same reason the rules are: a name is answered at *adoption*, and the answer
    /// depends on what is standing on the target workspace at that instant.
    columns: Vec<config::NamedColumn>,
    /// **The monitors, by the device name the shell enumerates** (`niriwin-rules/01`),
    /// so `open-on-output` resolves against the same list `[[workspace]]
    /// open-on-output` does. Not derived from `self.monitors`: that topology carries no
    /// device name at all, only the rectangles and the id Win32 already resolved it to.
    /// Replaced wholesale alongside `columns`, for the same reason.
    outputs: Vec<config::Output>,
    /// **The `[[workspace]]` records the labels on the slots were dealt from** - the last
    /// ones [`Layout::configure`] applied. Kept only to tell an edit of the records from an
    /// edit of anything else: the labels are re-dealt when these change and left alone
    /// otherwise, so a gap slider never re-deals a name onto a monitor its workspace has
    /// since migrated off.
    named: Vec<config::NamedWorkspace>,
    /// A connected monitor now answers a name's `open-on-output` that had none: the next
    /// topology re-deals the names ([`Layout::set_outputs`]).
    deal_owed: bool,
    /// **Floats whose birth rectangle the model authored and reality has not reached
    /// yet** (`niriwin-rules/01`).
    ///
    /// The model is a *courier* for a float's geometry, never its author: [`Layout::saw`]
    /// writes every observed rectangle straight back into `Workspace::floats`, which is
    /// what lets a person drag a float anywhere and have it stay there. A rule naming a
    /// birth rectangle is the one exception, and without this set it is an exception that
    /// undoes itself inside a single event - `float_window` stores the rule's rectangle,
    /// `saw` overwrites it with where the window actually still is, and the courier's own
    /// diff then finds nothing to move.
    ///
    /// So an id sits here for exactly as long as that one round trip: put in by
    /// `float_window` when a rule named a rectangle, taken out by the courier in
    /// [`Layout::relayout`] the moment the move is actually sent. One event, at most.
    seeded_floats: BTreeSet<WindowId>,
    /// A strip window dropped onto the floating layer and the rectangle it floated at:
    /// the hook hears the button up before the OS move loop ends, and the loop's last
    /// write puts the column size back, so `MOVESIZEEND` sends this rectangle again.
    refloat: Option<(WindowId, Rect)>,
    /// **The slot a window the predicate floated out of the strip left behind** - an
    /// always-on-top, owned or frameless window. Taken back when the
    /// predicate returns it to a column, so the column comes back beside the neighbour
    /// it left rather than beside whatever is focused by then. Forgotten when the
    /// window dies; a manual toggle never writes it.
    departures: BTreeMap<WindowId, Departure>,
    /// The rectangle a float had when it went fullscreen into the strip: the float it
    /// leaves fullscreen for is put back there. Captured at the transition because the
    /// stored float rectangle is gone with the float and `last_frame` is monitor-sized.
    float_before: BTreeMap<WindowId, Rect>,
    /// Windows whose `Verb` fullscreen was just undone: until an observation shows them off
    /// the monitor-sized frame, a frame covering the monitor is our own pending move, not
    /// the application going fullscreen.
    verb_left: BTreeSet<WindowId>,
    /// Windows that opened covering their monitor and were tiled for it: their own
    /// fullscreen is not taken while they live, unless a rule says `open-fullscreen`.
    born_full: BTreeSet<WindowId>,
    /// The held windows as they were last observed, while nothing else has happened to the layout since:
    /// one seen again the same needs no pass ([`Layout::handle`]).
    as_seen: BTreeMap<WindowId, (WindowAttrs, Rect, bool, MonitorId)>,
}

/// Where a column stood when the predicate took its window away: the workspace, the
/// windows it shared the column with, the window of the column to its left, the width.
#[derive(Clone, Debug)]
struct Departure {
    monitor: MonitorId,
    workspace: usize,
    peers: Vec<WindowId>,
    left: Option<WindowId>,
    width: ColumnWidth,
}

impl Layout {
    pub fn new(refusal_capacity: usize) -> Self {
        Layout {
            monitors: Vec::new(),
            desktop: Rect::new(0.0, 0.0, 0.0, 0.0),
            workspaces: Workspaces::new(),
            focused: None,
            bindings: Bindings::new(),
            pointer: Pointer::new(),
            grab: None,
            managed: BTreeMap::new(),
            assigned: BTreeMap::new(),
            pending_restore: BTreeSet::new(),
            restoring: BTreeSet::new(),
            handoff: BTreeMap::new(),
            handoff_columns: BTreeMap::new(),
            automaton: PlacementAutomaton::new(),
            intake: Intake::new(refusal_capacity),
            curtains: Curtains::new(),
            motion: Motion::default(),
            switched: None,
            dormancy: Dormancy::new(),
            // Raised on every monitor, always: the sunken state is the user's own and
            // does not survive a restart (issue 15).
            floating: Floating::new(),
            default_width: DefaultWidth::default(),
            width_cycle: width::CYCLE.to_vec(),
            full_width_when_alone: false,
            stay_on_empty: true,
            open_on_pointer: false,
            pointer_monitor: None,
            center_focused: config::CenterFocusedColumn::Never,
            thumb_scale: 0.4,
            followed: None,
            follow_owed: None,
            native_resize: false,
            gap: 0.0,
            margin: config::Margin::all(0.0),
            overview: overview::Session::default(),
            gesture: None,
            ring_px: 0.0,
            float_size: (1280.0, 800.0),
            ring: None,
            corners: CornerShape::default(),
            rule_corners: BTreeMap::new(),
            rule_float_size: BTreeMap::new(),
            corners_told: BTreeMap::new(),
            active_opacity: 100,
            inactive_opacity: 100,
            rule_opacity: BTreeMap::new(),
            rule_identity: BTreeMap::new(),
            opacity_told: BTreeMap::new(),
            seam: None,
            carry: None,
            flight: None,
            frame_since: None,
            strip_px: 0.0,
            strips: Vec::new(),
            cuts: Vec::new(),
            overlays: BTreeMap::new(),
            insert_hint: None,
            bars: BTreeMap::new(),
            recent: Vec::new(),
            drag_switches: config::ContentDrag::default(),
            overview_zoom: overview::ZOOM,
            overview_mouse: Default::default(),
            shelf_cfg: config::Shelf::default(),
            shelf_button: config::Shelf::default().button,
            drag_bars: BTreeMap::new(),
            drag_seen: false,
            shelf: Vec::new(),
            next_shelf_id: 1,
            shelf_open: None,
            shelf_why: bar::PanelOpen::Click,
            shelf_anchor: bar::PanelAnchor::Button,
            shelf_new: None,
            shelf_selected: Vec::new(),
            clipboard: Vec::new(),
            clipboard_on: false,
            clipboard_size: 0,
            held_closed: None,
            drag_over_bar: false,
            drag_hold: None,
            drag_overview: false,
            hot_corners: config::Corners::TOP_LEFT,
            monitor_corners: Vec::new(),
            corner_in: None,
            corner_effects: config::CornerEffects::RIPPLE,
            drag_guess: false,
            drag_press: None,
            edge_view: edge_scroll::VIEW,
            edge_workspace: edge_scroll::WORKSPACE,
            edge_clock: edge_scroll::Clock::default(),
            edge_scrolled: None,
            live_hold: None,
            active_monitor: None,
            activation: None,
            fully_observed: false,
            opening: BTreeSet::new(),
            return_to: None,
            rules: Vec::new(),
            columns: Vec::new(),
            outputs: Vec::new(),
            named: Vec::new(),
            deal_owed: false,
            seeded_floats: BTreeSet::new(),
            refloat: None,
            departures: BTreeMap::new(),
            float_before: BTreeMap::new(),
            verb_left: BTreeSet::new(),
            born_full: BTreeSet::new(),
            as_seen: BTreeMap::new(),
        }
    }

    /// The monitor under the pointer, as the shell reads it before reporting a window.
    pub fn note_pointer_monitor(&mut self, monitor: MonitorId) {
        self.pointer_monitor = Some(monitor);
    }

    /// **Everything config changes inside the model, in one call** (ticket 33). The
    /// shell reads the file and hands the parsed answer over; nothing about paths,
    /// I/O or the file's grammar reaches this far.
    ///
    /// `outputs` rides in beside `cfg` rather than inside it: the monitors are Win32's
    /// enumeration and not a line of the file, exactly as `columns` and the rules are a
    /// line of the file and the topology never is (`niriwin-rules/01`). Replaced
    /// wholesale in the same call the rules and columns are, for the same reason.
    ///
    /// Returns what the file named that the table has no verb for - reported and
    /// ignored, the whole of the v0 read policy - and, when the `[[workspace]]` records
    /// changed, what `place_workspaces` said while dealing their names out.
    pub fn configure(&mut self, cfg: &Config, outputs: &[config::Output]) -> Vec<Diagnostic> {
        self.as_seen.clear();
        self.pointer.set_px_per_unit(cfg.px_per_unit);
        self.native_resize = cfg.native_resize;
        self.default_width = cfg.default_width;
        self.width_cycle.clone_from(&cfg.width_cycle);
        self.full_width_when_alone = cfg.full_width_when_alone;
        self.stay_on_empty = cfg.stay_on_empty_workspace;
        self.open_on_pointer = cfg.open_on_pointer_monitor;
        self.center_focused = cfg.center_focused_column;
        self.thumb_scale = cfg.drag_thumbnail_scale;
        self.corners = cfg.corners;
        (self.active_opacity, self.inactive_opacity) = cfg.opacity();
        self.gap = cfg.gap;
        self.margin = cfg.margin;
        self.float_size = (cfg.floating_width, cfg.floating_height);
        self.ring_px = cfg.ring;
        self.strip_px = cfg.tab_strip;
        self.drag_switches = cfg.content_drag;
        self.edge_view = cfg.dnd_edge_view_scroll;
        self.edge_workspace = cfg.dnd_edge_workspace_switch;
        self.hot_corners = cfg.hot_corners;
        self.corner_effects = cfg.corner_effects;
        self.monitor_corners.clone_from(&cfg.monitors);
        self.overview_zoom = f64::from(cfg.overview_zoom) / 100.0;
        self.overview_mouse = OverviewMouse { left_drag: cfg.overview_left_drag, shift_wheel: cfg.overview_shift_wheel, load_hold: cfg.overview_load_hold };
        self.clipboard_on = cfg.shelf.clipboard_history;
        self.clipboard_size = cfg.shelf.clipboard_size as usize;
        if self.clipboard_on {
            self.clipboard.truncate(self.clipboard_size);
        } else {
            self.clipboard.clear();
        }
        self.shelf_cfg = cfg.shelf;
        self.shelf_button = cfg.shelf.button;
        // Replaced wholesale, never merged: the file is the sole author of the rule
        // set, and the next observation of every window re-reads the new one. This is
        // also the whole of "neither costs a restart or a config re-read" - a rule that
        // starts matching an already-managed window releases it on the next event.
        self.rules = crate::model::rules::flatten(&cfg.rules);
        // Opacity is told at once, not at the window's next observation. (shortcut: a title
        // rule's latch is not consulted here; the next observation settles it.)
        for (id, who) in &self.rule_identity {
            let c = crate::model::rules::evaluate(who, &self.rules);
            match (c.active_opacity, c.inactive_opacity) {
                (None, None) => self.rule_opacity.remove(id),
                pair => self.rule_opacity.insert(*id, pair),
            };
        }
        // The same wholesale replacement, and no reconciliation with what is standing:
        // a column already born keeps the name it was born with, and a declaration the
        // file dropped simply stops being a name a rule may aim at.
        self.columns.clone_from(&cfg.columns);
        // Same wholesale replacement, and the same non-reconciliation: a window already
        // born on a monitor that just vanished from this list is `resync::migrate`'s to
        // move, not this call's.
        self.outputs = outputs.to_vec();
        let mut said = cfg.apply_bindings(&mut self.bindings);
        // **Named workspaces, live** (configurator-port/06 follow-up): an Apply that changed
        // the `[[workspace]]` records re-deals every label exactly as startup deals them -
        // every name taken off, then each record's name put on the slot `place_workspaces`
        // gives it against the monitors connected now. A name is only a label (ADR 0003):
        // no window moves, a slot that lost its name keeps its windows, and an empty tail
        // workspace that lived only by its name is the invariant's to trim. Records that did
        // not change deal nothing, so an unrelated edit never snaps a migrated name back.
        if cfg.workspaces != self.named {
            self.named.clone_from(&cfg.workspaces);
            said.extend(self.deal_names());
        }
        said
    }

    /// Every `[[workspace]]` name taken off and put on the slot `place_workspaces` gives it
    /// against the monitors connected now. Labels only: no window moves.
    fn deal_names(&mut self) -> Vec<Diagnostic> {
        let (places, diagnostics) = config::place_workspaces(&self.named, &self.outputs);
        self.workspaces.unname_all();
        for (monitor, idx, name) in places {
            self.name_workspace(monitor, idx, &name);
        }
        diagnostics
    }

    /// The device names again, **without** the config: the shell re-reads them with
    /// every topology, because the handles behind the same names change on sleep and
    /// wake and the config does not.
    ///
    /// A name whose `open-on-output` was absent and is connected now owes a re-deal: it
    /// waited on the primary, and goes to its own monitor on the topology that follows
    /// (audit F-MON-5; the deal waits for that pass so the monitor's lists exist first).
    pub fn set_outputs(&mut self, outputs: &[config::Output]) {
        self.as_seen.clear();
        let arrived = self.named.iter().filter_map(|w| w.output.as_deref()).any(|name| {
            !self.outputs.iter().any(|o| config::matches_output(o, name)) && outputs.iter().any(|o| config::matches_output(o, name))
        });
        self.deal_owed |= arrived;
        self.outputs = outputs.to_vec();
    }

    /// **The layout area** of one monitor: its work area, inset by the margin once.
    /// Every fraction of width and share of height below is taken of *this*, which is
    /// what keeps "one third" tiling exactly at any gap and any margin.
    ///
    /// Derived on every read and never stored: the margin changes at runtime, and
    /// re-insetting an already-inset rectangle lies.
    ///
    /// The **work area** keeps its name as the OS's own quantity, and is read only by
    /// things that *cover* the screen. The curtain is one of them, and it never comes
    /// through here at all: it is sized in the shell from the shell's own raw copy of
    /// the topology, so a thumbnail flying off the edge is not clipped at a boundary
    /// nobody can see.
    ///
    /// **The tab strip is not in it.** The band the strip stands in used to be taken out
    /// of the area here, on every monitor and whether or not anything was tabbed, so a
    /// desktop with no tabbed column anywhere still paid the strip's height. It is taken
    /// out of the **tabbed column's own rectangle** now ([`Layout::column_area`]) - the
    /// columns that have a strip give up the height for it, and the columns that have
    /// none keep it.
    fn area(&self, m: &MonitorDesc) -> Rect {
        self.inset_margin(m, m.work_area)
    }

    /// `rect` less the per-side margin, in this monitor's device pixels.
    fn inset_margin(&self, m: &MonitorDesc, rect: Rect) -> Rect {
        let g = self.margin;
        let d = |n| self.device(m, n);
        rect.inset_sides(d(g.left), d(g.right), d(g.top), d(g.bottom))
    }

    /// **Overview's canvas**: the work area - every edge that is on is an appbar, so it
    /// already lacks them all - margin-inset like [`Layout::area`].
    fn overview_area(&self, m: &MonitorDesc) -> Rect {
        self.inset_margin(m, self.overview_bounds(m))
    }

    /// [`Layout::overview_area`] before its margin. The edge bands are measured from here,
    /// so the outermost pixel of the work area scrolls too.
    fn overview_bounds(&self, m: &MonitorDesc) -> Rect {
        m.work_area
    }

    /// **The model's one conversion site**: a distance the config file spells in logical
    /// pixels, in the device pixels of the monitor it is about to be spent on.
    ///
    /// The rectangles a monitor arrives with are Win32's own and are already device
    /// pixels; the file's distances are not, and one configured number has to mean one
    /// distance on a 100 % screen and on a 150 % one alike - that is the whole of why
    /// the number is global and not per monitor. The three that come through here are
    /// the margin, the gap and the tab strip's band; the fourth, the focus ring, is a
    /// decoration nothing measures against and is converted by the surface that draws
    /// it. The bar's height is the shell's for the same reason.
    ///
    /// The census is four and stays four. `px-per-unit` and `SIZE_EPS` are the two
    /// configured numbers that look like a fifth and are not: both are device numbers
    /// by intent - a wheel calibration the user tunes by feel, and a tolerance between
    /// two rectangles Win32 supplied - and [`crate::model::config`] says so where they
    /// are declared.
    fn device(&self, m: &MonitorDesc, logical: f64) -> f64 {
        logical * m.scale
    }

    /// **The tab strip's band**, in this monitor's device pixels, and the one place it
    /// is computed. Both halves of it read here - [`Layout::column_area`], which takes
    /// the band out of the tabbed column, and [`Layout::strip_at`], which draws in it -
    /// so the height given up and the height drawn cannot part company.
    ///
    /// Ceilinged at a quarter of the layout area's height the way [`Rect::inset`] is,
    /// and for the same reason: nothing this file computes may turn a rectangle inside
    /// out on a small monitor. The ceiling is the strip's to obey; the column is laid
    /// out correctly either way, so it is the drawn rectangle that has to shrink.
    fn strip_band(&self, m: &MonitorDesc) -> f64 {
        self.device(m, self.strip_px)
            .clamp(0.0, self.area(m).h / 4.0)
    }

    /// The layout area **one column** is laid out in: the monitor's, less the tab
    /// strip's band ([`Layout::strip_band`]) when that column is a stack
    /// ([`tabbed::stacked`]) and there is a strip to draw.
    ///
    /// The one place the strip costs anything.
    fn column_area(&self, m: &MonitorDesc, area: Rect, tabbed: bool) -> Rect {
        let band = match tabbed {
            true => self.strip_band(m),
            false => 0.0,
        };
        Rect::new(area.x, area.y + band, area.w, area.h - band)
    }

    /// The gap, ceilinged the way the margin is: a quarter of the dimension it is
    /// spent across, per monitor, at the moment of use. Config cannot do this for us -
    /// the file is one and the monitors are many.
    ///
    /// A quarter of the **layout area**, which is the extent the gap actually divides.
    /// That is what keeps the ceiling from being a number somebody chose: at `g = W/4`
    /// the width formula `f * (W + g) - g` still leaves a third of the strip `W/6` to
    /// live on, and it is the same `W` in both halves of that sentence only here.
    fn gap(&self, m: &MonitorDesc) -> f64 {
        // Whole device pixels: the shell rounds each edge on its own, and a fractional gap
        // (7 at 125 % is 8.75) came out 8 or 9 by turns between neighbours (audit F-LAY-6).
        self.device(m, self.gap).round().min(self.area(m).w / 4.0).max(0.0)
    }

    /// One monitor by id, and the only place that search is written. Most callers then
    /// `.cloned()` it because their next line borrows `self` mutably; the clone stays
    /// at the call site, where the reason for it is visible.
    fn monitor(&self, id: MonitorId) -> Option<&MonitorDesc> {
        self.monitors.iter().find(|m| m.id == id)
    }

    /// `m` when the model knows it; else the known monitor `frame` stands on most, else the
    /// primary. Windows renames monitors before the `Topology` saying so lands, and a window
    /// seen on the new handle meanwhile must not give that handle a list of its own: the
    /// rename would then miss it and exile the old monitor's workspaces into a tail.
    fn known_monitor(&self, m: MonitorId, frame: Rect) -> MonitorId {
        if self.monitors.is_empty() || self.monitor(m).is_some() {
            return m;
        }
        self.monitors
            .iter()
            .filter_map(|d| d.bounds.intersection(&frame).map(|r| (d.id, r.w * r.h)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id)
            .or_else(|| self.monitors.iter().find(|d| d.primary).map(|d| d.id))
            .unwrap_or(self.monitors[0].id)
    }

    /// What a *new* column is born at when no rule spoke: the global default-width hook.
    fn new_column_width(&self, monitor: MonitorId) -> ColumnWidth {
        self.column_width(monitor, self.default_width)
    }

    /// The same hook resolved against one monitor, whoever named the value - the global
    /// key or a rule's own `default-width` (ticket 21). One value, one arithmetic, two
    /// authors: a rule that computed its fraction anywhere else would drift from the
    /// global one the first time the layout area changed.
    fn column_width(&self, monitor: MonitorId, width: DefaultWidth) -> ColumnWidth {
        match self.monitor(monitor) {
            Some(m) => width.column(self.area(m).w, self.gap(m)),
            // Before the first topology there is no monitor to take a fraction of.
            None => width.column(0.0, 0.0),
        }
    }

    /// **The one call that classifies a window** - the rules, the predicates and the
    /// three seeding names, in one place instead of four steps a caller sequenced by
    /// memory. The directory holds config types, and never a second model type beside
    /// [`Workspaces`] (see [`crate::model::classify`]).
    fn classify(&mut self, attrs: &WindowAttrs, at_ms: u64) -> Classified {
        // **Only a monitor that is on the desk right now.** The names are the shell's
        // enumeration and the ids are Win32's handles, which sleep and wake re-issue: a
        // name answering to a handle no topology carries any more would seat the window
        // on a workspace no bar, overview or verb can reach, while the automaton keeps
        // holding its rectangle on the glass. Unresolved instead - a missing target.
        let outputs: Vec<config::Output> = self
            .outputs
            .iter()
            .filter(|o| self.monitor(o.id).is_some())
            .cloned()
            .collect();
        classify::classify(
            &mut self.intake,
            attrs,
            &self.rules,
            Directory {
                workspaces: &self.workspaces,
                columns: &self.columns,
                outputs: &outputs,
            },
            at_ms,
        )
    }

    /// Overview on **one** monitor - the primitive the exclusion lives in: opening
    /// overview mid-scroll lowers that monitor's curtain first, and while it is up no
    /// curtain is raised there. [`Layout::toggle_overview`] raises every monitor at once
    /// and is what the user's toggle reaches.
    ///
    /// `pub` with no shell caller on purpose: the session verb raises every monitor at
    /// once, so per-monitor exclusion is reachable from outside the model only here.
    /// It is the seam `tests/curtain.rs` proves that rule at, and nothing else.
    ///
    /// **No picture, and therefore no episode**: the flight into overview is aimed at
    /// the rows, and the rows belong to the session. This door changes the state at
    /// once, which is exactly what a proof of the state's exclusion wants of it.
    pub fn overview(&mut self, monitor: MonitorId, up: bool) -> Vec<PlacementIntent> {
        self.as_seen.clear();
        let mut out = self.curtains.overview(monitor, up);
        out.push(PlacementIntent::Overview { monitor, up });
        out
    }

    // ------------------------------------------------------------------ content drag

    /// Whether a content drag is open on some monitor. The keyboard hook's copy of it
    /// decides whether `Esc` is reported.
    pub fn content_drag_open(&self) -> bool {
        !self.drag_bars.is_empty() || self.drag_seen || self.drag_guess
    }

    /// The shelf's items, in the order they were dropped.
    pub fn shelf(&self) -> &[ShelfItem] {
        &self.shelf
    }

    /// Items on the shelf as the bar shows them: none with the shelf switched off.
    fn shelf_count(&self) -> usize {
        if self.drag_switches.shelf { self.shelf.len() } else { 0 }
    }

    /// The shelf panel as published: open while the shelf is on, empty or not.
    fn shelf_list(&self) -> PlacementIntent {
        let open = self.shelf_open.filter(|_| self.drag_switches.shelf);
        PlacementIntent::ShelfPanel(open.map(|monitor| bar::ShelfPanel {
            monitor,
            why: self.shelf_why,
            anchor: self.shelf_anchor,
            cards: self.shelf.iter().rev().map(|i| bar::shelf_card(i.id, &i.load)).collect(),
            clipboard: self.clipboard.iter().map(|i| bar::shelf_card(i.id, &i.load)).collect(),
            opens_on: if self.shelf.is_empty() && !self.clipboard.is_empty() {
                bar::OpensOn::Clipboard
            } else {
                bar::OpensOn::All
            },
            new: self.shelf_new,
            selected: self.in_view_order(&self.shelf_selected).map(|i| i.id).collect(),
        }))
    }

    /// The items of `ids` as the panel shows them: columns left to right, newest first inside a
    /// column, the shelf before the history.
    fn in_view_order<'a>(&'a self, ids: &'a [u64]) -> impl Iterator<Item = &'a ShelfItem> + 'a {
        let by_column = |items: Vec<&'a ShelfItem>| {
            let mut items = items;
            items.sort_by_key(|i| bar::group_of(&i.load)); // stable: newest stays first
            items
        };
        let shelf = by_column(self.shelf.iter().rev().collect());
        let history = by_column(self.clipboard.iter().collect());
        shelf.into_iter().chain(history).filter(move |i| ids.contains(&i.id))
    }

    /// The panel asked for this selection; ids it no longer shows are dropped.
    fn shelf_select(&mut self, ids: &[u64]) -> Vec<PlacementIntent> {
        if self.shelf_open.is_none() {
            return Vec::new();
        }
        self.shelf_selected = self.in_view_order(ids).map(|i| i.id).collect();
        vec![self.shelf_list()]
    }

    /// A click on a card while something is selected: the card joins or leaves the selection.
    fn shelf_toggle_selected(&mut self, id: u64) -> Vec<PlacementIntent> {
        let mut ids = self.shelf_selected.clone();
        match ids.iter().position(|&i| i == id) {
            Some(at) => drop(ids.remove(at)),
            None => ids.push(id),
        }
        self.shelf_select(&ids)
    }

    /// The + on a card, or *Insert*: the loads go into the active window and the panel comes
    /// down, as `Win+V` does.
    fn shelf_paste(&mut self, ids: &[u64]) -> Vec<PlacementIntent> {
        let loads: Vec<LoadItem> = self.in_view_order(ids).map(|i| i.load.clone()).collect();
        if loads.is_empty() {
            return Vec::new();
        }
        self.shelf_open = None;
        vec![self.shelf_list(), PlacementIntent::Paste(loads)]
    }

    /// The clipboard changed: a copy enters at the front, an equal entry is lifted instead.
    fn clipboard_changed(&mut self, load: &LoadItem) -> Vec<PlacementIntent> {
        if !self.clipboard_on {
            return Vec::new();
        }
        // The history is bounded in count; one entry is bounded in bytes too. A text copy
        // past the cap stays on the clipboard and simply is not kept (audit F-CLIP-1).
        if matches!(load, LoadItem::Text(t) if t.len() > CLIPBOARD_TEXT_MAX) {
            return Vec::new();
        }
        // Clean first: a raw and a cleaned copy of one link are one entry, and the put-back echo is a no-op.
        let load = bar::clean_load(load.clone());
        let entry = match self.clipboard.iter().position(|i| same_load(&i.load, &load)) {
            Some(at) => self.clipboard.remove(at),
            None => {
                self.next_shelf_id += 1;
                ShelfItem { id: self.next_shelf_id - 1, load }
            }
        };
        self.clipboard.insert(0, entry);
        self.clipboard.truncate(self.clipboard_size);
        let mut out = vec![self.clipboard_kept()];
        if self.shelf_open.is_some() {
            out.push(self.shelf_list());
        }
        out
    }

    /// The launcher's history came or changed, or the launcher went. Nothing is lost on either way: what was
    /// copied while it was away stays in its place among its entries, and when it goes its entries stay.
    fn clipboard_lent(&mut self, lent: &Option<(Vec<ShelfItem>, usize)>) -> Vec<PlacementIntent> {
        let Some((items, lead)) = lent.as_ref().filter(|_| self.clipboard_on) else { return Vec::new() };
        let ours = self.clipboard.iter().filter(|i| i.id & LENT == 0 && !items.iter().any(|l| same_load(&bar::clean_load(l.load.clone()), &i.load)));
        let (new, old) = items.split_at((*lead).min(items.len()));
        let mut list: Vec<ShelfItem> = new.iter().chain(ours).chain(old).cloned().collect();
        list.truncate(self.clipboard_size);
        if list == self.clipboard {
            return Vec::new();
        }
        self.clipboard = list;
        let mut out = vec![self.clipboard_kept()];
        if self.shelf_open.is_some() {
            out.push(self.shelf_list());
        }
        out
    }

    fn clipboard_kept(&self) -> PlacementIntent {
        // A picture's file lives while the history or the shelf holds it.
        let paths = self.clipboard.iter().chain(&self.shelf).filter_map(|i| match &i.load {
            LoadItem::Files(p, _, _) => Some(p.iter().cloned()),
            _ => None,
        });
        PlacementIntent::ClipboardKept(paths.flatten().collect())
    }

    /// A click on a history card: the entry goes to the front and its load back on the
    /// clipboard. The write's echo lifts the same entry again, which changes nothing.
    fn clipboard_put_back(&mut self, id: u64) -> Vec<PlacementIntent> {
        let Some(at) = self.clipboard.iter().position(|i| i.id == id) else { return Vec::new() };
        let entry = self.clipboard.remove(at);
        let load = entry.load.clone();
        self.clipboard.insert(0, entry);
        let mut out = vec![self.shelf_list(), PlacementIntent::PutOnClipboard(load)];
        out.extend((id & LENT != 0).then_some(PlacementIntent::Lender { id: id & !LENT, forget: false }));
        out
    }

    /// Whether the shelf panel is up: the keyboard hook reports `Esc` for it.
    pub fn shelf_panel_open(&self) -> bool {
        self.shelf_open.is_some()
    }

    /// A click on the count opens the panel under that bar, or closes it.
    fn shelf_toggle(&mut self, monitor: MonitorId) -> Vec<PlacementIntent> {
        if !self.drag_switches.shelf {
            return Vec::new();
        }
        self.shelf_open = if self.shelf_open == Some(monitor) { None } else { Some(monitor) };
        self.shelf_why = bar::PanelOpen::Click;
        self.shelf_anchor = bar::PanelAnchor::Button;
        self.shelf_new = None;
        vec![self.shelf_list()]
    }

    /// The × on a card (ids are disjoint, so this is the shelf's or the history's alone).
    fn shelf_remove(&mut self, id: u64) -> Vec<PlacementIntent> {
        self.shelf.retain(|i| i.id != id);
        self.clipboard.retain(|i| i.id != id);
        self.shelf_selected.retain(|&i| i != id);
        self.shelf_new = None;
        if self.shelf.is_empty() && self.clipboard.is_empty() {
            self.shelf_open = None;
        }
        let mut out = vec![self.shelf_list(), self.clipboard_kept()];
        out.extend((id & LENT != 0).then_some(PlacementIntent::Lender { id: id & !LENT, forget: true }));
        out.extend(self.bar_snapshot());
        out
    }

    /// An outside press or `Esc`: the panel comes down, if it was up.
    fn shelf_close(&mut self) -> Vec<PlacementIntent> {
        if self.shelf_open.take().is_none() {
            return Vec::new();
        }
        vec![self.shelf_list()]
    }

    /// A carried load at a bar. *Enter* opens the drag on that monitor, unless every
    /// bar-based switch is off - then the load changes nothing. *Drop* (only ever over
    /// *Shelf*) keeps the items and closes the drag; focus is not touched.
    fn content_drag(&mut self, e: ContentDragEvent, at_ms: u64) -> Vec<PlacementIntent> {
        match e {
            ContentDragEvent::Enter { monitor, shelvable } => {
                if bar::zones(&self.drag_switches, shelvable, 0).is_empty() {
                    // No zones to show, but the bar still knows the load is real.
                    return self.content_drag(ContentDragEvent::Witness { monitor }, at_ms);
                }
                self.drag_bars.insert(monitor, shelvable);
                self.held_closed = None;
                self.drag_guess = false;
                self.drag_over_bar = true;
                self.overview.landing = None;
                self.bar_snapshot()
            }
            ContentDragEvent::Witness { .. } => {
                self.drag_seen = true;
                self.drag_guess = false;
                Vec::new()
            }
            ContentDragEvent::Drop { items, .. } => {
                if self.drag_switches.shelf {
                    // A drop on a drag-opened panel keeps it open, as if clicked open.
                    if !items.is_empty() {
                        let held = self.held_closed.take().or(self.shelf_open.filter(|_| self.shelf_why == bar::PanelOpen::Held));
                        if let Some(m) = held {
                            self.shelf_open = Some(m);
                            self.shelf_why = bar::PanelOpen::Click;
                        }
                    }
                    for load in items {
                        self.shelf_new = Some(self.next_shelf_id);
                        self.shelf.push(ShelfItem { id: self.next_shelf_id, load: bar::clean_load(load) });
                        self.next_shelf_id += 1;
                    }
                }
                // The button-up may have closed the drag already (the hook's reaches the
                // model before OLE's Drop): the new count still has to be published.
                let closed = self.drag_bars.is_empty();
                let mut out = self.end_content_drag(at_ms);
                if closed {
                    out.extend(self.bar_snapshot());
                }
                if self.shelf_open.is_some() {
                    out.push(self.shelf_list());
                }
                out
            }
            ContentDragEvent::Over { monitor, spot } => {
                self.drag_over_bar = self.content_drag_open();
                self.overview.landing = None;
                if !self.drag_bars.contains_key(&monitor) {
                    return Vec::new();
                }
                // Refused zones are not holdable; a zone must be on this bar's layout.
                let target = spot.filter(|s| {
                    bar::zones(&self.drag_switches, self.drag_bars[&monitor], 0)
                        .iter()
                        .any(|z| z.spot == *s && z.state != bar::ZoneState::Refused)
                });
                let same = self.drag_hold.is_some_and(|(m, s, _)| m == monitor && Some(s) == target);
                if !same {
                    self.drag_hold = target.map(|s| (monitor, s, at_ms));
                }
                let mut out = self.drag_clock(at_ms);
                out.extend(self.bar_snapshot());
                out
            }
            ContentDragEvent::Leave { .. } => {
                self.drag_over_bar = false;
                self.drag_hold = None;
                self.bar_snapshot()
            }
        }
    }

    /// **The hold clock**: time arrives as `at_ms` of an *over* or of a `Tick`. A hold
    /// that has lasted the hold time acts; a scroll arrow re-arms and acts again after
    /// another hold time.
    fn drag_clock(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let Some((monitor, spot, since)) = self.drag_hold else {
            return Vec::new();
        };
        if at_ms < since.saturating_add(u64::from(self.drag_switches.hold_ms)) {
            return Vec::new();
        }
        match spot {
            ZoneSpot::Shelf => {
                self.drag_hold = Some((monitor, spot, u64::MAX));
                if !self.shelf_cfg.open_on_hold {
                    return Vec::new();
                }
                // Already open here (by click): the hold must not turn it into a held one.
                if self.shelf_open != Some(monitor) {
                    self.shelf_why = bar::PanelOpen::Held;
                    self.shelf_anchor = bar::PanelAnchor::Zone;
                }
                self.shelf_open = Some(monitor);
                self.shelf_new = None;
                vec![self.shelf_list()]
            }
        }
    }

    /// **Edge scroll on the live strip** (ticket 04): a known load with the pointer in the band
    /// at a monitor's left or right edge carries that strip along, by the shared rule
    /// ([`edge_scroll`]). Runs on ticks, measured from the monitor's edge and not the margin.
    /// Other surfaces that scroll the live strip (a tiled window's drag frame) join by widening
    /// [`Self::strip_edge_live`] and nothing else.
    fn strip_edge_tick(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let at = self.pointer.cursor();
        let mon = self.monitors.iter().find(|m| m.bounds.holds(at)).map(|m| (m.id, m.bounds));
        let pull = match mon {
            Some((_, b)) if self.strip_edge_live() => edge_scroll::ramp(at.0 - b.x, b.right() - at.0, self.edge_view.band),
            _ => 0.0,
        };
        let px = self.edge_clock.tick(pull, at_ms, &self.edge_view);
        let Some((mon, _)) = mon.filter(|_| px != 0.0) else {
            return Vec::new();
        };
        self.edge_scrolled = Some(mon);
        let from = self.workspaces.offset(mon);
        self.workspaces.set_offset(mon, from + px);
        let out = self.relayout(at_ms);
        self.after_strikes(out, at_ms)
    }

    /// **The hold over a window on the live strip** (ticket 06): a load resting
    /// [`edge_scroll::NIRI_HOLD_MS`] over one managed window activates it - focus, and the strip
    /// scrolls it into view. Independent of `hold-ms`; once per rest.
    fn live_hold_clock(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let under = (self.content_drag_open() && self.strip_edge_live()).then(|| self.window_at(self.pointer.cursor())).flatten();
        let Some(id) = under else {
            self.live_hold = None;
            return Vec::new();
        };
        let since = match self.live_hold {
            Some((w, since)) if w == id => since,
            _ => at_ms,
        };
        self.live_hold = Some((id, since));
        if at_ms < since.saturating_add(edge_scroll::NIRI_HOLD_MS) {
            return Vec::new();
        }
        self.live_hold = Some((id, u64::MAX));
        if let Some((mon, idx)) = self.column_of(id) {
            if let Some(c) = self.workspaces.strip_mut(mon).get_mut(idx) {
                c.focus = c.windows.iter().position(|w| *w == id).unwrap_or(c.focus);
            }
            self.focused = Some(id);
            self.follow(mon, idx);
        }
        let mut out = self.relayout(at_ms);
        out.push(PlacementIntent::Focus { id });
        self.after_strikes(out, at_ms)
    }

    /// Whether something is being carried over the live strip that its edges may scroll.
    fn strip_edge_live(&self) -> bool {
        use crate::model::automaton::WindowState;
        // A float's drag frame never reaches `Dragging`: it has no strip to scroll.
        let framed = self.managed.keys().any(|id| self.automaton.state(*id) == Some(WindowState::Dragging));
        (self.content_drag_open() || framed) && !self.drag_over_bar && !self.overview.open
    }

    /// **The end of a scroll**: project the strip's position with the release velocity, pick the
    /// nearest column snap (a column flush left or flush right) and settle there; the shell's
    /// spring is retargeted and so carries the velocity it had. No scroll, no change.
    // shortcut: only the monitor scrolled last is settled; a pointer that crossed to another
    // monitor mid-drag leaves the first where it was dropped. Upgrade if it is ever noticed.
    fn strip_edge_settle(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let speed = self.edge_clock.speed;
        self.edge_clock = edge_scroll::Clock::default();
        let Some(mon) = self.edge_scrolled.take() else {
            return Vec::new();
        };
        let Some(m) = self.monitor(mon) else {
            return Vec::new();
        };
        let widths = self.actual_widths(mon, m);
        let xs = positions(&widths, self.gap(m));
        let view = self.area(m).w;
        let want = self.workspaces.offset(mon) + speed * overview::THROW_S;
        let snaps = xs.iter().zip(&widths).flat_map(|(x, w)| [*x, x + w - view]);
        if let Some(best) = snaps.min_by(|a, b| (a - want).abs().total_cmp(&(b - want).abs())) {
            self.workspaces.set_offset(mon, best);
        }
        let out = self.relayout(at_ms);
        self.after_strikes(out, at_ms)
    }

    /// A press that moved more than [`DRAG_PX`] with no drag frame open: the guess.
    fn guess_drag(&mut self, to: (f64, f64)) {
        use crate::model::automaton::WindowState;
        let Some(from) = self.drag_press else { return };
        if self.drag_guess
            || !self.drag_switches.guess
            || self.overview.open
            || self.gesture.is_some()
            || (to.0 - from.0).hypot(to.1 - from.1) <= DRAG_PX
            || self.managed.keys().any(|id| self.automaton.state(*id) == Some(WindowState::Dragging))
        {
            return;
        }
        self.drag_guess = true;
    }

    /// **The hold on overview's picture**: a load held on a tile or an empty row fills a
    /// ring over twice the hold time, blinks the target's frame three times, then lands as
    /// a click there would, closing overview in the same turn. It arms only once the
    /// pointer has travelled [`overview::MOVE_PX`] since overview opened, so opening on a
    /// resting pointer never lands; leaving the target in either phase cancels.
    fn overview_clock(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        if !(self.overview.open && self.content_drag_open()) {
            return Vec::new();
        }
        let cursor = self.pointer.cursor();
        let (fx, fy) = self.overview.from;
        if (cursor.0 - fx).hypot(cursor.1 - fy) > overview::MOVE_PX {
            self.overview.armed = true;
        }
        let target = if self.overview.armed { overview::land_target(&self.overview_rows(), cursor) } else { None };
        let since = match (self.overview.landing, target) {
            (Some((k, since)), Some((n, ..))) if k == n => since,
            _ => at_ms,
        };
        self.overview.landing = target.map(|(k, ..)| (k, since));
        // niri's hold: no ring, no blinks, no published view - the click lands after 750 ms.
        let niri = self.overview_mouse.load_hold == config::LoadHold::Niri;
        let ring = if niri { 0 } else { (2 * u64::from(self.drag_switches.hold_ms)).max(1) };
        let t = at_ms.saturating_sub(since);
        let view = target.filter(|_| !niri).map(|(_, monitor, frame)| overview::LandView {
            monitor,
            frame,
            phase: if t < ring {
                overview::LandPhase::Ring(t as f64 / ring as f64)
            } else {
                overview::LandPhase::Blink(((t - ring) / overview::BLINK_MS).min(overview::BLINK_STEPS) as u8)
            },
        });
        let blinks = if niri { edge_scroll::NIRI_HOLD_MS } else { overview::BLINK_MS * overview::BLINK_STEPS };
        if target.is_some() && t >= ring + blinks {
            self.overview.landing = None;
            let mut out = self.land_view(None);
            out.extend(self.overview_click(cursor, at_ms));
            return out;
        }
        self.land_view(view)
    }

    /// The landing hold as last published, if any.
    pub fn overview_landing(&self) -> Option<overview::LandView> {
        self.overview.shown
    }

    /// Publish a landing view when it differs from the one the shell has.
    fn land_view(&mut self, view: Option<overview::LandView>) -> Vec<PlacementIntent> {
        if self.overview.shown == view {
            return Vec::new();
        }
        self.overview.shown = view;
        self.insert_hint = None; // the shell hides the hint for a landing
        let mut out = vec![PlacementIntent::OverviewLanding(view)];
        out.extend(self.decorations());
        out
    }

    fn end_content_drag(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.drag_hold = None;
        self.drag_guess = false;
        self.drag_press = None;
        // The pictures go with the drag; a strip the edge carried settles on a column.
        let mut out = self.strip_edge_settle(at_ms);
        // A panel the held load opened goes with the drag.
        if self.shelf_why == bar::PanelOpen::Held {
            self.held_closed = self.shelf_open.take();
            if self.held_closed.is_some() {
                out.push(self.shelf_list());
            }
        }
        // A known (bar-entered) load closes overview whoever opened it; a guess never does.
        let known = !self.drag_bars.is_empty() || std::mem::take(&mut self.drag_seen);
        if (std::mem::take(&mut self.drag_overview) || known) && self.overview.open {
            out.extend(self.close_overview(at_ms));
        }
        if self.drag_bars.is_empty() {
            return out;
        }
        self.drag_bars.clear();
        self.drag_over_bar = false;
        out.extend(self.bar_snapshot());
        out
    }

    // -------------------------------------------------- the overlay gestures (37, 3)

    /// **The door the three overlay surfaces come through.** The bar, the tab strip and
    /// overview report what the pointer did and decide nothing; what a press that
    /// travelled means, and what a release means, is answered here.
    ///
    /// Everything below this line used to be eight public verbs and a copy of the
    /// press-threshold-drag machine in each of two shell files - see
    /// `docs/decisions/0001-overlay-gestures-cross-the-seam.md`.
    fn overlay(&mut self, e: OverlayEvent, at_ms: u64) -> Vec<PlacementIntent> {
        // **The bar has no gesture**: one left click, one command. It is also the one
        // surface that names rather than points, because what it was published is a
        // content snapshot and not a set of rectangles.
        if let OverlaySurface::Bar { monitor, spot } = e.surface {
            return match (e.phase, spot) {
                (PointerPhase::Up, BarSpot::Land { workspace, window }) => {
                    self.land(monitor, workspace, window, at_ms)
                }
                (PointerPhase::Up, BarSpot::Window(id)) => self.land_window(id, at_ms),
                (PointerPhase::Up, BarSpot::MoveWindow { window, workspace }) => {
                    self.move_named_window(window, monitor, workspace, at_ms)
                }
                (PointerPhase::Up, BarSpot::Layer) => self.layer_click(monitor),
                (PointerPhase::Up, BarSpot::Shelf) => self.shelf_toggle(monitor),
                (PointerPhase::Up, BarSpot::Act(action)) => self.act(action, at_ms),
                _ => Vec::new(),
            };
        }
        if e.surface == OverlaySurface::Shelf(ShelfSpot::Outside) {
            return if e.phase == PointerPhase::Down { self.shelf_close() } else { Vec::new() };
        }
        // A session that closed under the gesture takes it with it: a click on a tile
        // closes overview, and whatever is left of that press is stale.
        if e.surface == OverlaySurface::Overview && !self.overview.open {
            self.gesture = None;
            return Vec::new();
        }
        match e.phase {
            PointerPhase::Down => {
                let payload = match e.surface {
                    // Resolved **now**, against the picture the finger actually came
                    // down on - the strip drags a whole column and needs no name.
                    OverlaySurface::Overview => self.overview_grab_at(e.at),
                    _ => Catch::Nothing,
                };
                // A float's carry starts aimed at its own kind; a press before the lift is applied on top.
                let target = match payload {
                    Catch::Window(id) if self.workspaces.float_seat(id).is_some() => {
                        if is_sticky(&self.floating, &self.intake, id) { CarryTarget::Sticky } else { CarryTarget::Floating }
                    }
                    _ => CarryTarget::Strip,
                };
                let strip = (e.surface == OverlaySurface::TabStrip)
                    .then(|| self.strip_under(e.at))
                    .flatten()
                    .and_then(|(mon, _, tabs)| Some((mon, *tabs.first()?)));
                self.gesture = Some(Gesture { surface: e.surface, at: e.at, payload, holding: false, spent: false, target, strip });
                // **A press on the bar's track glides the zoom there** at once, about the centre.
                match payload {
                    Catch::Bar { monitor, grab: None } => self.overview_bar_to(monitor, e.at.1, false, at_ms),
                    _ => Vec::new(),
                }
            }
            PointerPhase::Moved => self.gesture_moved(e, at_ms),
            PointerPhase::Up => {
                // **A press `Esc` already answered** (R-12a): the button is still down
                // when the cancel lands, so this release means nothing - neither a drop
                // nor a click - and reading it as either would close what `Esc` just
                // refused to close.
                if self.gesture.is_some_and(|g| g.spent && g.surface == e.surface) {
                    self.gesture = None;
                    return Vec::new();
                }
                let gesture = self.gesture.take();
                // The bar never clicks: its release only lets the canvas rest.
                if gesture.is_some_and(|g| matches!(g.payload, Catch::Bar { .. })) {
                    return self.overview_grab_end(at_ms);
                }
                // A column the tab strip handed over is released as overview's own is, whichever of the two
                // surfaces reports the button-up (the strip window may lose its capture when it hides).
                let handed = gesture.is_some_and(|g| g.holding && g.surface == OverlaySurface::TabStrip) && self.column_in_hand();
                let held = handed && matches!(e.surface, OverlaySurface::TabStrip | OverlaySurface::Overview) || gesture.is_some_and(|g| g.holding && g.surface == e.surface);
                let surface = if handed && held { OverlaySurface::Overview } else { e.surface };
                match (surface, held) {
                    (OverlaySurface::Overview, true) => {
                        self.insert_hint = None;
                        let mut out = Vec::new();
                        out.extend(self.overview_drop(e.at, at_ms));
                        out.extend(self.repicture());
                        // After the drop: the thumbnail becomes the flight (or fades with a float drop).
                        out.extend(self.decorations());
                        out
                    }
                    (OverlaySurface::TabStrip, true) => self.strip_drop(e.at, at_ms, gesture),
                    (OverlaySurface::TabStrip, false) => self.tab_click(e.at, at_ms),
                    (OverlaySurface::Overview, false) if self.overview.grab.is_some() || self.overview.caught => self.overview_grab_end(at_ms),
                    (OverlaySurface::Overview, false) => self.overview_click(e.at, at_ms),
                    (OverlaySurface::Shelf(ShelfSpot::Remove(id)), false) => self.shelf_remove(id),
                    (OverlaySurface::Shelf(ShelfSpot::Card(id)), false) if !self.shelf_selected.is_empty() => {
                        self.shelf_toggle_selected(id)
                    }
                    (OverlaySurface::Shelf(ShelfSpot::Card(id)), false) => self.clipboard_put_back(id),
                    (OverlaySurface::Shelf(ShelfSpot::Paste(id)), false) => self.shelf_paste(&[id]),
                    (OverlaySurface::Shelf(ShelfSpot::PasteSelected), false) => {
                        let ids = self.shelf_selected.clone();
                        self.shelf_paste(&ids)
                    }
                    (OverlaySurface::Shelf(_), _) | (OverlaySurface::Bar { .. }, _) => Vec::new(),
                }
            }
        }
    }

    /// **What a press on the overview overlay took hold of**, resolved now and not at
    /// the release. The plate is asked before the tile: a plate and a tile can never
    /// overlap, so the order is for the reader, not for correctness.
    fn overview_grab_at(&self, at: (f64, f64)) -> Catch {
        if let Some((monitor, grab)) = self.overview_bar_at(at) {
            return Catch::Bar { monitor, grab };
        }
        let rows = self.overview_rows();
        // A float is above its row's plates and tiles (map decision 6).
        if let Some(id) = overview::float_at(&rows, at) {
            return Catch::Window(id);
        }
        if let Some((monitor, workspace, i)) = overview::plate_at(&rows, at) {
            return Catch::Column { monitor, workspace, at: i };
        }
        match overview::strip_window_at(&rows, at) {
            Some(id) => Catch::Window(id),
            None => Catch::Nothing,
        }
    }

    /// **The threshold, crossed once.** Below it the press is still a click however
    /// many moves arrive; above it the surface's own drag has begun and every later
    /// move feeds it.
    fn gesture_moved(&mut self, e: OverlayEvent, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(g) = self.gesture.as_mut().filter(|g| g.surface == e.surface) else {
            return Vec::new();
        };
        // **A spent press is over, whatever the button is doing.** `Esc` answered it
        // and gave the column back; the finger is still down and still miles from where
        // it went down, so without this the very next move would walk straight into the
        // `!holding` branch below and lift the column again, with no press at all.
        if g.spent {
            return Vec::new();
        }
        // **The thumb follows the pointer 1:1**, about the monitor's centre; never a grab-to-pan.
        if let Catch::Bar { monitor, grab } = g.payload {
            return match grab {
                Some(grab) => self.overview_bar_to(monitor, e.at.1 - grab, true, at_ms),
                None => Vec::new(),
            };
        }
        let mut lifted = None;
        if !g.holding {
            // **Travelled, but over nothing** is a grab-to-pan: it owns its own threshold,
            // and a press that never crosses it is still a click on that spot.
            if e.surface == OverlaySurface::Overview && matches!(g.payload, Catch::Nothing) {
                // niri: empty space does not pan; the release is a click.
                if self.overview_mouse.left_drag == config::LeftDrag::Niri {
                    return Vec::new();
                }
                let from = g.at;
                return self.overview_grab_moved(from, e.at, at_ms);
            }
            if (e.at.0 - g.at.0).abs() < DRAG_PX && (e.at.1 - g.at.1).abs() < DRAG_PX {
                return Vec::new();
            }
            g.holding = true;
        }
        let (from, payload, target) = (g.at, g.payload, g.target);
        match e.surface {
            OverlaySurface::TabStrip if self.column_in_hand() => {
                self.overview_pan_moved(e.at, at_ms);
                self.aim_hint(e.at)
            }
            OverlaySurface::TabStrip => self.strip_drag(e.at),
            OverlaySurface::Overview => {
                // A window or a column lifts only past `LIFT_PX` of screen travel.
                if self.held().is_none() && lifts((e.at.0 - from.0).hypot(e.at.1 - from.1)) {
                    match payload {
                        Catch::Window(id) => self.overview_pick_up(id, from, target),
                        Catch::Column { monitor, workspace, at } => {
                            self.overview_pick_up_column(monitor, workspace, at, from)
                        }
                        Catch::Nothing | Catch::Bar { .. } => {}
                    }
                    lifted = Some(payload);
                }
                // A column in hand shows the same hint a window does, but only ever the
                // new-column bar: its aim is always a seam. `overview_aim` runs first, so the
                // hint is read off the answer this very move gave.
                let mut out = if self.held().is_some() {
                    // Before the aim, because the pull is read off the row the pointer
                    // is over and the aim is what the pan will later re-ask.
                    self.overview_pan_moved(e.at, at_ms);
                    self.aim_hint(e.at)
                } else {
                    Vec::new()
                };
                if lifted.is_some() {
                    out.extend(self.repicture());
                }
                out
            }
            // A travelled press on a row is the item leaving the list; the press is
            // answered, so the rest of it means nothing.
            OverlaySurface::Shelf(ShelfSpot::Card(id)) => {
                self.gesture = None;
                // The list closes as the item starts to leave it and stays closed. A selected
                // card takes the whole selection with it.
                let ids = if self.shelf_selected.len() > 1 && self.shelf_selected.contains(&id) {
                    self.shelf_selected.clone()
                } else {
                    vec![id]
                };
                let items: Vec<ShelfItem> = self.in_view_order(&ids).cloned().collect();
                if items.is_empty() {
                    return Vec::new();
                }
                let from_history = items.iter().all(|i| !self.shelf.iter().any(|s| s.id == i.id));
                self.shelf_open = None;
                vec![self.shelf_list(), PlacementIntent::CarryOut(items, from_history)]
            }
            OverlaySurface::Shelf(ShelfSpot::Remove(_) | ShelfSpot::Paste(_) | ShelfSpot::PasteSelected | ShelfSpot::Outside)
            | OverlaySurface::Bar { .. } => Vec::new(),
        }
    }

    /// **The landing, addressed by (monitor, workspace, window)** - the one command every
    /// pointing surface in the program speaks. The overview overlay, the tab strip and
    /// the top bar all reach the model through this and none of them through pixels:
    /// each resolves its own geometry against the very rectangles it was published, and
    /// what crosses the seam is three names.
    ///
    /// `window` is which window to land on. **`None` means the workspace itself** -
    /// whatever it was last looking at - which is what a click on the empty part of an
    /// overview row and a click on a bar pill's label both mean, and the only way to
    /// reach an empty workspace with the mouse.
    ///
    /// Two things the naming buys, and neither is a rule of its own:
    ///
    /// * a window that is in a column becomes that column's **visible** one, so the tile
    ///   a finger came down on and the window on the desktop are one window. This is the
    ///   move `focus-window-up` already makes, addressed by name instead of by direction;
    /// * a window on the floating layer **raises the layer**, because there is no
    ///   arrangement where one float is up while the rest of its layer is down.
    ///
    /// **While overview is up the landing closes it in the same turn.** There is one
    /// exit from an overview session and this is not a second one: the landing is written
    /// into the model, and closing performs the single relayout that puts it on screen.
    fn land(
        &mut self,
        monitor: MonitorId,
        workspace: usize,
        window: Option<WindowId>,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        // **Past the end is a silent refusal**, exactly as it is for the verb that names
        // a workspace by number: a workspace born by an index would be trimmed off the
        // tail on the same turn. The `max(1)` that used to be here was the third of the
        // surfaces' own fakes - a monitor with no list still showed one row and one pill,
        // so a click on it had to work - and it went with the other two when the list
        // started being created the moment a monitor is named. Keeping it would let a
        // click on workspace 0 of a monitor the model does not know through.
        if workspace >= self.workspaces.list(monitor).len() {
            return Vec::new();
        }
        // What the name actually names, answered **before** the viewport moves. A
        // surface publishes a picture and a finger comes down on it a moment later, so a
        // name that is on neither this workspace's strip nor its layer is not a landing
        // at all - it is a click on a picture that has moved on.
        let on_layer = window.is_some_and(|id| {
            self.workspaces.float_seat(id).map(|(m, ws, _)| (m, ws)) == Some((monitor, workspace))
        });
        let column = match window.filter(|_| !on_layer) {
            None => None,
            Some(id) => match self.seat_of(id) {
                Some((m, ws, col)) if (m, ws) == (monitor, workspace) => Some((id, col)),
                _ => return Vec::new(),
            },
        };

        let was = self.focused;
        let held = self.holds_foreground(monitor);
        // The workspace owns its focused window, so the one being left is written down
        // before the viewport looks away - exactly as a workspace switch does.
        if self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m) == Some(monitor) {
            self.workspaces.active_mut(monitor).focused = self.focused;
        }
        // The same slide the hotkey plays (`goto_workspace`); overview's close has its own flight.
        if !self.overview.open {
            self.block_motion(monitor, self.workspaces.active_index(monitor), workspace);
        }
        self.workspaces.set_active(monitor, workspace);
        if on_layer {
            let id = window.expect("a layer seat was found for a name");
            self.floating.note_focus(Some(id));
            self.floating.raise(monitor);
            self.focused = Some(id);
        } else {
            self.floating.note_focus(None);
            self.focused = match column {
                Some((id, col)) => {
                    if let Some(c) = self.workspaces.strip_mut(monitor).get_mut(col) {
                        if let Some(i) = c.windows.iter().position(|w| *w == id) {
                            c.focus = i;
                        }
                    }
                    // The minimal scroll that brings the column into view, which costs
                    // nothing at all for a column already on screen.
                    self.follow(monitor, col);
                    Some(id)
                }
                None => self
                    .workspaces
                    .active_workspace(monitor)
                    .and_then(|w| w.focused)
                    // Still there and still here: a remembered window since carried off
                    // to another monitor is not this workspace's focus any more.
                    .filter(|id| self.column_of(*id).map(|(m, _)| m) == Some(monitor))
                    .or_else(|| self.column_window(monitor, 0)),
            };
        }

        if self.overview.open {
            return self.close_overview(at_ms);
        }
        let mut out = self.relayout(at_ms);
        if let Some(id) = self.focused.filter(|id| Some(*id) != was) {
            out.push(PlacementIntent::Focus { id });
        }
        if on_layer {
            // The layer just came up, and z-order is the one thing no event reports -
            // so it is written even when nothing else in the model moved.
            let floats = self.floats_on(monitor);
            out.extend(self.floating.plan(monitor, floats, true));
        }
        let out = self.after_strikes(out, at_ms);
        self.foreground_leaves(held, out)
    }

    /// Which strip a window sits on across **every** workspace of every monitor, hidden
    /// ones included. Overview shows them all, so a gesture can address one that
    /// [`Layout::column_of`] - which answers for the shown workspaces only - cannot see.
    fn seat_of(&self, id: WindowId) -> Option<(MonitorId, usize, usize)> {
        self.workspaces.monitor_ids().into_iter().find_map(|m| {
            self.workspaces.list(m).iter().enumerate().find_map(|(ws, w)| {
                w.strip
                    .iter()
                    .position(|c| c.windows.contains(&id))
                    .map(|i| (m, ws, i))
            })
        })
    }

    /// Whether this monitor is showing a curtain. For tests and for the tray hint.
    pub fn curtain_up(&self, monitor: MonitorId) -> bool {
        self.curtains.is_up(monitor)
    }

    /// The refusal ring, for the on-demand dump. Read-only: the shell records nothing.
    pub fn refusals(&self) -> &RefusalRing {
        &self.intake.refusals
    }

    /// The chord table, for the keyboard hook to answer with **synchronously**. The
    /// hook may not ask the model anything: its callback has a ~300 ms budget before
    /// Windows removes it without saying so (issue 02), so it carries its own copy.
    pub fn bindings(&self) -> &Bindings {
        &self.bindings
    }

    /// Whether this window has a place in the model. The one thing the hook needs to
    /// know that only the model knows: the Snap chords are swallowed for managed
    /// windows and passed through for everybody else's.
    ///
    /// On a foreign native desktop the answer is always no. The strip is still held -
    /// dormancy holds the model, it does not throw it away - but a desktop where the
    /// program manages nothing must let Snap through, or the escape hatch is not one.
    pub fn is_managed(&self, id: WindowId) -> bool {
        self.dormancy.awake() && self.managed.contains_key(&id)
    }

    /// Whether a window rule hands this window **every** chord the program owns while it
    /// holds the foreground - `inhibit-binds`, the declared escape hatch for the Alt
    /// convention. The second thing the hook needs to know that only the model knows,
    /// and it is asked of the foreground window and of no other.
    ///
    /// Dormancy gates it for the same reason it gates [`Layout::is_managed`]: on a
    /// foreign native desktop the program manages nothing, so it takes nothing either,
    /// and there is nothing left for a rule to hand back.
    ///
    /// Note that this is **not** limited to managed windows. A rule may exclude a window
    /// and hand it the keyboard in the same breath - a full-screen game is the case the
    /// pair was written for - and a property that only worked on windows the program
    /// tiles would be silent exactly there.
    pub fn inhibits_binds(&self, id: WindowId) -> bool {
        self.dormancy.awake() && self.intake.inhibits_binds(id)
    }

    /// Does a rule keep the foreground on this window (`hold-focus`)? Not limited to
    /// managed windows, for the reason [`Layout::inhibits_binds`] is not: a full-screen
    /// game a rule refuses to tile is the case it is written for.
    pub fn holds_focus(&self, id: WindowId) -> bool {
        self.dormancy.awake() && self.intake.holds_focus(id)
    }

    /// Every window the model authors the placement of. The one thing the **resync's**
    /// rescue scan needs to know that only the model knows (ticket 36): rescue asks
    /// "is this window off the desktop", and while the manager is alive its own
    /// dead-parked windows are off it by design - dragging them back would be a fight
    /// with the layout that had just been recomputed.
    pub fn managed_ids(&self) -> Vec<WindowId> {
        self.managed.keys().copied().collect()
    }

    /// A window the model neither holds nor follows: seen again unchanged, it changes nothing.
    pub fn is_foreign(&self, id: WindowId) -> bool {
        !self.managed.contains_key(&id) && self.automaton.state(id).is_none()
    }

    /// What the automaton expects of a managed window: its state and its last target.
    pub fn expectation(&self, id: WindowId) -> Option<(crate::model::automaton::WindowState, Target)> {
        self.managed.contains_key(&id).then(|| self.automaton.expectation(id)).flatten()
    }

    /// **niri's rule for a workspace's last window** (`stay-on-empty-workspace`): the
    /// viewport stays on the emptied workspace. Asked by the shell when the foreground
    /// moved to `next` because `closed` stopped standing - Windows' z-order pick, not
    /// the person's - and true when following it would switch to a hidden workspace
    /// while `closed` was the last thing on the one being shown.
    pub fn stays_on_emptied(&self, closed: WindowId, next: WindowId) -> bool {
        if !self.stay_on_empty || self.overview.open {
            return false;
        }
        let shown_float = |id| self.workspaces.float_seat(id).filter(|s| s.2).map(|s| s.0);
        let Some(mon) = self.column_of(closed).map(|(m, _)| m).or_else(|| shown_float(closed)) else {
            return false;
        };
        let emptied = self.workspaces.active_workspace(mon).is_some_and(|w| {
            w.strip.iter().flat_map(|c| &c.windows).chain(w.floats.keys()).all(|x| *x == closed)
        });
        let hidden = match self.seat_of(next) {
            Some((m, ws, _)) => self.workspaces.active_index(m) != ws,
            None => self.workspaces.float_seat(next).is_some_and(|s| !s.2),
        };
        emptied && hidden
    }

    /// The one entry point. Everything else in this module is reached from here.
    pub fn handle(&mut self, event: &DomainEvent) -> Vec<PlacementIntent> {
        // A selection lives as long as the panel it was made on: every close forgets it, and an
        // item that left (the history's cap, a move out) leaves it.
        if self.shelf_open.is_none() {
            self.shelf_selected.clear();
        }
        let (shelf, clipboard) = (&self.shelf, &self.clipboard);
        self.shelf_selected.retain(|id| shelf.iter().chain(clipboard).any(|i| i.id == *id));
        let mut out = self.dispatch(event);
        // Whatever else is heard may leave work for the next observation's pass.
        let still = match event {
            DomainEvent::WindowObserved { .. } => true,
            DomainEvent::Tick { .. } => out.is_empty(),
            _ => false,
        };
        if !still {
            self.as_seen.clear();
        }
        out.extend(self.finish_closing());
        // **The real foreground changes once, on exit.** Focus inside overview is the
        // model's own: the keyboard verbs still move it and the picture follows it, but
        // the single Win32 change is the one `close_overview` emits when the session
        // ends (issue 19). Closing has already cleared the flag by the time it pushes
        // its own, so the exit's foreground target is never swallowed here.
        // The same holds while a content drag is open and the keyboard helper is on: a
        // foreground change would cut the source's drag. The drop's own focus is emitted
        // after the drag has closed.
        // Only a keyboard verb obeys the `keyboard` switch; our own helpers' focus (holds,
        // landings) is withheld regardless.
        let helper = !matches!(event, DomainEvent::Key { .. });
        if self.overview.open
            || (self.content_drag_open() && (self.drag_switches.keyboard || self.drag_guess || helper))
        {
            return out
                .into_iter()
                .filter(|i| !matches!(i, PlacementIntent::Focus { .. }))
                .collect();
        }
        out
    }

    fn dispatch(&mut self, event: &DomainEvent) -> Vec<PlacementIntent> {
        // On a foreign native desktop nothing below this line runs and nothing is
        // recorded, which is what makes waking a full rescan rather than a replay.
        if let Some(out) = self.dormancy.gate(event) {
            return out;
        }
        let at = event.at_ms();
        match event {
            // **The reality resync**, and the whole of it. Monitor plug and unplug, a
            // scale change, sleep, RDP and a user switch all arrive as this one event,
            // and all of them are a resync and never an exit. Everything a resync has
            // to recompute - viewports, presets, presence, parking - is what `relayout`
            // recomputes from fractions on every pass anyway; the one thing it cannot
            // do is move the workspaces of a monitor that is *gone*, which is
            // `model::resync`'s single job.
            DomainEvent::Topology {
                monitors, desktop, ..
            } => {
                for (id, mon) in resync::migrate(&mut self.workspaces, monitors) {
                    if let Some(rec) = self.managed.get_mut(&id) {
                        rec.monitor = mon;
                    }
                }
                // A monitor that woke under a new handle keeps what the layout knows of it
                // outside the workspace lists: where the user works, a sunken layer
                // (audit F-MON-3).
                for (from, to) in self.workspaces.take_renames() {
                    if self.active_monitor == Some(from) {
                        self.active_monitor = Some(to);
                    }
                    self.floating.rename(from, to);
                }
                self.monitors.clone_from(monitors);
                self.desktop = *desktop;
                // **Every monitor gets its ten here, not at the readers.** The list is
                // what holds the slots (`workspace::SLOTS`), and `Workspaces::list` is a
                // read that cannot create one - so before ADR 0003 the bar and overview
                // each faked a single workspace for a monitor nothing had been placed
                // on. Creating the list the moment the monitor is named deletes both
                // fakes. This sits after `resync::migrate` so that a returning monitor's
                // own workspaces are back in their slots before the list is filled out
                // around them.
                for m in monitors {
                    self.workspaces.list_mut(m.id);
                }
                if std::mem::take(&mut self.deal_owed) {
                    let _ = self.deal_names();
                }
                // No strike pass: a resync never asks the automaton anything, so nothing
                // here can have struck a window out - see `after_strikes`.
                self.relayout(at)
            }

            DomainEvent::WindowObserved {
                attrs,
                frame,
                minimized,
                monitor,
                ..
            } => {
                let said = (attrs.clone(), *frame, *minimized, *monitor);
                let same = self.as_seen.get(&attrs.id) == Some(&said);
                let monitor = &self.known_monitor(*monitor, *frame);
                let mut out = Vec::new();
                let held = self.managed.contains_key(&attrs.id);
                // Reality's always-on-top bit, read afresh like every other style bit.
                // The predicate sends such a window to the floating layer; the layer
                // then never writes to it, because the bit is never ours to strip.
                self.floating
                    .note_topmost(attrs.id, attrs.has_ex_style(WS_EX_TOPMOST));
                // **One call**: the window rules re-read on every event and every rescan
                // (issue 20), the predicates run in full, and the two seeding names
                // resolved. Nothing here is cached - the whole point of a predicate
                // property is that the window that goes fullscreen and loses its frame
                // keeps obeying it, and a "no" that was cached would never catch the
                // splash that became a main window.
                let mut fullscreen = self.reads_fullscreen(attrs.id, frame, *monitor);
                if fullscreen && self.verb_left.contains(&attrs.id) {
                    fullscreen = false;
                } else {
                    self.verb_left.remove(&attrs.id);
                }
                // One that opened fullscreen was tiled for it, and stays tiled once our own
                // placement took it off its monitor's edges.
                self.intake.set_fullscreen(attrs.id, fullscreen || self.born_full.contains(&attrs.id));
                let seen = self.classify(attrs, at);
                // **Opening fullscreen is not asking for it**: a game or a player that
                // starts covering its monitor is tiled like any window (it still passes the
                // frameless tier above as a column), and stays tiled; the verb or an
                // `open-fullscreen` rule is how it gets the whole monitor.
                if fullscreen && !held && !seen.caught.fullscreen {
                    self.born_full.insert(attrs.id);
                }
                let fullscreen = fullscreen && (seen.caught.fullscreen || !self.born_full.contains(&attrs.id));
                match seen.caught.corners {
                    Some(c) => self.rule_corners.insert(attrs.id, c),
                    None => self.rule_corners.remove(&attrs.id),
                };
                match (seen.caught.active_opacity, seen.caught.inactive_opacity) {
                    (None, None) => self.rule_opacity.remove(&attrs.id),
                    pair => self.rule_opacity.insert(attrs.id, pair),
                };
                self.rule_identity.insert(attrs.id, attrs.identity.clone());
                match seen.caught.float_size {
                    Some(s) => self.rule_float_size.insert(attrs.id, s),
                    None => self.rule_float_size.remove(&attrs.id),
                };
                out.extend(self.apply_change(&seen, *frame, *monitor));
                // The fact lives on the column it names; a window that is not on a strip
                // (a float, a refused one) has nothing to carry it.
                // Only the window the column names can leave it: a parked peer observed at
                // its own size says nothing about the fullscreen one.
                // A rule's window that opened framed goes fullscreen by the verb, once.
                let by_rule = !held && !fullscreen && seen.caught.fullscreen;
                let state = fullscreen.then_some(Fullscreen::App(attrs.id)).or(by_rule.then_some(Fullscreen::Verb(attrs.id)));
                let mut entered = false;
                for strip in self.workspaces.all_strips_mut() {
                    for c in strip.iter_mut().filter(|c| c.windows.contains(&attrs.id)) {
                        match (state, c.fullscreen) {
                            (Some(_), None) => {
                                entered = true;
                                c.fullscreen = state;
                            }
                            (None, Some(Fullscreen::App(w))) if w == attrs.id => c.fullscreen = None,
                            _ => {}
                        }
                    }
                }
                self.automaton.set_unstruck(
                    attrs.id,
                    fullscreen || self.born_full.contains(&attrs.id) || seen.caught.floating == Some(false),
                );
                // The window that holds the foreground went fullscreen: the viewport lands
                // flush on it, as focusing any column does.
                if let (true, Some(f)) = (entered, self.focused) {
                    if let Some((mon, i)) = self.column_of(f).filter(|_| f == attrs.id) {
                        self.follow(mon, i);
                    }
                }
                if let Some(rec) = self.managed.get_mut(&attrs.id) {
                    rec.minimized = *minimized;
                    rec.resizable = attrs.style & (WS_THICKFRAME | WS_MAXIMIZEBOX)
                        == WS_THICKFRAME | WS_MAXIMIZEBOX;
                    // Identity is re-read on every observation, so this is too: a
                    // program that was updated under a running window keeps the path it
                    // now has, and the bar's icon follows without a rule of its own.
                    rec.exe.clone_from(&attrs.identity.exe);
                    // Maximization is placement, so it is ours to remove - and only a
                    // placement-restore call can remove it. The transition is what
                    // matters: a window still maximized after we asked is resistance,
                    // and resistance is the automaton's business, not a second restore.
                    let now = attrs.has_style(WS_MAXIMIZE);
                    if now && !rec.maximized {
                        rec.maximized = true;
                        // The **button**, pressed on a window that already lives in a
                        // column, means "this column, full viewport width" - not "this
                        // window, full screen". A window merely *arriving* maximized
                        // means nothing of the sort and is simply tiled at its default
                        // width (ticket 25). The two are told apart by whether the
                        // window has ever been given a target: a fresh adoption has not.
                        let by_button = self.assigned.contains_key(&attrs.id);
                        // Either way the window is never left OS-maximized in a column,
                        // and only a placement-restore call can take that away.
                        self.force_restore(attrs.id);
                        if by_button {
                            if let Some((mon, i)) = self.column_of(attrs.id) {
                                self.workspaces.strip_mut(mon)[i].width.toggle_full();
                                self.focused = Some(attrs.id);
                                self.follow(mon, i);
                            }
                        }
                    } else if !now {
                        rec.maximized = false;
                    }
                }
                // The 1 s rescan is the other way a lost event surfaces, so a rescan
                // frame is read exactly like a move.
                out.extend(self.automaton.handle(event));
                self.record_floor(attrs.id, *frame);
                self.saw(attrs.id, *frame);
                // A frame arrived: whatever the curtain was waiting to verify for this
                // window has now been read, however it got here.
                out.extend(self.curtains.verified(attrs.id));
                let was_lifted = self.lifted(attrs.id);
                self.drag_hint(attrs.id, *frame);
                if !was_lifted && self.lifted(attrs.id) {
                    out.push(PlacementIntent::DragOpacity { id: attrs.id, level: DragLevel::Hidden });
                }
                // **A window the model neither held nor took moved nothing**: it is on no
                // strip, layer or bar, so a pass would recompute the picture it already
                // has. The 1 s rescan reads hundreds of these - tooltips, hidden helpers -
                // and the pass was 97% of what each one cost (17 us -> 0.6 us, bench).
                let foreign = !held
                    && !self.managed.contains_key(&attrs.id)
                    && self.automaton.state(attrs.id).is_none()
                    && out.is_empty();
                // **Nor did a held one that is what it was**: the rescan says so of every window each second,
                // each time a pass, and its own tick makes the one there is to make.
                if !foreign && !(same && out.is_empty()) {
                    out.extend(self.relayout(at));
                    self.as_seen.insert(attrs.id, said);
                }
                let mut out = self.after_strikes(out, at);
                // **Windows activates a newborn before it is visible** (measured: the
                // foreground event reads it `not-visible`, adoption follows on SHOW), so
                // its activation was heard for a window not held yet - and is never said
                // again, since the window already has the foreground. Heard now.
                if !held && self.activation == Some(attrs.id) && self.managed.contains_key(&attrs.id) {
                    out.extend(self.dispatch(&DomainEvent::FocusObserved {
                        id: attrs.id,
                        monitor: *monitor,
                        has_owner: attrs.has_owner,
                        at_ms: at,
                    }));
                }
                out
            }

            DomainEvent::WindowMoved { id, frame, .. } => {
                let mut out = self.automaton.handle(event);
                self.record_floor(*id, *frame);
                self.saw(*id, *frame);
                out.extend(self.relayout(at));
                out.extend(self.curtains.verified(*id));
                self.after_strikes(out, at)
            }

            // The spring came to rest. That buys the one-shot frame-bounds
            // verification and nothing else - lowering is settle *plus* verify.
            DomainEvent::CurtainSettled { monitor, .. } => self.curtains.settled(*monitor, at),
            // The window was placed in its slot under the thumbnail, hidden; now it shows.
            DomainEvent::DragFlightSettled { id, .. } => {
                if self.flight_id() != Some(*id) {
                    return Vec::new();
                }
                // Overview: the tile that was held back is drawn now.
                let mut out = self.settle_flight();
                out.extend(self.decorations());
                out
            }

            DomainEvent::OverviewArrived { monitor, .. } => {
                if let Some(arrived) = self.overview.closing.get_mut(monitor) {
                    *arrived = true;
                }
                Vec::new()
            }

            DomainEvent::WindowVanished { id, .. } => {
                let mut out = Vec::new();
                if self.intake.forget(*id).is_some() {
                    out.push(PlacementIntent::Release { id: *id });
                }
                out.extend(self.drop_window(*id));
                out.extend(self.automaton.handle(event));
                // No strike pass: the automaton's answer to a death is to forget the
                // window and say nothing, so there is no strike to act on - and a dead
                // window could not be given to the floating layer anyway. See
                // `after_strikes`.
                out.extend(self.relayout(at));
                out.extend(self.repicture());
                // A carry the window died in is over: its thumbnail goes with it.
                if self.overview.open {
                    out.extend(self.decorations());
                }
                out
            }

            DomainEvent::MinimizedChanged { id, minimized, .. } => {
                if let Some(rec) = self.managed.get_mut(id) {
                    rec.minimized = *minimized;
                }
                // Reality answered the click, either way: the ask is spent.
                self.restoring.remove(id);
                // Unparking a minimized window is one placement-restore call rewriting
                // the normal rectangle with restore semantics: a plain move reports
                // success, does nothing, and leaves the window off the desktop (18).
                //
                // At the rectangle the **coming** pass computes, never the one it left:
                // its column gave up its width while it was gone, so the strip closed
                // over the hole and the old rectangle is somebody else's now. Asking
                // for the restore this way also buys the mandatory re-check for free -
                // toolkit bounds caches are known to undo the rewrite.
                if !*minimized && self.strip_member(*id) {
                    self.force_restore(*id);
                }
                // A minimized column has left the screen exactly as a closed one has, so
                // focus is handed on by the same rule rather than to Windows' z-order.
                let mut out = Vec::new();
                if *minimized && self.focused == Some(*id) {
                    if let Some((mon, idx)) = self.column_of(*id) {
                        let back = self.way_back(*id);
                        let gone = self.workspaces.strip(mon).get(idx).is_some_and(|c| self.collapsed(c));
                        out.extend(self.hand_off(mon, idx, gone, back));
                    }
                }
                out.extend(self.automaton.handle(event));
                // A window adopted while minimized was never placed; now it can be -
                // and one that just left takes its column's width with it.
                out.extend(self.relayout(at));
                // Silent behind overview, like a window that vanished: the picture is told.
                out.extend(self.repicture());
                self.after_strikes(out, at)
            }

            DomainEvent::DragEnded {
                id, drop_point, cause, ..
            } => {
                // The drop point decides the window's new place on the strip, and the
                // new target must be assigned *before* the automaton closes the latch:
                // the latch closing re-applies whatever target the window holds.
                //
                // Unless the frame was a border drag and the experimental toggle is on
                // (ticket 33), in which case the gesture was a resize and not a move -
                // and a resize must not also carry the column to another seam.
                // A window that died while lifted is on no strip and stays so.
                // A carry handed to overview is released there: the button-up and the move loop's end are one
                // drop, whichever comes first, and the second changes nothing.
                if self.held_from_strip().is_some_and(|c| c.id() == Some(*id)) {
                    self.insert_hint = None;
                    let mut out = match cause {
                        DragEndCause::ButtonUp | DragEndCause::MoveSizeEnd => self.overview_drop(*drop_point, at),
                        // A deaf program's timeout puts the window back; a window that died leaves nothing in hand.
                        DragEndCause::Timeout => self.overview_cancel(),
                        DragEndCause::WindowGone => {
                            self.carry = None;
                            Vec::new()
                        }
                    };
                    out.extend(self.repicture());
                    out.extend(self.decorations());
                    out.extend(self.automaton.handle(event));
                    return out;
                }
                // What the handover already settled - by a drop, `Esc` or the close - is not settled twice.
                if matches!(cause, DragEndCause::ButtonUp | DragEndCause::MoveSizeEnd)
                    && self.carry.is_none()
                    && (self.overview.open && self.overview.passed_in.contains(id) || self.overview.late_ends.contains(id))
                {
                    return self.automaton.handle(event);
                }
                let gone = *cause == DragEndCause::WindowGone && self.lifted(*id);
                let lift = self.lift_of(*id);
                // The second end of a drop into the strip (button-up, then the move loop's end, in
                // either order): the same drop, and its flight is still under way.
                if lift.is_none() && self.flight_id() == Some(*id) && *cause != DragEndCause::WindowGone {
                    return self.automaton.handle(event);
                }
                // A flight a drag end finds pending lands first: it is replaced below.
                let landed = self.settle_flight();
                // The second end of a drop onto the floating layer: the move loop is over now.
                let pending = self.refloat.take();
                if let Some((_, rect)) = pending.filter(|(r, _)| *r == *id && lift.is_none()) {
                    if *cause == DragEndCause::MoveSizeEnd {
                        self.workspaces.note_float(*id, rect);
                        self.seeded_floats.insert(*id);
                        self.assigned.remove(id);
                        let mut out = landed;
                        // Still pending through this pass, so the curtain leaves it out: it lands, it
                        // does not fly from the column size the move loop just put back.
                        self.refloat = pending;
                        out.extend(self.relayout(at));
                        self.refloat = None;
                        // Hidden until now: the move loop's last write never shows.
                        out.push(PlacementIntent::DragOpacity { id: *id, level: DragLevel::Normal });
                        return out;
                    }
                }
                // A float in hand is dimmed only while aimed at the strip.
                let dimmed = lift.as_ref().is_some_and(|l| l.carried() || self.cued(l));
                let mut flies = false;
                let mut pin_owed = None;
                if !gone && !lift.as_ref().is_some_and(|l| l.resizing) && !self.took_native_resize(*id) {
                    // The pin the drop asks for, once, with the landing: sticky pins, any other target
                    // unpins a pinned window - and a window a rule keeps sticky is never asked anything.
                    if let Some(l) = lift.as_ref().filter(|l| !l.is_column()) {
                        let pin = l.target == CarryTarget::Sticky;
                        if *cause != DragEndCause::Timeout && self.pin_owed(*id, pin) {
                            pin_owed = Some(PlacementIntent::PinWindow { id: *id, pinned: pin });
                        }
                    }
                    let (target, float) = lift.as_ref().map_or((CarryTarget::Strip, false), |l| (l.target, l.float));
                    match target {
                        // A float aimed at the layer stays where it was dropped, as it always did.
                        CarryTarget::Floating | CarryTarget::Sticky if float => {}
                        CarryTarget::Floating | CarryTarget::Sticky => self.drop_float(*id, *drop_point, lift.as_ref().map_or((0.0, 0.0), |l| l.grip)),
                        CarryTarget::Strip => {
                            if float {
                                self.leave_floating_layer(*id);
                            }
                            self.reinsert_at(*id, *drop_point);
                            // The thumbnail flies into the slot; the window stays hidden till it lands.
                            flies = dimmed && lift.as_ref().is_some_and(Carry::at_strip);
                        }
                    }
                }
                self.flight = flies.then(|| Flight { id: *id, mates: Vec::new() });
                // A floating drop heard at the button-up waits for the move loop's end to show.
                let waits = *cause == DragEndCause::ButtonUp && self.refloat.is_some_and(|(r, _)| r == *id);
                let opaque = (!gone && dimmed && !flies && !waits).then_some(PlacementIntent::DragOpacity { id: *id, level: DragLevel::Normal });
                self.end_lift();
                self.frame_since = None;
                // The seam dies with the gesture that needed it, before the pass that
                // publishes what is left - which, at rest, is the focus ring and
                // nothing else.
                self.seam = None;
                // A strip the frame carried to the edge settles on a column.
                let mut out = self.strip_edge_settle(at);
                out.extend(landed);
                out.extend(self.relayout(at));
                out.extend(pin_owed);
                // Shown after the placement above: a float lands where its picture was, not where
                // the move loop last had it.
                out.extend(opaque);
                // No slot to fly to, no hint, so nothing to wait for: the window shows at the drop.
                if self.flight.is_some() && self.flight_slot().is_none() {
                    out.extend(self.settle_flight());
                    out.extend(self.decorations());
                }
                out.extend(self.automaton.handle(event));
                self.after_strikes(out, at)
            }

            // Only chords the hook swallowed ever get here, and the table that decided
            // to swallow is the same one that names the verb - with one exception, which
            // is the row above.
            DomainEvent::Key { chord, .. } => {
                // `Esc` takes the shelf panel down first; a second one ends a drag or overview.
                if chord.vk == input::VK_ESCAPE && chord.modifiers == 0 && self.shelf_panel_open() {
                    return self.shelf_close();
                }
                // **`Esc` ends a content drag** (the hook reports it and lets it through).
                if chord.vk == input::VK_ESCAPE && chord.modifiers == 0 && self.content_drag_open() {
                    // With overview up too, the one key ends both.
                    let mut out = self.end_content_drag(at);
                    if self.overview_open() {
                        out.extend(self.close_overview(at));
                    }
                    return out;
                }
                // **`Esc` closes overview.** Not a row of the binding table, because the
                // table is flat and matches whole chords: such a row would swallow `Esc`
                // globally and always (ticket 37). The session is the whole gate, the hook
                // swallows it on the same condition ([`input::Gate::overview_open`]), and
                // this is where the session hears it.
                if self.overview_open()
                    && chord.vk == input::VK_ESCAPE
                    && chord.modifiers == 0
                {
                    // **A column or window in hand is given back, not the session
                    // closed** (R-12): the same placing path a drop uses, addressed at
                    // its own origin, and overview stays up.
                    if self.held().is_some() || self.gesture.is_some_and(|g| g.holding) {
                        // **The press stays alive, spent** (R-12a): the button is still
                        // down, and clearing the gesture outright let its eventual
                        // release fall through to `overview_click`, closing overview -
                        // exactly the meaning `Esc` just refused it.
                        if let Some(g) = &mut self.gesture {
                            g.holding = false;
                            g.spent = true;
                        }
                        self.insert_hint = None;
                        let mut out = Vec::new();
                        out.extend(self.overview_cancel());
                        out.extend(self.decorations());
                        return out;
                    }
                    return self.toggle_overview(at);
                }
                // **The bare keys that walk overview** ([`input::OVERVIEW_KEYS`]): `Enter`
                // leaves where the frame is, and the arrows are the focus verbs - along
                // the strip, and up and down the monitor's workspaces, empty ones
                // included, since each is one of the ten - with a load in hand too, as
                // the wheel does.
                let bare = if self.overview_open() && chord.modifiers == 0 {
                    let Some((mon, _, col)) = self.frame_position() else {
                        return Vec::new();
                    };
                    match chord.vk {
                        input::VK_RETURN => return self.close_overview(at),
                        input::VK_UP => Some(Action::WorkspaceUp),
                        input::VK_DOWN => Some(Action::WorkspaceDown),
                        input::VK_OEM_PLUS | input::VK_ADD => Some(Action::OverviewZoomIn),
                        input::VK_OEM_MINUS | input::VK_SUBTRACT => Some(Action::OverviewZoomOut),
                        input::VK_LEFT | input::VK_RIGHT => {
                            let right = chord.vk == input::VK_RIGHT;
                            // Off the end of the strip - or along an empty one, which is
                            // all end - the frame goes on to the next monitor.
                            if col.map_or(true, |i| self.step_column(mon, i, right).is_none()) {
                                return self.overview_cross(mon, right, at);
                            }
                            Some(if right { Action::FocusColumnRight } else { Action::FocusColumnLeft })
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                let Some(action) = bare.or_else(|| self.bindings.action(*chord)) else {
                    return Vec::new();
                };
                let was_open = self.overview_open();
                let mut out = self.act(action, at);
                // **Every verb works inside overview** and moves only the model - the
                // relayout is silent while the session is up - so the picture is redrawn
                // here, or the frame and the tiles would stand where the verb left them.
                // Not on the keystroke that opened the session: its flight comes first.
                if was_open && self.overview_open() {
                    // The verb's movement, spent here: the relayout that would have spent
                    // it is silent while the session is up.
                    out.push(PlacementIntent::OverviewMotion(std::mem::take(&mut self.motion)));
                    out.extend(self.repicture());
                }
                out
            }

            // Only pointer events the mouse hook swallowed - plus the left button
            // coming up, which is passed through and reported both - ever get here.
            DomainEvent::Pointer { input, .. } => self.pointer(*input, at),

            DomainEvent::Cursor { at: p, fullscreen, .. } => self.hot_corner(*p, fullscreen, at),

            DomainEvent::Overlay { event, .. } => self.overlay(*event, at),

            DomainEvent::OverviewPan { button, phase, at: pos, .. } => self.overview_button_pan(*button, *phase, *pos, at),

            DomainEvent::OverviewCaught { monitor, camera, .. } => self.overview_caught(*monitor, camera),

            DomainEvent::ContentDrag { event, .. } => self.content_drag(event.clone(), at),

            DomainEvent::ClipboardChanged { load, .. } => self.clipboard_changed(load),
            DomainEvent::ClipboardLent { lent, .. } => self.clipboard_lent(lent),

            DomainEvent::ShelfSelect { ids, .. } => self.shelf_select(ids),

            DomainEvent::CarryOutEnded { id, end, .. } => match (end, self.shelf.iter().find(|i| i.id == *id)) {
                // Only files leave, and only when the target moved them.
                (CarryEnd::Moved, Some(ShelfItem { load: LoadItem::Files(..), .. })) => self.shelf_remove(*id),
                _ => Vec::new(),
            },

            // Reality authors who holds the foreground; the model authors what "the
            // column to the left" is relative to - and, since issue 15, which screen
            // that count starts on.
            DomainEvent::FocusObserved {
                id,
                monitor,
                has_owner,
                ..
            } => {
                // **The active monitor moves on any activation except a dialog's.** A
                // message box centred on the primary monitor is not where the user is
                // working, and letting it move this would drag both the keyboard and
                // the next new window with it. An activation of a window the model
                // does not manage moves it all the same - only the column stays.
                if !has_owner {
                    self.active_monitor = Some(*monitor);
                }
                // The same activation said twice is not a second activation. This is
                // the whole of the idempotence: everything below either recomputes to
                // what it already is, or is gated on this.
                let fresh = self.activation != Some(*id);
                self.activation = Some(*id);
                // **Inside overview an activation is only recorded.** The strip may not
                // move under live thumbnails, and closing the session would hand a
                // background application the right to slam it shut.
                //
                // **So is the same activation said again while a load is carried.** Nothing of
                // ours moves the foreground during a content drag, so the source still holds
                // it - and overview, which borrowed it, hands it straight back when a landing
                // closes it. Following that would scroll the strip from the landing back to
                // the source, under the load.
                if self.overview.open || (!fresh && self.content_drag_open()) {
                    return Vec::new();
                }
                // A window on a strip - the shown workspace's or a hidden one's. Being
                // parked is not a case of its own here: the window is brought into view
                // by the reason it is parked, each of which is undone below.
                if let Some((mon, ws, col)) = self.seat_of(*id) {
                    // For a window of its own the model knows the monitor better than
                    // the event does: a *parked* window is physically off the desktop
                    // and reports whichever monitor it was parked behind (issue 13).
                    // This is not a "was it ours or foreign" discriminator - it is the
                    // strip answering a question about a window that is on it.
                    if !has_owner {
                        self.active_monitor = Some(mon);
                    }
                    if self.workspaces.active_index(mon) != ws {
                        // The workspace being left owns its focused window, written
                        // down before the viewport looks away - exactly as a keyboard
                        // workspace switch does it.
                        if self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m) == Some(mon)
                        {
                            self.workspaces.active_mut(mon).focused = self.focused;
                        }
                        self.workspaces.set_active(mon, ws);
                    }
                    // Reason 3: a non-visible tab becomes its column's visible one.
                    if let Some(c) = self.workspaces.strip_mut(mon).get_mut(col) {
                        if let Some(i) = c.windows.iter().position(|w| w == id) {
                            c.focus = i;
                        }
                    }
                    self.focused = Some(*id);
                    self.floating.note_focus(None);
                    // Reason 1: the minimal scroll that brings the column into view,
                    // which costs nothing at all for a column already on screen.
                    if self.drag_press.is_some() {
                        self.follow_owed = Some(*id);
                    } else {
                        self.follow(mon, col);
                    }
                    let mut out = self.relayout(at);
                    // Windows raises whatever it activates, so the column just clicked
                    // is on top of the layer now - measured on the live desktop. The
                    // layer goes back above it, without taking the foreground back:
                    // floats sit above strip windows, and that is not a state one
                    // activation is allowed to undo. A **sunken** layer is left alone,
                    // because down is where the user put it. Forced only for a fresh
                    // activation: z-order cannot be observed through the seam, so the
                    // re-assert is the one thing here that would otherwise speak twice.
                    if !self.floating.is_sunken(mon) {
                        let floats = self.floats_on(mon);
                        out.extend(self.floating.plan(mon, floats, fresh));
                    }
                    return self.after_strikes(out, at);
                }
                // **Focusing a float raises the whole layer.** There is no arrangement
                // where one float is up while the rest of its layer is down, and
                // Windows has raised this one by activating it anyway.
                match self.workspaces.float_seat(*id) {
                    Some((mon, ws, shown)) => {
                        // A float parked with its workspace is brought into view by
                        // that reason, exactly as a strip window is: without this the
                        // taskbar button of a parked game focuses a window that stands
                        // off the desktop, and nothing comes back.
                        // The ring follows `focused`, so even a float already on screen
                        // needs the pass that republishes it.
                        let out = if shown {
                            // The strip window focus came from is the one it returns to
                            // when this float closes (audit F-LIFE-6).
                            if self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m) == Some(mon) {
                                self.workspaces.active_mut(mon).focused = self.focused;
                            }
                            self.focused = Some(*id);
                            self.relayout(at)
                        } else {
                            if !has_owner {
                                self.active_monitor = Some(mon);
                            }
                            // The workspace being left owns its focused window, written
                            // down before the viewport looks away.
                            if self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m)
                                == Some(mon)
                            {
                                self.workspaces.active_mut(mon).focused = self.focused;
                            }
                            self.workspaces.set_active(mon, ws);
                            self.focused = Some(*id);
                            self.relayout(at)
                        };
                        self.floating.note_focus(Some(*id));
                        self.floating.raise(mon);
                        let floats = self.floats_on(mon);
                        let mut out = out;
                        out.extend(self.floating.plan(mon, floats, fresh));
                        self.after_strikes(out, at)
                    }
                    None => Vec::new(),
                }
            }

            // **The whole config, arriving mid-session** (ticket 41). The same value the
            // shell hands over at startup and the same call it makes with it, so a knob
            // moved in the configurator and a knob read from the file cannot possibly
            // diverge: there is one `configure` and the seam has no second vocabulary.
            //
            // What comes back is a pass over the strip, and that is the whole of live
            // application inside the model. A changed gap or margin re-lays every column
            // because `relayout` takes both of the layout area on every pass, and a
            // changed `[[workspace]]` record re-labels the slots, which the bar's snapshot
            // in the same pass shows; a colour, a spring and the bar's height produce
            // nothing at all, because `configure` never wrote any of them. That asymmetry
            // is not enforced here - it is simply what that call does and does not touch.
            DomainEvent::Configured { config, .. } => {
                // The event carries no topology: the monitors did not change because
                // the user edited a file, so the outputs already held are what this
                // call reasserts - the same value, not a fresh enumeration.
                let outputs = self.outputs.clone();
                let held = self.clipboard.len();
                let mut out: Vec<PlacementIntent> = self
                    .configure(config, &outputs)
                    .into_iter()
                    .map(PlacementIntent::Diagnostic)
                    .collect();
                // Shelf switched off under an open panel: it comes down.
                let closed = !self.drag_switches.shelf && self.shelf_open.take().is_some();
                // History turned off or trimmed: the open panel is told, and so is the sweep.
                if self.clipboard.len() != held {
                    out.push(self.clipboard_kept());
                }
                if closed || (self.clipboard.len() != held && self.shelf_open.is_some()) {
                    out.push(self.shelf_list());
                }
                // No strike pass: `configure` returns binding diagnostics and touches no
                // episode, so the only diagnostics here are its own - see
                // `after_strikes`.
                out.extend(self.relayout(at));
                out
            }

            // Ticks (the 400 ms episode check and the 1 s rescan), acks, batch
            // outcomes and drag starts are the automaton's alone - except that a tick
            // is also the only clock a curtain past its deadline has.
            _ => {
                // **The first full observation has finished** (issue 15). The startup
                // rescan is a full `EnumWindows` pass that ends by dispatching a tick,
                // so the first tick the model ever hears is exactly that moment - and
                // every adoption of that pass, seat consumption included, has already
                // happened by the time it arrives. Two narrowed core rules hang off
                // this flag; neither may key off a clock, and there is no other event
                // that means "you have now seen the desktop".
                if let DomainEvent::PanTick { at_ms } = event {
                    // **Not a tick.** It runs one number forward and republishes the
                    // picture; the episode checks, the strike pass and the relayout
                    // that `Tick` carries have no business happening a hundred times a
                    // second, which is why this is its own event and not a faster one.
                    let mut out = self.strip_edge_tick(*at_ms);
                    out.extend(self.live_hold_clock(*at_ms));
                    out.extend(self.overview_pan_tick(*at_ms));
                    return out;
                }
                if matches!(event, DomainEvent::Tick { .. }) {
                    self.fully_observed = true;
                }
                // A drag frame opening after the guess did was a title-bar drag all along.
                if matches!(event, DomainEvent::DragStarted { .. }) {
                    (self.drag_guess, self.drag_press) = (false, None);
                }
                // A flight still pending when a new lift opens lands now: its window must show.
                let mut settled = Vec::new();
                if let DomainEvent::DragStarted { id, at_ms } = event {
                    self.overview.late_ends.retain(|i| i != id);
                    settled.extend(self.settle_flight());
                    // A floating drop whose move loop never reported its end shows now.
                    if let Some((r, _)) = self.refloat.take() {
                        settled.push(PlacementIntent::DragOpacity { id: r, level: DragLevel::Normal });
                    }
                    self.frame_since = Some(*at_ms);
                    let float = self.workspaces.float_seat(*id).is_some();
                    let cursor = self.pointer.cursor();
                    // Overview's own carry is not the frame's to touch.
                    if !self.overview.open {
                        self.carry = (float || self.column_of(*id).is_some())
                            .then(|| self.managed.get(id))
                            .flatten()
                            .map(|rec| {
                                let f = rec.last_frame;
                                let mut c = Carry::frame(*id, f, float, is_sticky(&self.floating, &self.intake, *id));
                                c.grip = f.grip_of(cursor);
                                c
                            });
                    }
                }
                let mut out = settled;
                out.extend(self.automaton.handle(event));
                if matches!(event, DomainEvent::Tick { .. }) {
                    out.extend(self.drag_clock(at));
                    out.extend(self.overview_clock(at));
                    out.extend(self.strip_edge_tick(at));
                    out.extend(self.live_hold_clock(at));
                }
                // Intents the automaton produced on its own initiative can still change
                // the strip: a re-apply is not a new layout, but a strike that floats a
                // window is.
                out.extend(self.relayout(at));
                out.extend(self.curtains.tick(at));
                // ponytail: no heartbeat here. Re-asserting the layer on every tick was
                // tried and reverted: Windows refuses to put a foreign window above the
                // **active** one at all (measured), so the retry is a fight that cannot
                // be won and never falls silent. The layer is asserted on the events
                // that mean something instead - see `model::floating`.
                self.after_strikes(out, at)
            }
        }
    }

    /// A window's verdict changed. Adoption, release and the strip <-> floating move
    /// all land here; the predicate decided, this only files the paperwork.
    ///
    /// `seen` is the whole of what [`Layout::classify`] answered - the window's identity
    /// included, which is why `id` and `exe` are no longer handed over a second time. A
    /// manual toggle builds one by hand: no rule spoke, and a user's own gesture is not
    /// a rule's doing.
    ///
    /// **Nothing to apply is the common answer**: the predicates re-run for every window
    /// every second and report a change only when the verdict actually moved.
    fn apply_change(
        &mut self,
        seen: &Classified,
        // **The whole rectangle, not only its x.** `entry_x` was all this used to
        // need; a record now also starts life knowing where its window actually is,
        // which is what lets a rule name half a floated window's birth rectangle and
        // leave the other half to reality (`niriwin-rules/01`).
        frame: Rect,
        monitor: MonitorId,
    ) -> Vec<PlacementIntent> {
        let Some(change) = seen.change.clone() else {
            // **Nothing about the verdict moved - but the rules may still have.** A rule
            // that reads a title catches a window whose title arrived after it was born,
            // and this is the door it comes through.
            return self.reseed(seen);
        };
        let id = seen.id;
        let exe = seen.exe.as_deref();
        // **Which rule caught this window and what it set** - said on a *change* of
        // verdict and never on every observation: the predicates re-run for every window
        // every second, and a line per window per second is not a log. Log only
        // (CONTEXT.md): the live view is the configurator's window picker, on demand and
        // one window at a time, because an escalation here would be a notification for
        // every window the user opens.
        let mut out: Vec<PlacementIntent> = seen
            .caught
            .diagnostic()
            .map(|(matched, applied)| {
                PlacementIntent::Diagnostic(Diagnostic::RuleApplied {
                    id,
                    matched,
                    applied,
                })
            })
            .into_iter()
            .collect();
        out.extend(match change {
            IntakeChange::Adopted(p) => {
                // The persistent strip left this window a seat: where its column was
                // and how wide. Consumed once - every later adoption of the same window
                // is an ordinary one.
                let seat = self.handoff.remove(&id);
                // **Reality is checked line by line** (CONTEXT.md, *The two gates on a
                // persistent file*). The format was believed whole; this is the other
                // gate, and it is the only place it can stand - the file is read before
                // the first observation, when there are no monitors to compare against
                // and no window has been looked at. A dead handle needs no arm at all:
                // its seat is simply never consumed and closes with the gate.
                let seat = seat.filter(|s| {
                    self.monitor(s.monitor).is_some()
                        && match (s.exe.as_deref(), exe) {
                            // Windows recycled the handle onto another program. An
                            // unreadable executable on either side is not a mismatch -
                            // the predicate's own "an unreadable property is a refusal,
                            // never a guess" cuts the other way here, because dropping
                            // a good seat costs the user a layout.
                            (Some(was), Some(now)) => was == now,
                            _ => true,
                        }
                });
                // **Where the newborn is born**, in one order of precedence:
                // seat -> **rule** -> active monitor -> physical position.
                //
                // A seat outranks everything - it is the window being put back, not
                // born, and an intentional restart was undertaken so that the layout
                // would survive it whole, hand-set width included. The reverse order
                // would let a restart quietly roll the desktop back to the config file.
                // So the rule is not even asked when a seat answered (ticket 21, closing
                // the box ticket 33 opened and 20 could not: `exclude` is a *predicate*
                // property and an excluded window never reaches this arm, so until a
                // seeding value arrived there was nothing here to outrank a seat with).
                // Then: the monitor the user is working on, once the first full
                // observation is over. Before that gate the physical monitor is all
                // there is, and it is the right answer - the startup rescan is adopting
                // windows that are already somewhere.
                //
                // **Both seeding targets, and the same sentence twice** (ticket 23): a
                // seat does not consult the rule about the column either. The resolution
                // itself already happened, inside the one call; a seat is the one thing
                // that silences it - including the diagnostic it owed - and silencing it
                // is the caller's, because only the caller knows there is a seat.
                // `open-on-pointer-monitor`: a bare slot (no output, no name) is the slot of
                // the screen the pointer is on, not the primary's.
                let bare_slot = seen.caught.slot.is_some()
                    && seen.caught.output.is_none()
                    && seen.caught.workspace.is_none();
                let pointer = self
                    .pointer_monitor
                    .filter(|m| self.open_on_pointer && self.fully_observed && self.monitor(*m).is_some());
                let (seeded, named, mut said) = match seat {
                    Some(_) => (None, None, Vec::new()),
                    None => (
                        seen.workspace.map(|(m, ws)| match pointer {
                            Some(p) if bare_slot => (p, ws),
                            _ => (m, ws),
                        }),
                        seen.column.clone(),
                        seen.said
                            .iter()
                            .cloned()
                            .map(PlacementIntent::Diagnostic)
                            .collect::<Vec<_>>(),
                    ),
                };
                // The other windows of the seat's own column, in the order the file
                // wrote them. Taken now because `insert_column` may not borrow `self`
                // twice; it is a read, and the map is never consumed.
                let peers: Vec<WindowId> = seat
                    .as_ref()
                    .and_then(|s| self.handoff_columns.get(&(s.monitor, s.workspace, s.column)))
                    .cloned()
                    .unwrap_or_default();
                let mon = match (seat.as_ref(), seeded) {
                    (Some(s), _) => s.monitor,
                    (None, Some((m, _))) => m,
                    (None, None) if self.fully_observed => pointer
                        .or(self.active_monitor)
                        .filter(|m| self.monitor(*m).is_some())
                        .unwrap_or(monitor),
                    (None, None) => monitor,
                };
                // Carried to the pointer's screen, away from focus: a launch from a menu
                // there, which Windows often leaves without the foreground.
                let to_pointer = seat.is_none()
                    && (seeded.is_none() || bare_slot)
                    && pointer == Some(mon)
                    && self.active_monitor.is_some_and(|a| a != mon);
                self.managed.insert(
                    id,
                    Managed {
                        monitor: mon,
                        entry_x: seat.as_ref().map_or(frame.x, |s| s.entry_x),
                        floor_w: 0.0,
                        floor_h: 0.0,
                        height: AssignedHeight::Auto,
                        minimized: false,
                        maximized: false,
                        birth: (frame.w, frame.h),
                        resizable: true,
                        last_frame: frame,
                        // The same read the seat's reality check was made against, so
                        // the bar never sees a blank here and nothing is read twice.
                        exe: exe.map(str::to_string),
                        // Filled in below, once the window is actually somewhere.
                        seeded: Seeded::default(),
                    },
                );
                // A seated window is being put back, not born: the restored strip
                // comes back exactly as it always has.
                if self.fully_observed && seat.is_none() && p == Placement::Column {
                    self.opening.insert(id);
                }
                match p {
                    Placement::Column => self.insert_column(
                        id,
                        match seat.as_ref().and_then(|s| s.width) {
                            Some(AssignedWidth::Preset(p)) => ColumnWidth::preset(p),
                            Some(AssignedWidth::Custom(px)) => ColumnWidth::custom(px),
                            // The rule's own `default-width`, or the global one it
                            // overrides. Both are the same hook read on the same
                            // monitor - see [`Layout::column_width`]. A seat with no
                            // width at all is a window that *was* floating and is not
                            // any more, and it is tiled like any other newcomer.
                            None => self
                                .column_width(mon, seen.caught.width.unwrap_or(self.default_width)),
                        },
                        match (seat.as_ref(), seeded) {
                            (Some(s), _) => s.workspace,
                            (None, Some((_, ws))) => ws,
                            (None, None) => self.workspaces.active_index(mon),
                        },
                        named,
                        &peers,
                    ),
                    // A floating window is still managed - the program declines to
                    // control its geometry, not to know it - and it belongs to a
                    // workspace like any other window, or a hidden workspace could not
                    // take its floating layer with it.
                    //
                    // A rule's `default-width` on a window the rule floated is inert,
                    // silently: the model does not author a float's geometry at all, so
                    // there is nothing here for the value to seed. Not an error - a
                    // combination (issue 03).
                    //
                    // **A float's seat says one thing and one only: which workspace**
                    // (ticket 35). Without it the whole floating layer of a hidden
                    // workspace would come back on the one the user happens to be
                    // looking at.
                    Placement::Floating => {
                        // A seat's own rectangle already outranks a rule (`seeded` is
                        // `None` whenever a seat answered), so a rule's size and
                        // position are read only when there was none to restore.
                        let rect = if seat.is_some() {
                            (None, None)
                        } else {
                            (seen.caught.float_size, seen.caught.float_pos.map(|p| (p, seen.caught.float_anchor)))
                        };
                        self.float_window(id, seat.as_ref().map(|s| s.workspace), rect)
                    }
                }
                // The column was fullscreen by the verb when the strip was written.
                if p == Placement::Column && seat.as_ref().is_some_and(|s| s.fullscreen) {
                    if let Some((m, idx)) = self.column_of(id) {
                        if let Some(c) = self.workspaces.strip_mut(m).get_mut(idx) {
                            c.fullscreen = Some(Fullscreen::Verb(id));
                        }
                    }
                }
                // **What the model has just put down**, and the whole of what makes a
                // later re-seed honest ([`Layout::reseed`]). A **seat** records nothing:
                // it is the user's own layout coming back from before a restart, and no
                // rule may overwrite a restored window - the same sentence the birth
                // order above says as "seat outranks rule".
                let put_down = match seat {
                    Some(_) => Seeded::default(),
                    None => self.seeding_state(id),
                };
                if let Some(rec) = self.managed.get_mut(&id) {
                    rec.seeded = put_down;
                }
                said.push(PlacementIntent::Adopt { id });
                if to_pointer {
                    // Heard as activated: the observation replays it as a real activation
                    // once the window is held (see `WindowObserved`), then the foreground.
                    self.activation = Some(id);
                    said.push(PlacementIntent::Focus { id });
                }
                said
            }
            IntakeChange::Replaced { to, .. } => {
                match to {
                    Placement::Floating => {
                        let left = self.departure(id);
                        self.float_window(id, None, (None, None));
                        // Seeded like a rule's rectangle: `saw` must not overwrite it with
                        // the size the application restored itself to.
                        let own = self.float_before.remove(&id);
                        if let Some(r) = own {
                            self.workspaces.note_float(id, r);
                            self.seeded_floats.insert(id);
                        }
                        // A float's own way back is the layer, not a column slot.
                        if let (Some(d), None) = (left, own) {
                            self.departures.insert(id, d);
                        }
                    }
                    Placement::Column => {
                        // Only a float that enters the strip *as fullscreen* is remembered;
                        // the verb records its own entry (`toggle_layer_of_window`).
                        if self.intake.is_fullscreen(id) {
                            if let Some(r) = self.workspaces.float_rect(id) {
                                self.float_before.insert(id, r);
                            }
                        }
                        self.workspaces.forget(id);
                        let mon = self.managed.get(&id).map(|r| r.monitor);
                        let ws = mon.map_or(0, |m| self.workspaces.active_index(m));
                        // Back to the slot it left, when it comes back to the strip the
                        // user is still looking at; anywhere else it is a newcomer.
                        let standing = self.strip_member(id);
                        let back = self
                            .departures
                            .remove(&id)
                            .filter(|d| !standing && Some(d.monitor) == mon && d.workspace == ws);
                        let width = match &back {
                            Some(d) => d.width.clone(),
                            None => mon.map_or_else(ColumnWidth::new, |m| self.new_column_width(m)),
                        };
                        let peers = back.as_ref().map(|d| d.peers.clone()).unwrap_or_default();
                        // No name: this is the user's own toggle out of the floating
                        // layer, and a seeding property is not re-asserted by a gesture.
                        self.insert_column(id, width, ws, None, &peers);
                        if let (Some(d), Some(m)) = (back, mon) {
                            self.reseat(id, m, ws, d.left);
                        }
                    }
                }
                // The window is where a *gesture* put it, and a seeding property is not
                // re-asserted by a gesture: nothing here is the rule's to overwrite.
                if let Some(rec) = self.managed.get_mut(&id) {
                    rec.seeded = Seeded::default();
                }
                Vec::new()
            }
            IntakeChange::Released(_) | IntakeChange::Vanished => {
                let mut out = self.drop_window(id);
                out.push(PlacementIntent::Release { id });
                out
            }
            IntakeChange::Refused(reason) => {
                vec![PlacementIntent::Diagnostic(Diagnostic::Refused {
                    id,
                    reason,
                    // The shell fills in class/exe/title: the model has never seen
                    // them, and inventing a second identity channel to carry a log
                    // string through the seam would buy nothing.
                    identity: String::new(),
                })]
            }
        });
        out
    }

    /// **Where this window stands right now**, in the three quantities a seeding
    /// property writes. Read afresh every time and stored nowhere but in
    /// [`Managed::seeded`], which is a record of what *the model* wrote rather than a
    /// cache of where the window is.
    ///
    /// ponytail: a linear walk of every workspace of every monitor, on every observation
    /// of every managed window - the same shape `column_of` and `strip_member` already
    /// have. A map from window to place is the upgrade, and it buys nothing until a
    /// desktop holds hundreds of managed windows rather than tens.
    fn seeding_state(&self, id: WindowId) -> Seeded {
        for m in self.workspaces.monitor_ids() {
            for (ws, w) in self.workspaces.list(m).iter().enumerate() {
                if let Some(c) = w.strip.iter().find(|c| c.windows.contains(&id)) {
                    return Seeded {
                        width: Some(c.width),
                        place: Some((m, ws, c.name.clone())),
                        float: None,
                    };
                }
                if let Some(r) = w.floats.get(&id) {
                    return Seeded {
                        width: None,
                        place: Some((m, ws, None)),
                        float: Some(*r),
                    };
                }
            }
        }
        Seeded::default()
    }

    /// **The rules, asked again about a window that is already managed** - and the
    /// answer to the question CONTEXT.md used to close by saying no honest trigger
    /// existed.
    ///
    /// A rule may read a **title**, and a title arrives late: Windows Terminal is born
    /// carrying the command that started it and renames itself a second later, so a
    /// property read only at adoption misses that window forever - proved by
    /// the program's own log, where the same handle takes its rule only after a restart.
    /// The trigger is not a timer and not the title: **an aspect is the rule's to
    /// re-assert for exactly as long as it still holds the value the model put down.**
    /// The moment it holds anything else - a verb, a gesture, a hand on the frame -
    /// somebody else has authored it, and the rule is silent about *that* aspect for
    /// the rest of the window's life.
    ///
    /// The three aspects are independent, which is the whole reason they are three: a
    /// hand on the width does not silence the rule about the column.
    fn reseed(&mut self, seen: &Classified) -> Vec<PlacementIntent> {
        let id = seen.id;
        let Some(was) = self.managed.get(&id).map(|r| r.seeded.clone()) else {
            return Vec::new();
        };
        let now = self.seeding_state(id);
        let Some((mon, ws, name)) = now.place.clone() else {
            return Vec::new();
        };
        let moved = if let Some(at) = now.float {
            // **A float's place is not a rule's to name** - adoption does not read
            // `open-on-workspace` for one either - so the rectangle is the whole of
            // what can be re-seeded here. Out of the layer and back in through
            // `float_window`, which is the one funnel that knows how a float is put
            // into a workspace at a rectangle.
            //
            // Asked before it is performed, through the pure half of that funnel: the
            // layer is disturbed only when the rule's rectangle is not already the
            // window's, because `Workspaces::forget` drops the workspace's focus with
            // the float and doing that once a second for no movement would be a bug
            // nobody could see. A **parked** float is skipped outright - its own
            // rectangle is not what reality is reporting for it, and composing a rule's
            // halves onto a parking spot would lose the geometry the model is
            // couriering.
            let rect = (seen.caught.float_size, seen.caught.float_pos.map(|p| (p, seen.caught.float_anchor)));
            let shown = self.workspaces.float_seat(id).is_some_and(|(_, _, on)| on);
            let want = self.seeded_rect(mon, at, rect);
            if shown && now.float == was.float && want != at {
                self.workspaces.forget(id);
                self.float_window(id, Some(ws), rect);
                self.seeding_state(id).float != now.float
            } else {
                false
            }
        } else {
            let want_width = seen.caught.width.map(|w| self.column_width(mon, w));
            let free_width = now.width.is_some() && now.width == was.width;
            // A bare slot under `open-on-pointer-monitor` is the slot of the screen the
            // window was born on - asked again, it does not pull it back to the primary.
            let bare_slot = self.open_on_pointer
                && seen.caught.slot.is_some()
                && seen.caught.output.is_none()
                && seen.caught.workspace.is_none();
            let want_place = (
                seen.workspace.map_or((mon, ws), |(m, s)| (if bare_slot { mon } else { m }, s)),
                seen.column
                    .as_ref()
                    .map(|c| c.name.clone())
                    .or_else(|| name.clone()),
            );
            // The width the column is about to have: the rule's when the width is still
            // the model's to write, and otherwise whatever hand last set it - a move
            // between workspaces must not quietly undo a width the rule may not touch.
            let width = match (free_width, want_width) {
                (true, Some(w)) => w,
                _ => now.width.unwrap_or_else(ColumnWidth::new),
            };
            if now.place == was.place && want_place != ((mon, ws), name) {
                // The same funnel adoption uses, so a window that reaches its rule late
                // lands exactly where one born under it would have.
                self.unstrip(id);
                if let Some(rec) = self.managed.get_mut(&id) {
                    rec.monitor = want_place.0 .0;
                }
                self.insert_column(id, width, want_place.0 .1, seen.column.clone(), &[]);
                true
            } else if free_width && want_width.is_some_and(|w| Some(w) != now.width) {
                if let Some(col) = self
                    .workspaces
                    .ensure(mon, ws)
                    .strip
                    .iter_mut()
                    .find(|c| c.windows.contains(&id))
                {
                    col.width = width;
                }
                true
            } else {
                false
            }
        };
        if !moved {
            return Vec::new();
        }
        let fresh = self.seeding_state(id);
        if let Some(rec) = self.managed.get_mut(&id) {
            rec.seeded = fresh;
        }
        // Said out loud for the reason adoption says it: a window that moves on its own
        // seconds after it opened is unexplainable otherwise, and the line names the
        // rule that moved it. Log only, exactly as the adoption line is.
        seen.caught
            .diagnostic()
            .map(|(matched, applied)| {
                vec![PlacementIntent::Diagnostic(Diagnostic::RuleApplied {
                    id,
                    matched,
                    applied,
                })]
            })
            .unwrap_or_default()
    }

    /// A new column - **to the right of the active column**, or, until the first full
    /// observation has finished, where the window physically is.
    ///
    /// The physical rule is the startup rule and issue 15 narrows it to exactly that
    /// (it was: always). While the desktop is being read for the first time it makes
    /// the strip's order the desktop's own left-to-right order for free, and it puts
    /// the windows of an intentional restart back in their old order, because a seat
    /// carries the very same screen coordinate. Afterwards it is simply wrong: a
    /// window's physical x is where the *last* layout left it, and after a move it
    /// belongs to another monitor entirely.
    ///
    /// `named` is the declaration a rule's `open-in-column` pointed at (ticket 23), and
    /// it is what turns this into **two** answers rather than one: a column of that name
    /// standing on the target workspace is *joined*, and otherwise one is born wearing
    /// the name. The fork lives here because this is already the one funnel every window
    /// entering a column comes through - a second door would be a second answer to
    /// "where in the column does it land", and [`column::merge`] is the only copy of that.
    ///
    /// `peers` is the same fork said a second time, by a seat rather than by a rule
    /// (ticket 35): the windows the persistent strip recorded in this window's own
    /// column. The first of them already standing on the target strip is joined, which
    /// is the whole of how a column with more than one window survives a crash.
    fn insert_column(
        &mut self,
        id: WindowId,
        width: ColumnWidth,
        ws: usize,
        named: Option<config::NamedColumn>,
        peers: &[WindowId],
    ) {
        if self.strip_member(id) {
            return;
        }
        let Some(rec) = self.managed.get(&id).cloned() else {
            return;
        };
        // `Floating --explicit user command--> Placing`. The one funnel every window
        // entering a column comes through, and the only one a window the automaton
        // gave up on can reach: until the state is lifted `assign_all` skips it, and
        // the strip would lay out around a window that never moves again.
        self.automaton.restore_from_floating(id);
        // The seat's own column, rejoined. Searched by *window*, not by index: the
        // columns of a workspace are being rebuilt one adoption at a time, so an index
        // recorded by the file means nothing until the strip is whole again.
        if !peers.is_empty() {
            let strip = &mut self.workspaces.ensure(rec.monitor, ws).strip;
            if let Some(at) = strip
                .iter()
                .position(|c| c.windows.iter().any(|w| peers.contains(w)))
            {
                let _ = column::merge(strip, at, id);
                return;
            }
        }
        // **The named column, joined rather than born.** Searched on the *target*
        // workspace only, which is what "at most one column of a given name per
        // workspace" means: global uniqueness would fling a window opened on workspace 3
        // away to a column on workspace 1. The named price is that the same program
        // opened on another workspace starts a second column of that name there, which
        // is predictable and local.
        //
        // The width computed for the newborn goes unused on this path, silently: the
        // window inherits the column it joined, and a `default-width` beside an
        // `open-in-column` is inert exactly as one on a window a rule floated is.
        if let Some(name) = named.as_ref().map(|c| c.name.as_str()) {
            let strip = &mut self.workspaces.ensure(rec.monitor, ws).strip;
            if let Some(at) = strip
                .iter()
                .position(|c| c.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            {
                // The position was just found, so this cannot fail; what it hands back
                // is for the callers that move a window *between* columns and have a
                // height share to drop, and a newborn has none.
                let _ = column::merge(strip, at, id);
                return;
            }
        }
        // The active column is a column of the workspace the user is looking at. Sent
        // anywhere else - by a seat, or by a rule naming a workspace - there is no
        // "column I am in" to be to the right of, and the strip's end answers.
        let beside = self.fully_observed.then(|| {
            self.focus_position()
                .filter(|(m, _)| *m == rec.monitor && ws == self.workspaces.active_index(*m))
                .map_or(usize::MAX, |(_, i)| i + 1)
        });
        let at = {
            let strip = &self.workspaces.ensure(rec.monitor, ws).strip;
            match beside {
                Some(at) => at.min(strip.len()),
                None => strip
                    .iter()
                    .take_while(|c| {
                        c.windows
                            .first()
                            .and_then(|w| self.managed.get(w))
                            .is_some_and(|m| m.entry_x <= rec.entry_x)
                    })
                    .count(),
            }
        };
        let mut col = column::single(id);
        col.width = width;
        // **Born wearing the name, and born in the declared mode** - the one moment the
        // declaration is read. From here on the user's verb owns the mode: a window
        // joining later takes the branch above and touches neither field, so a column
        // made normal by hand stays normal (CONTEXT.md, *Named column*).
        if let Some(c) = named {
            col.name = Some(c.name);
            col.tabbed = c.tabbed;
        }
        self.workspaces.ensure(rec.monitor, ws).strip.insert(at, col);
        if beside.is_some_and(|b| b != usize::MAX) && at > 0 {
            if let Some(prev) = self.column_window(rec.monitor, at - 1) {
                let offset = self.workspaces.offset(rec.monitor);
                self.return_to = Some(ReturnTo { newborn: id, prev, offset, armed: false });
            }
        }
    }

    /// The slot `id` holds on a strip right now, if it holds one.
    fn departure(&self, id: WindowId) -> Option<Departure> {
        for m in self.workspaces.monitor_ids() {
            for (ws, w) in self.workspaces.list(m).iter().enumerate() {
                if let Some(i) = w.strip.iter().position(|c| c.windows.contains(&id)) {
                    let c = &w.strip[i];
                    return Some(Departure {
                        monitor: m,
                        workspace: ws,
                        peers: c.windows.iter().copied().filter(|w| *w != id).collect(),
                        left: i.checked_sub(1).and_then(|l| w.strip[l].windows.first().copied()),
                        width: c.width.clone(),
                    });
                }
            }
        }
        None
    }

    /// A window that came back alone stands right of the column holding `left`, or
    /// first when it had no left neighbour. A column that rejoined its peers, or whose
    /// neighbour has since gone, stays where [`Layout::insert_column`] put it.
    fn reseat(&mut self, id: WindowId, m: MonitorId, ws: usize, left: Option<WindowId>) {
        let strip = &mut self.workspaces.ensure(m, ws).strip;
        let Some(at) = strip.iter().position(|c| c.windows == [id]) else {
            return;
        };
        let to = match left {
            None => 0,
            Some(l) => match strip.iter().position(|c| c.windows.contains(&l)) {
                Some(i) if i < at => i + 1,
                Some(i) => i,
                None => return,
            },
        };
        let col = strip.remove(at);
        strip.insert(to, col);
    }

    /// Off the strip, still managed. The column collapses by the normal rule - the
    /// last window of a column leaving means the column ceases to exist.
    ///
    /// **Every** workspace is walked, not only the shown one: a window can be struck
    /// out, released or closed while its workspace is hidden, and a dead id left in a
    /// column nobody is looking at is a column that comes back wrong.
    fn unstrip(&mut self, id: WindowId) {
        for strip in self.workspaces.all_strips_mut() {
            for c in strip.iter_mut() {
                c.windows.retain(|w| *w != id);
                c.focus = c.focus.min(c.windows.len().saturating_sub(1));
            }
            strip.retain(|c| !c.windows.is_empty());
        }
        self.assigned.remove(&id);
        self.pending_restore.remove(&id);
        self.restoring.remove(&id);
        self.forget_share(id);
    }

    /// Into the active workspace's floating layer - or into the one a seat named - at
    /// the rectangle the window was last seen at. **The one place the model stores
    /// geometry instead of computing it** (CONTEXT.md): a hidden workspace parks its
    /// floats, and on return there is nothing left to recompute the rectangle from.
    ///
    /// **A rule naming a size or a position is the one exception, and it is still
    /// seeding rather than writing**: `rect` replaces the corresponding half of the
    /// rectangle *before* it is stored, at the moment the window is born into the
    /// layer, exactly as a seat's `last_frame` already was rather than a value this
    /// call goes on to compute. The two halves are independent - a size alone keeps the
    /// window's own origin - and `rect` is `(None, None)` from every caller but the one
    /// adopting a window the rules floated, so a manual toggle or a strike-out never
    /// sees a rule's rectangle at all (`niriwin-rules/01`).
    fn float_window(
        &mut self,
        id: WindowId,
        ws: Option<usize>,
        rect: SeedRect,
    ) {
        self.unstrip(id);
        // The mirror of the `restore_from_floating` in `insert_column`, and the reason
        // this is the *one* funnel: a window that left the strip by the manual toggle or
        // by the predicate changing its verdict must stop being placed, exactly as a
        // struck-out one does. Left `Settled` at the target of the column it just left,
        // its owner's next move would read as foreign and the model would write it the
        // dead rectangle - fighting a float it declared not its own.
        self.automaton.send_to_floating(id);
        let Some(rec) = self.managed.get(&id).cloned() else {
            return;
        };
        if self.workspaces.float_seat(id).is_some() {
            return;
        }
        let frame = self.seeded_rect(rec.monitor, rec.last_frame, rect);
        if frame != rec.last_frame {
            self.seeded_floats.insert(id);
        }
        self.workspaces.add_float(rec.monitor, ws, id, frame);
        // Seeded, not written: the window is already at the rectangle it was *observed*
        // at, and a courier that moved a float on the way in would be authoring its
        // geometry. Only parking and unparking may ever write one.
        //
        // **Which is exactly why `assigned` gets `rec.last_frame` and never `frame`.**
        // The two are the same value whenever no rule named a rectangle, so nothing
        // changes for the ordinary float. When a rule *did* name one, they differ - the
        // window is not there yet - and recording the rule's rectangle here would tell
        // the courier's own diff (`relayout`) that the window already stood where the
        // rule asked for, so it would never be moved and the rule would apply to the
        // model and to nothing a person can see.
        self.assigned.insert(id, Target::MoveAndSize(rec.last_frame));
    }

    /// **A rule's rectangle composed with the window's own**, and nothing performed: the
    /// two halves are independent, so a size alone keeps the window's origin and a
    /// position alone keeps its size. Asked by [`Layout::float_window`], which writes it
    /// down, and by [`Layout::reseed`], which has to know whether writing it would
    /// change anything at all before it disturbs the layer.
    ///
    /// Position is relative to the **work area**, not the virtual desktop - the sibling
    /// project's absolute-coordinate version strands a rule on a second monitor, and
    /// that bug is not one we are copying
    /// (`docs/agents/knowledge/rules-editor-sibling-project.md`).
    fn seeded_rect(
        &self,
        monitor: MonitorId,
        mut frame: Rect,
        rect: SeedRect,
    ) -> Rect {
        let (size, pos) = rect;
        if let (Some(m), true) = (self.monitor(monitor).cloned(), size.is_some() || pos.is_some()) {
            if let Some((w, h)) = size {
                frame.w = self.device(&m, w as f64);
                frame.h = self.device(&m, h as f64);
            }
            if let Some(((x, y), anchor)) = pos {
                let a = m.work_area;
                let (dx, dy) = (self.device(&m, x as f64), self.device(&m, y as f64));
                (frame.x, frame.y) = anchor.unwrap_or_default().place((a.x, a.y, a.w, a.h), (frame.w, frame.h), (dx, dy));
            }
        }
        frame
    }

    /// The floating layer of the workspace this monitor is **showing**, in id order.
    /// Read from `Workspace::floats` every time and never copied anywhere: membership
    /// has one owner (ticket 32) and a second store would be a second authority.
    fn floats_on(&self, monitor: MonitorId) -> Vec<WindowId> {
        self.workspaces
            .active_workspace(monitor)
            .map_or_else(Vec::new, |w| w.floats.keys().copied().collect())
    }

    /// **"Get out of my sight."** The monitor's floating layer goes under its columns,
    /// and the next press brings it back. Per monitor, because sight belongs to a
    /// monitor and not to a workspace nobody is looking at; by the user only; never
    /// persisted (issue 15).
    fn toggle_layer(&mut self) -> Vec<PlacementIntent> {
        let Some(mon) = self.action_monitor() else {
            return Vec::new();
        };
        self.toggle_layer_on(mon)
    }

    /// **The bar's layer indicator, clicked.** The same gesture as the keyboard verb
    /// above, addressed to the monitor whose bar it is drawn on rather than to the one
    /// the keyboard happens to be pointed at - a bar is a picture of *its* monitor, and
    /// a click on it that toggled somebody else's layer would be a lie about which.
    ///
    /// **Inert while overview is up.** Sinking a layer is a write to the real desktop,
    /// and overview's contract is that it mutates the model and nothing else. This is the
    /// one thing on the bar that does not work there, and the gate is here rather than on
    /// the keyboard verb on purpose: the verb's rule is unchanged by this ticket.
    fn layer_click(&mut self, monitor: MonitorId) -> Vec<PlacementIntent> {
        if self.overview.open || self.monitor(monitor).is_none() {
            return Vec::new();
        }
        self.toggle_layer_on(monitor)
    }

    /// One monitor's layer, toggled - the body both doors share.
    fn toggle_layer_on(&mut self, mon: MonitorId) -> Vec<PlacementIntent> {
        let mut out = Vec::new();
        if self.floating.toggle(mon) {
            // The gesture must not leave in sight the very window it was aimed at: a
            // foreground sitting on this layer moves to the active column first.
            let aimed_at_us = self
                .floating
                .focused_float()
                .and_then(|f| self.workspaces.float_seat(f))
                .map(|(m, _, _)| m)
                == Some(mon);
            if aimed_at_us {
                self.floating.note_focus(None);
                if let Some(id) = self
                    .focus_position()
                    .and_then(|(m, i)| self.column_window(m, i))
                {
                    self.focused = Some(id);
                    out.push(PlacementIntent::Focus { id });
                }
            }
            // Otherwise invisible in v0, and it looks exactly like windows that have
            // gone missing - so it is said out loud.
            out.push(PlacementIntent::Diagnostic(
                Diagnostic::FloatingLayerSunken { monitor: mon },
            ));
        } else if let Some(id) = self.floats_on(mon).into_iter().find(|id| !self.floating.is_pinned(*id)) {
            // **Up comes through one of its own.** Windows puts nothing above the active
            // window, and the sink left a column active, so a bare restack lands under it.
            // shortcut: the layer's first float in id order, not the one last focused -
            // the layer keeps no MRU (see `switch_focus_layer`).
            self.floating.note_focus(Some(id));
            self.focused = Some(id);
            out.push(PlacementIntent::Focus { id });
        }
        let floats = self.floats_on(mon);
        out.extend(self.floating.plan(mon, floats, true));
        // The indicator on the bar names this layer, so it follows it. This gesture opens
        // no placement episode of its own, so the snapshot has to be asked for here -
        // there is no relayout under it to ask on its behalf.
        //
        // Silent while overview is up, for the same reason `relayout` is: the bar does
        // not move for the length of an overview session.
        if !self.overview.open {
            out.extend(self.bar_snapshot());
        }
        out
    }

    /// **The pin gesture, and the one place the program writes the always-on-top bit.**
    ///
    /// It changes the model by not one bit: the direction comes from what reality last
    /// showed, the intent goes out, and the pin arrives back as the ordinary observation
    /// of a style bit - the same door the application's own pin comes through. The
    /// window then falls out of the tiling dance because the predicate sends a topmost
    /// window to the floating layer and the layer keeps it out of every call it makes,
    /// which is an existing mechanism and not a new rule.
    ///
    /// **The target is the focused window wherever it lives**, and the middle rung of
    /// the three below is what makes the gesture reversible: the pin the user just wrote
    /// takes the window off the strip on the next observation, and
    /// [`Self::focus_position`] then answers with a *column*, which the pinned window is
    /// no longer in - so a second press would unpin a neighbour instead. The layer's own
    /// focus answers first for the same reason it does in
    /// [`Self::toggle_window_floating`]: a float has no column to be found through.
    fn toggle_pinned(&mut self) -> Vec<PlacementIntent> {
        let Some(id) = self.floating.focused_float().or(self.focused).or_else(|| {
            let (mon, idx) = self.focus_position()?;
            self.column_window(mon, idx)
        }) else {
            return Vec::new();
        };
        vec![PlacementIntent::PinWindow {
            id,
            pinned: !self.floating.is_pinned(id),
        }]
    }

    /// **The keyboard's way into the floating layer, and back out of it.** Focus and
    /// nothing else: not one window is asked to move, in either direction.
    ///
    /// Going in raises the layer, for the reason an activation raises it - there is no
    /// arrangement where one float is up while the rest of its layer is down. Coming
    /// back out lands on the column focus was left in, which the strip has remembered
    /// all along, so the round trip returns to where it started.
    ///
    /// ponytail: going in lands on the layer's first member in id order, because the
    /// layer has no MRU of its own to ask - Windows owns the order inside it, and a
    /// remembered "last float" would be a second focus to keep in step with the first.
    /// A cycle through the layer goes in when somebody actually wants one.
    fn switch_focus_layer(&mut self) -> Vec<PlacementIntent> {
        let Some(mon) = self.action_monitor() else {
            return Vec::new();
        };
        if self.floating.focused_float().is_some() {
            let Some(id) = self
                .focus_position()
                .and_then(|(m, i)| self.column_window(m, i))
            else {
                return Vec::new();
            };
            self.floating.note_focus(None);
            self.focused = Some(id);
            return vec![PlacementIntent::Focus { id }];
        }
        let Some(id) = self.floats_on(mon).into_iter().next() else {
            return Vec::new();
        };
        self.floating.note_focus(Some(id));
        self.focused = Some(id);
        self.floating.raise(mon);
        let floats = self.floats_on(mon);
        let mut out = vec![PlacementIntent::Focus { id }];
        out.extend(self.floating.plan(mon, floats, true));
        out
    }

    /// **The manual strip <-> floating toggle.** It outranks every automatic and lives
    /// until the window closes (`Intake::set_manual`), which is what keeps the next
    /// rescan from sending a hand-tiled window straight back to the layer.
    fn toggle_window_floating(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.toggle_layer_of_window(at_ms, false)
    }

    /// The toggle above; `verb` is the `fullscreen-window` press: the column a float enters is `Verb` fullscreen,
    /// and a float it sends back keeps its old rectangle.
    fn toggle_layer_of_window(&mut self, at_ms: u64, verb: bool) -> Vec<PlacementIntent> {
        let Some(id) = self.floating.focused_float().or_else(|| {
            let (mon, idx) = self.focus_position()?;
            self.column_window(mon, idx)
        }) else {
            return Vec::new();
        };
        let (from, to) = if self.strip_member(id) {
            (Placement::Column, Placement::Floating)
        } else {
            (Placement::Floating, Placement::Column)
        };
        let Some(mon) = self.managed.get(&id).map(|r| r.monitor) else {
            return Vec::new();
        };
        // Already known, because the window is already managed. Nothing here consumes a
        // seat - this arm is `Replaced`, not `Adopted` - so it is only the record's own
        // executable travelling back to the record.
        let exe = self.managed.get(&id).and_then(|r| r.exe.clone());
        // A float that went fullscreen floats again where it was, not centred.
        let own_rect = verb && self.float_before.contains_key(&id);
        if let (true, Placement::Column, Some(r)) = (verb, to, self.workspaces.float_rect(id)) {
            self.float_before.insert(id, r);
        }
        self.verb_left.remove(&id);
        self.intake.set_manual(id, Some(to));
        // The same funnel a verdict change from the predicate goes through: the decision
        // was taken here, the paperwork is filed there, once.
        // No rule spoke: this is the user's own gesture, and it outranks every automatic
        // by living in `Intake::set_manual` rather than by arguing with a rule here.
        let mut out = self.apply_change(
            &Classified::gesture(id, exe, IntakeChange::Replaced { from, to }),
            // The gesture carries no rectangle: the window is already managed, so this
            // never reaches the record-creating branch that would read one.
            Rect::new(0.0, 0.0, 0.0, 0.0),
            mon,
        );
        if to == Placement::Floating {
            if !own_rect {
                self.centre_float(id);
            }
            self.floating.note_focus(Some(id));
        } else {
            self.floating.note_focus(None);
            self.focused = Some(id);
            if let (true, Some((mon, idx))) = (verb, self.column_of(id)) {
                if let Some(c) = self.workspaces.strip_mut(mon).get_mut(idx) {
                    c.fullscreen = Some(Fullscreen::Verb(id));
                }
                self.follow(mon, idx);
            }
        }
        out.extend(self.relayout(at_ms));
        self.after_strikes(out, at_ms)
    }

    /// **`fullscreen-window`.** A strip window toggles `Verb` fullscreen on its column; a
    /// float enters the strip fullscreen, and goes back to the layer at its old rectangle
    /// on the second press; `App` fullscreen is the application's own and a silent no-op.
    fn fullscreen_window(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(id) = self.floating.focused_float().or_else(|| {
            let (mon, idx) = self.focus_position()?;
            self.column_window(mon, idx)
        }) else {
            return Vec::new();
        };
        let Some((mon, idx)) = self.column_of(id).filter(|_| self.strip_member(id)) else {
            return self.toggle_layer_of_window(at_ms, true);
        };
        let Some(c) = self.workspaces.strip_mut(mon).get_mut(idx) else {
            return Vec::new();
        };
        match c.fullscreen {
            Some(Fullscreen::App(_)) => return Vec::new(),
            Some(Fullscreen::Verb(_)) if self.float_before.contains_key(&id) => {
                return self.toggle_layer_of_window(at_ms, true);
            }
            Some(Fullscreen::Verb(_)) => {
                c.fullscreen = None;
                // The monitor-sized frame still to be observed is our own, not the app's.
                self.verb_left.insert(id);
            }
            None => {
                c.fullscreen = Some(Fullscreen::Verb(id));
                self.verb_left.remove(&id);
            }
        }
        self.focused = Some(id);
        self.follow(mon, idx);
        let out = self.relayout(at_ms);
        self.after_strikes(out, at_ms)
    }

    /// **Where the manual toggle puts a window it floats**: centred in its monitor's work
    /// area, so leaving the strip is something the user can see. A fixed-size window keeps
    /// the size it was born at; a resizable one gets `floating-width` x `floating-height`,
    /// shrunk to fit.
    ///
    /// Seeded exactly as a rule's rectangle is (`seeded_floats`): stored now, sent by the
    /// courier on the relayout that follows, and the user's own again after that.
    ///
    /// ponytail: a window adopted from a restart's seat was "born" at its column size, so
    /// a fixed-size one of those floats at that size. A remembered float size per window
    /// goes in when that bites.
    /// The size a window floated by hand gets: see [`Layout::centre_float`].
    fn float_dims(&self, id: WindowId) -> Option<(f64, f64)> {
        let rec = self.managed.get(&id)?;
        let m = self.monitor(rec.monitor)?;
        let work = m.work_area;
        Some(if rec.resizable {
            let (lw, lh) = self.rule_float_size.get(&id).map_or(self.float_size, |&(w, h)| (f64::from(w), f64::from(h)));
            let (w, h) = (self.device(m, lw), self.device(m, lh));
            let fit = (FLOAT_FIT * work.w / w).min(FLOAT_FIT * work.h / h).min(1.0);
            ((w * fit).round(), (h * fit).round())
        } else {
            rec.birth
        })
    }

    fn centre_float(&mut self, id: WindowId) {
        let Some((w, h)) = self.float_dims(id) else {
            return;
        };
        let Some(m) = self.managed.get(&id).and_then(|r| self.monitor(r.monitor)).cloned() else {
            return;
        };
        let work = m.work_area;
        let frame = Rect::new(
            (work.x + (work.w - w) / 2.0).round(),
            (work.y + (work.h - h) / 2.0).round(),
            w,
            h,
        );
        self.workspaces.note_float(id, frame);
        self.seeded_floats.insert(id);
    }

    /// A fixed height share **dies with the window's membership of the column**
    /// (CONTEXT.md): a window that left is auto again wherever it lands next. Every
    /// departure - floating, a drag, a strike-out, consume, expel - passes through here.
    fn forget_share(&mut self, id: WindowId) {
        if let Some(rec) = self.managed.get_mut(&id) {
            rec.height = AssignedHeight::on_leaving_column();
        }
    }

    /// The mouse's `Mod`+RMB vertical gesture, model side: ticket 28 owns the gesture
    /// and calls this with the fraction it measured. A share is a fraction of the
    /// viewport's height and never a pixel count, so a workspace moving to a monitor of
    /// another height survives with nothing to recompute.
    pub fn set_window_height(
        &mut self,
        id: WindowId,
        height: AssignedHeight,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        if !self.strip_member(id) {
            return Vec::new();
        }
        if let Some(rec) = self.managed.get_mut(&id) {
            rec.height = match height {
                AssignedHeight::Share(s) => AssignedHeight::Share(s.clamp(0.0, 1.0)),
                AssignedHeight::Auto => AssignedHeight::Auto,
            };
        }
        // No strike pass: a gesture writes a share and relays out, and a relayout on its
        // own never strikes anything - see `after_strikes`.
        self.relayout(at_ms)
    }

    /// **The experimental toggle** (ticket 33): a native frame resize read as a resize
    /// *command* instead of resistance. Returns whether it took the gesture.
    ///
    /// Cheap precisely because the drag frame already exists: dragging a border opens
    /// the same latch dragging a title bar does, so all this needs is the size the
    /// window came to rest at against the size we last asked for. With the toggle off
    /// nothing here runs and the relayout puts the window back, which is what "a native
    /// frame resize remains resistance" means.
    fn took_native_resize(&mut self, id: WindowId) -> bool {
        if !self.native_resize {
            return false;
        }
        let Some(rec) = self.managed.get(&id).cloned() else {
            return false;
        };
        let Some(Target::MoveAndSize(asked)) = self.assigned.get(&id).copied() else {
            return false;
        };
        let Some(m) = self.monitor(rec.monitor).cloned() else {
            return false;
        };
        let Some((mon, idx)) = self.column_of(id) else {
            return false;
        };
        let Some((width, share)) = config::native_resize(rec.last_frame, asked, self.area(&m).h)
        else {
            return false;
        };
        // Width belongs to the **column** - the window body is only its handle - and the
        // height share belongs to the window, exactly as the `Mod`+RMB gesture has it.
        if let Some(col) = self.workspaces.strip_mut(mon).get_mut(idx) {
            col.width.set_custom(width);
        }
        if let Some(s) = share {
            if let Some(r) = self.managed.get_mut(&id) {
                r.height = AssignedHeight::Share(s);
            }
        }
        true
    }

    /// Out of the model entirely. The curtain is told too: a window that cannot answer
    /// its frame-bounds verification must not hold a curtain up waiting for it.
    /// The armed way back, if `id` is the newborn it belongs to. Forgotten whenever
    /// either end of it leaves.
    fn way_back(&mut self, id: WindowId) -> Option<ReturnTo> {
        match self.return_to {
            Some(r) if r.newborn == id || r.prev == id => self.return_to.take(),
            _ => None,
        }
        .filter(|r| r.armed && r.newborn == id)
    }

    /// **The focused window left the screen - closed or minimized - and focus goes to
    /// the nearest column on screen**: niri's `remove_column_by_idx`. A column still on
    /// screen keeps focus on a window of its own that is; a column that left goes back
    /// to the column it was opened from while that is still its left neighbour, else to
    /// the one now in its slot, else to the one on its left. A collapsed (minimized)
    /// column is not on screen and is stepped over. Windows' own choice of whom to
    /// activate next is not waited for: a browser hands the foreground to nothing on
    /// the strip, and a full-width column left the viewport showing only the hole.
    fn hand_off(
        &mut self,
        mon: MonitorId,
        idx: usize,
        gone: bool,
        back: Option<ReturnTo>,
    ) -> Vec<PlacementIntent> {
        let len = self.workspaces.strip(mon).len();
        let live = |i: usize| self.workspaces.strip(mon).get(i).is_some_and(|c| !self.collapsed(c));
        let prev = back.filter(|_| gone).and_then(|r| {
            let (m, i) = self.column_of(r.prev)?;
            (m == mon && i + 1 == idx && live(i)).then_some((i, r.offset))
        });
        let to = match prev {
            Some((i, offset)) => {
                self.workspaces.set_offset(mon, offset);
                Some(i)
            }
            None => {
                let i = idx.min(len.saturating_sub(1));
                if live(i) {
                    Some(i)
                } else {
                    self.step_column(mon, i, true).or_else(|| self.step_column(mon, i, false))
                }
            }
        };
        let Some(i) = to else {
            return Vec::new();
        };
        // The column's own focused window, unless that one is in the taskbar.
        let managed = &self.managed;
        let Some(c) = self.workspaces.strip_mut(mon).get_mut(i) else {
            return Vec::new();
        };
        let shown = |w: &WindowId| managed.get(w).is_some_and(|r| !r.minimized);
        if !c.windows.get(c.focus).is_some_and(shown) {
            match c.windows.iter().position(shown) {
                Some(f) => c.focus = f,
                None => return Vec::new(),
            }
        }
        let next = c.windows[c.focus];
        self.focused = Some(next);
        self.follow(mon, i);
        vec![PlacementIntent::Focus { id: next }]
    }

    fn drop_window(&mut self, id: WindowId) -> Vec<PlacementIntent> {
        let seat = self.column_of(id).filter(|_| self.focused == Some(id));
        // A focused float has no seat to hand off from; its monitor's strip takes focus back.
        let float_mon = (self.focused == Some(id) && seat.is_none() && self.column_of(id).is_none())
            .then(|| self.managed.get(&id).map(|r| r.monitor))
            .flatten();
        let before = seat.map(|(m, _)| self.workspaces.strip(m).len());
        let back = self.way_back(id);
        self.unstrip(id);
        // A dimmed window that dies is forgotten by the shell's ledger, so a reused handle
        // never loses its own layering; the dead window itself is not touched there.
        let flying = self.flight_id() == Some(id);
        if flying {
            self.flight = None;
        }
        let mut out: Vec<_> = (flying || self.carried(id)).then_some(PlacementIntent::DragOpacity { id, level: DragLevel::Normal }).into_iter().collect();
        // A window that died in the user's hand is not put back anywhere: reality authors
        // existence, and the gesture has nothing left to land. A column in hand is not
        // addressed here - none of its windows can die without the strip still holding the
        // rest of it (ticket 3 moves whole columns model-only).
        if self.carry.as_ref().is_some_and(|c| c.id() == Some(id)) {
            self.carry = None;
            self.insert_hint = None;
        }
        if let Some((mon, idx)) = seat {
            let gone = before != Some(self.workspaces.strip(mon).len());
            out.extend(self.hand_off(mon, idx, gone, back));
        }
        // The floating layer and every workspace's remembered focus, too: a workspace
        // that comes back pointing at a dead window is a workspace that comes back
        // wrong.
        self.workspaces.forget(id);
        self.managed.remove(&id);
        self.automaton.forget(id);
        // The manual override lives *until the window closes*, and so does everything
        // the layer remembers about it.
        self.floating.forget(id);
        self.departures.remove(&id);
        self.float_before.remove(&id);
        self.verb_left.remove(&id);
        self.born_full.remove(&id);
        if self.focused == Some(id) {
            self.focused = None;
        }
        // Windows recycles handles: an activation heard for this window is not one of the
        // next window to wear its number (audit F-LIFE-4).
        if self.activation == Some(id) {
            self.activation = None;
        }
        // Likewise a seeded rectangle never sent: the next window on this handle is not it.
        self.seeded_floats.remove(&id);
        if let Some(mon) = float_mon {
            let back = self.workspaces.active_workspace(mon).and_then(|w| w.focused);
            if let Some((m, i)) = back.and_then(|w| self.column_of(w)).filter(|(m, _)| *m == mon) {
                out.extend(self.hand_off(m, i, false, None));
            }
        }
        out.extend(self.curtains.forget(id));
        out
    }

    /// Reality's last word on a managed window, for the stand-in that has to be drawn
    /// where the window actually is.
    fn saw(&mut self, id: WindowId, frame: Rect) {
        if let Some(rec) = self.managed.get_mut(&id) {
            rec.last_frame = frame;
        }
        // The courier writes down what it will have to put back - but only while the
        // workspace is on screen. A parked float reports the parking spot, and believing
        // that would lose the very rectangle we are carrying.
        //
        // **A rectangle the model has just authored is not overwritten by where the
        // window still is** - see [`Layout::seeded_floats`]. This guards the follow and
        // *only* the follow: the stand-in bookkeeping below runs for a seeded float like
        // any other window, because the curtain has to know where the window is right
        // now, which is exactly where the rule is about to move it from.
        // **And neither is a float the resize gesture still has hold of** - the same rule
        // one line up, for the other author of a float's rectangle. The gesture reads the
        // stored rectangle every frame, so believing the landing would make an
        // application's *refusal* the next frame's anchor: a window with a minimum size
        // would creep sideways by the whole of what it refused, and keep the ground it
        // gained. The edge that is standing still is the promise the gesture made, so the
        // refusal is left where it belongs - visible on screen, and not in the model.
        // Released, the latch clears and the very next observation is believed again.
        let seeded = self.seeded_floats.contains(&id);
        let in_hand = self.grab.is_some_and(|g| g.float == Some(id));
        if let Some((_, _, shown)) = self.workspaces.float_seat(id) {
            if shown && !seeded && !in_hand {
                self.workspaces.note_float(id, frame);
                self.assigned.insert(id, Target::MoveAndSize(frame));
            }
        }
        match self.managed.get(&id) {
            // A minimized window is not on the desktop to stand in for; a stand-in of
            // one would be a ghost of a window the user cannot see.
            Some(rec) if !rec.minimized => self.curtains.saw(id, rec.monitor, frame),
            _ => self.curtains.unsee(id),
        }
    }

    /// One of the overlay family's two tenants: while a window is inside an open drag
    /// frame, where a drop right now would open a seam.
    ///
    /// It is **written down rather than emitted** - [`Layout::decorations`] is the one
    /// publisher, because the ring shares the same list. The gesture's own end clears
    /// it here as well as in `DragEnded`: a drag can also end because the window died,
    /// and a seam nobody is dragging any more would hang on the screen.
    fn drag_hint(&mut self, id: WindowId, frame: Rect) {
        use crate::model::automaton::WindowState;
        // A float in hand is never `Dragging` (the automaton has no geometry to suspend for it).
        let float_in_hand = self.lift_of(id).is_some_and(|l| l.float);
        if self.automaton.state(id) != Some(WindowState::Dragging) && !float_in_hand {
            if self.seam.as_ref().is_some_and(|(who, _, _)| *who == id) {
                self.seam = None;
            }
            return;
        }
        if let Some(l) = self.lift_mut(id).filter(|l| l.float && !l.resizing) {
            l.resizing = (frame.w - l.frame.w).abs() > 0.5 || (frame.h - l.frame.h).abs() > 0.5;
        }
        if self.lift_of(id).is_some_and(|l| l.resizing) {
            self.seam = None;
            return;
        }
        self.lift_check(id, frame);
        // Aimed at the floating layer, a drop opens no seam: there is nothing to hint.
        if self.lift_of(id).is_some_and(|l| l.target.floating()) {
            self.seam = None;
            return;
        }
        // A lifted window is on no column: its monitor is the one under the pointer,
        // where the drop would land.
        let lifted_on = self.carried(id).then(|| pointer::monitor_at(&self.monitors, self.pointer.cursor())).flatten();
        let Some(mon) = lifted_on.or_else(|| self.column_of(id).map(|(m, _)| m)) else {
            return;
        };
        // A lifted window is aimed by the pointer, as its drop is; a carried-but-not-lifted
        // one still shows only the seam under its frame.
        let held = self.lift_of(id).and_then(|l| l.aim).map(|a| a.target);
        let hint = match lifted_on.and_then(|_| self.drop_place(mon, id, self.pointer.cursor(), held)) {
            Some(place) => {
                let (DropPlace::Seam { hint, target } | DropPlace::Join { hint, target, .. }) = place;
                if let Some(l) = self.lift_mut(id) {
                    l.hold(target);
                }
                hint
            }
            None => match self.seam_at(mon, self.workspaces.active_index(mon), Newcomer::Window(id), frame.x, frame.x) {
                Some((_, hint)) => hint,
                None => return,
            },
        };
        self.seam = Some((id, mon, hint));
    }

    /// **The seam of workspace `ws`'s strip (on monitor `mon`) that zoom-1 screen x `at_x` falls
    /// into**, and the hint drawn for the seam under `hint_x`: the one measure the hint and the drop share.
    fn seam_at(&self, mon: MonitorId, ws: usize, new: Newcomer, at_x: f64, hint_x: f64) -> Option<(usize, OverlayHint)> {
        let m = self.monitor(mon)?;
        let space = self.workspaces.list(mon).get(ws)?;
        let (strip, offset) = (space.strip.as_slice(), space.offset);
        let area_x = self.area(m).x;
        let widths = self.column_widths(strip, m);
        let xs = positions(&widths, self.gap(m));
        // The column a drop opens is born at the default width (`column::single`), and the
        // lone-column rule fills the view when it is the strip's only one; the window's width
        // floor widens it as it does in `column_plans`.
        let area = self.area(m);
        let w = match new {
            Newcomer::Window(id) => {
                let assigned = match strip.is_empty() && self.full_width_when_alone {
                    true => area.w,
                    false => self.new_column_width(mon).resolve(area.w, self.gap(m)),
                };
                let floor = self.managed.get(&id).map_or(0.0, |r| r.floor_w);
                plan_column_widths(assigned, &[floor]).actual
            }
            // A column keeps the width `column_plans` resolves for it on this row's monitor.
            Newcomer::Column(c) => self.column_widths(std::slice::from_ref(c), m).first().copied().unwrap_or(0.0),
        };
        let lane = self.column_area(m, area, false);
        Some((
            pointer::seam_index(&widths, &xs, pointer::strip_x(at_x, area_x, offset)),
            curtain::seam_hint(&widths, &xs, offset, area_x, hint_x, self.gap(m), self.device(m, SEAM_BAR), (lane.y, w, lane.h)),
        ))
    }

    /// **Where a lifted window would land at `at`, and the hint that says so**: the one function
    /// the hint and the drop both call. The place is [`overview::aim_window`]'s - the one drop rule,
    /// measured on the strip's projection at zoom 1 - and [`Self::hint_place`] draws it. The lifted
    /// window must already be off the strip; `held` is the target the pointer last held.
    fn drop_place(&self, mon: MonitorId, id: WindowId, at: (f64, f64), held: Option<DropTarget>) -> Option<DropPlace> {
        let m = self.monitor(mon)?;
        let camera = overview::Camera { zoom: 1.0, shift: 0.0, pan: None, selected: None, ..self.overview_camera(m) };
        // The strip answered at any height; the rows span the work area only, so the pointer's y is clamped into it.
        let work = self.overview_area(m);
        let at = (at.0, at.1.clamp(work.y, (work.bottom() - 1.0).max(work.y)));
        let target = overview::aim_window(&self.project(mon, &camera), at, held);
        self.hint_place(mon, Newcomer::Window(id), target, at.0, &camera)
    }

    /// **The insert hint for `target`, on any row, seen through `camera`**: the rectangle is measured
    /// at zoom 1 in the target workspace's own strip (without the window; `at_x` is the pointer's x
    /// there) and mapped through that row's projection. Zoom 1 on the shown workspace is the identity.
    fn hint_place(&self, mon: MonitorId, new: Newcomer, target: DropTarget, at_x: f64, camera: &overview::Camera) -> Option<DropPlace> {
        let m = self.monitor(mon)?;
        let (ws, merge) = match target {
            DropTarget::Merge { workspace, column, at, .. } => (workspace, Some((column, at))),
            DropTarget::Seam { workspace, .. } => (workspace, None),
            DropTarget::Nowhere => (camera.shown, None),
        };
        let place = match merge {
            None => {
                // A seam target names its seam: the x that falls into exactly that one (the target is
                // the pointer's answer, so on the strip this is the pointer's own).
                let at_x = match target {
                    DropTarget::Seam { at, .. } => {
                        let space = self.workspaces.list(mon).get(ws)?;
                        let (widths, area_x) = (self.column_widths(&space.strip, m), self.area(m).x);
                        let xs = positions(&widths, self.gap(m));
                        let strip_x = xs.get(at).copied().or_else(|| xs.last().zip(widths.last()).map(|(x, w)| x + w)).unwrap_or(0.0);
                        strip_x + area_x - space.offset
                    }
                    _ => at_x,
                };
                DropPlace::Seam { hint: self.seam_at(mon, ws, new, at_x, at_x)?.1, target }
            }
            Some((i, near)) => {
                // A column never joins (map decision 16).
                let Newcomer::Window(id) = new else { return None };
                let area = self.area(m);
                let space = self.workspaces.list(mon).get(ws)?;
                let widths = self.column_widths(&space.strip, m);
                let xs = positions(&widths, self.gap(m));
                let c = space.strip.get(i)?;
                let carea = self.column_area(m, area, tabbed::stacked(c));
                // A tabbed column is its visible tab alone (the others have no height): slot `focus` + `near`.
                let first = if tabbed::stacked(c) { c.focus } else { 0 };
                // The tile the window takes: the column as the drop leaves it, heights shared out again.
                let mut after = c.clone();
                column::merge_at(std::slice::from_mut(&mut after), 0, first + near, id);
                let plan = tabbed::plan(&after, &self.height_inputs(&after), carea.h);
                let (top, h) = match tabbed::stacked(c) {
                    true => (carea.y, carea.h),
                    false => (
                        carea.y + plan.top_of(first + near) - column::offset(&plan, after.focus, carea.h),
                        plan.heights[first + near],
                    ),
                };
                let rect = Rect::new(area.x + xs[i] - space.offset, top, widths[i], h);
                DropPlace::Join { col: i, slot: first + near, target, hint: OverlayHint::JoinBar { rect } }
            }
        };
        let (DropPlace::Seam { hint, .. } | DropPlace::Join { hint, .. }) = &place;
        let (OverlayHint::InsertionSeam { rect } | OverlayHint::JoinBar { rect }) = *hint else {
            return Some(place);
        };
        let canvas = self.overview_area(m);
        let row = self.overview_standing(m).row(camera, ws)?;
        let z = row.view.w / canvas.w;
        let rect = Rect::new(
            row.view.x - row.pan + (rect.x - canvas.x) * z,
            row.view.y + (rect.y - canvas.y) * z,
            rect.w * z,
            rect.h * z,
        );
        Some(match place {
            DropPlace::Seam { target, .. } => DropPlace::Seam { hint: OverlayHint::InsertionSeam { rect }, target },
            DropPlace::Join { col, slot, target, .. } => DropPlace::Join { col, slot, target, hint: OverlayHint::JoinBar { rect } },
        })
    }

    /// One right-button press of a drag frame: the target flips, translucency and hint
    /// follow at once. Before the lift only the target is kept, and the lift starts with it.
    fn flip_target(&mut self) -> Vec<PlacementIntent> {
        self.aim_carry(Carry::flip)
    }

    /// One middle-button press of a drag frame: strip or floating layer aim at sticky, sticky at the
    /// floating layer. A window a rule keeps sticky ignores it.
    fn pin_target(&mut self) -> Vec<PlacementIntent> {
        if self.rule_sticky(self.lift().and_then(Carry::id)) {
            return Vec::new();
        }
        self.aim_carry(Carry::pin)
    }

    /// A rule keeps this window sticky, so the middle press does nothing to it.
    fn rule_sticky(&self, id: Option<WindowId>) -> bool {
        id.is_some_and(|id| self.intake.is_sticky(id))
    }

    /// Whether the pin a drop asks for is a change worth sending: a window a rule keeps sticky is
    /// never asked anything.
    fn pin_owed(&self, id: WindowId, pinned: bool) -> bool {
        pinned != self.floating.is_pinned(id) && !self.intake.is_sticky(id)
    }

    fn aim_carry(&mut self, press: fn(&mut Carry) -> Option<CarryTarget>) -> Vec<PlacementIntent> {
        let Some((id, float, strip)) = self.lift_mut_strip().filter(|l| !l.resizing).and_then(|l| {
            let float = l.float;
            press(l)?;
            Some((l.id()?, float, l.target == CarryTarget::Strip))
        }) else {
            return Vec::new();
        };
        // A lifted strip window is a picture either way (hidden); only a float is its own real window.
        let hidden = strip || self.lift_of(id).is_some_and(|l| self.cued(&l));
        let mut out: Vec<PlacementIntent> = float.then_some(PlacementIntent::DragOpacity { id, level: if hidden { DragLevel::Hidden } else { DragLevel::Normal } }).into_iter().collect();
        match self.managed.get(&id).map(|r| r.last_frame) {
            Some(frame) if strip => self.drag_hint(id, frame),
            _ => self.seam = None,
        }
        out.extend(self.decorations());
        out
    }

    /// A strip window dropped aimed at the floating layer: a float at its floating size where
    /// its thumbnail was - held by `grip` at the drop point - on the monitor under the drop.
    fn drop_float(&mut self, id: WindowId, drop: (f64, f64), grip: (f64, f64)) {
        if !self.strip_member(id) && !self.lifted(id) {
            return;
        }
        let Some(rec) = self.managed.get(&id).cloned() else {
            return;
        };
        let mon = pointer::monitor_at(&self.monitors, drop).unwrap_or(rec.monitor);
        if rec.maximized {
            self.force_restore(id);
        }
        if let Some(rec) = self.managed.get_mut(&id) {
            (rec.monitor, rec.maximized) = (mon, false);
        }
        self.intake.set_manual(id, Some(Placement::Floating));
        self.float_window(id, None, (None, None));
        self.refloat = self.land_float(id, drop, grip).map(|rect| (id, rect));
        self.floating.note_focus(Some(id));
    }

    /// A float at its floating size, held by `grip` at `drop`: the one landing the strip and overview share.
    fn land_float(&mut self, id: WindowId, drop: (f64, f64), grip: (f64, f64)) -> Option<Rect> {
        let rect = Rect::held_at(drop, grip, self.float_dims(id)?);
        self.workspaces.note_float(id, rect);
        self.seeded_floats.insert(id);
        Some(rect)
    }


    /// The drag frame's lift, if it carries `id`.
    fn lift_of(&self, id: WindowId) -> Option<Carry> {
        self.lift().filter(|l| l.id() == Some(id)).cloned()
    }

    /// The carry, as a drag frame's: one taken in overview is not the frame's business.
    fn lift(&self) -> Option<&Carry> {
        self.carry.as_ref().filter(|c| !c.in_overview)
    }

    fn lift_mut_strip(&mut self) -> Option<&mut Carry> {
        self.carry.as_mut().filter(|c| !c.in_overview)
    }

    /// What overview's pointer took: a strip carry passes through a session untouched.
    fn held(&self) -> Option<&Carry> {
        self.carry.as_ref().filter(|c| c.in_overview)
    }

    /// The carry in hand that the strip's drag passed into the open session.
    fn held_from_strip(&self) -> Option<&Carry> {
        self.held().filter(|c| self.overview.open && c.from_strip.is_some())
    }

    /// A column is in hand in the open session (its own, or one the tab strip passed in).
    fn column_in_hand(&self) -> bool {
        self.overview.open && self.held().is_some_and(Carry::is_column)
    }

    fn held_mut(&mut self) -> Option<&mut Carry> {
        self.carry.as_mut().filter(|c| c.in_overview)
    }

    fn take_held(&mut self) -> Option<Carry> {
        self.held()?;
        self.carry.take()
    }

    fn lift_mut(&mut self, id: WindowId) -> Option<&mut Carry> {
        self.lift_mut_strip().filter(|l| l.id() == Some(id))
    }

    fn end_lift(&mut self) {
        if self.lift().is_some() {
            self.carry = None;
        }
    }

    fn flight_id(&self) -> Option<WindowId> {
        self.flight.as_ref().map(|f| f.id)
    }

    /// A pending drop flight ends, by any path: the window it kept hidden is told *normal*, and in
    /// overview, which never hid it, the tile the flight held back is drawn by a repicture.
    pub(super) fn settle_flight(&mut self) -> Vec<PlacementIntent> {
        let Some(Flight { id, .. }) = self.flight.take() else {
            return Vec::new();
        };
        if self.overview.open {
            return self.repicture();
        }
        vec![PlacementIntent::DragOpacity { id, level: DragLevel::Normal }]
    }

    /// A window (or a column's visible windows) dropped or put back in overview flies to its tile;
    /// with no tile it lands at once.
    pub(super) fn begin_overview_flight(&mut self, ids: Vec<WindowId>) {
        let mut ids = ids.into_iter();
        self.flight = ids.next().map(|id| Flight { id, mates: ids.collect() });
        if self.flight_slot().is_none() {
            self.flight = None;
        }
    }

    /// Where the pending flight's thumbnail lands: the monitor and the slot, when it has one.
    fn flight_slot(&self) -> Option<(MonitorId, Rect)> {
        let Flight { id, mates } = self.flight.as_ref()?;
        // In overview the slot is the tiles' box in the picture, seen through the camera now.
        if self.overview.open {
            return self.monitors.iter().find_map(|m| {
                let standing = overview::Standing { hidden: Vec::new(), ..self.overview_standing(m) };
                let rows = standing.rows(&self.overview_camera(m));
                let tiles = rows.iter().flat_map(|r| r.columns.iter().flat_map(|c| c.tiles.iter()).chain(r.floats.iter())).filter(|t| t.id == *id || mates.contains(&t.id));
                tiles.map(|t| t.rect).reduce(Rect::union).map(|to| (m.id, to))
            });
        }
        match (self.assigned.get(&id), self.managed.get(&id)) {
            (Some(Target::MoveAndSize(to)), Some(rec)) => Some((rec.monitor, *to)),
            _ => None,
        }
    }

    fn lifted(&self, id: WindowId) -> bool {
        self.lift_of(id).is_some_and(|l| l.lifted)
    }

    fn carried(&self, id: WindowId) -> bool {
        self.lift_of(id).is_some_and(|l| l.carried())
    }

    /// A carried float dropped on the strip leaves the layer the way the manual toggle does, so no
    /// later observation sends it back; `reinsert_at` then seats it.
    fn leave_floating_layer(&mut self, id: WindowId) {
        self.workspaces.forget(id);
        self.floating.note_focus(None);
        self.intake.set_manual(id, Some(Placement::Column));
        self.automaton.restore_from_floating(id);
        self.focused = Some(id);
    }

    /// The first frame at least [`LIFT_PX`] from where the drag was taken takes the window
    /// out of its column; the next relayout closes the gap. A border resize (ticket 33's
    /// toggle) is not a carry: a frame whose size left the asked one lifts nothing.
    fn lift_check(&mut self, id: WindowId, frame: Rect) {
        let Some(l) = self.lift_of(id).filter(|l| !l.lifted) else {
            return;
        };
        if !lifts((frame.x - l.frame.x).hypot(frame.y - l.frame.y)) {
            return;
        }
        if self.column_of(id).is_none() {
            return;
        }
        if self.native_resize
            && matches!(self.assigned.get(&id), Some(Target::MoveAndSize(asked)) if config::native_resize(frame, *asked, 1.0).is_some())
        {
            return;
        }
        let origin = self.lift_off(id);
        // The grip and the thumbnail's size are read here, from a frame the move loop just
        // reported and the cursor it moves with: the frame remembered at drag start can be
        // stale (a strip window's events are held while the curtain is up), and a grip read
        // against it lands outside the window and hangs the thumbnail beside the hand.
        let grip = frame.grip_of(self.pointer.cursor());
        self.carry = Some(Carry { lifted: true, grip, frame, origin, ..l });
    }

    /// A window leaves its column: the place it leaves from, spelled as a drop target, is what a hand that
    /// passes into overview puts it back at.
    fn lift_off(&mut self, id: WindowId) -> DropTarget {
        let origin = self.seat_of(id).map_or(DropTarget::Nowhere, |(monitor, workspace, i)| {
            let col = &self.workspaces.list(monitor)[workspace].strip[i];
            match col.windows.as_slice() {
                [_] => DropTarget::Seam { monitor, workspace, at: i },
                ws => DropTarget::Merge { monitor, workspace, column: i, at: ws.iter().position(|w| *w == id).unwrap_or(0) },
            }
        });
        self.unstrip(id);
        self.follow_owed = None;
        origin
    }

    /// **Does this observed frame read as application fullscreen?** Entered when the frame
    /// covers the full bounds of the monitor; once the window is a column the model moves it,
    /// so position stops counting and it is kept while the observed *size* equals the
    /// monitor's. Style bits are no part of it. A held window is judged against its strip's
    /// monitor, a new one against the monitor the observation came from. A `Verb` column is
    /// ours, never the application's: it reads false, so its window stays under the strike rule.
    fn reads_fullscreen(&self, id: WindowId, frame: &Rect, seen_on: MonitorId) -> bool {
        let held = self.workspaces.monitor_ids().into_iter().find_map(|m| {
            let strips = self.workspaces.list(m).iter().flat_map(|w| &w.strip);
            strips.clone().find(|c| c.windows.contains(&id)).map(|c| (m, c.fullscreen))
        });
        if matches!(held, Some((_, Some(Fullscreen::Verb(_))))) {
            return false;
        }
        let (mon, was) = held.map_or((seen_on, false), |(m, f)| (m, f.is_some()));
        let Some(b) = self.monitor(mon).map(|m| m.bounds) else {
            return false;
        };
        let eps = MATCH_EPS;
        if was {
            (frame.w - b.w).abs() <= eps && (frame.h - b.h).abs() <= eps
        } else {
            frame.x <= b.x + eps
                && frame.y <= b.y + eps
                && frame.right() >= b.right() - eps
                && frame.bottom() >= b.bottom() - eps
        }
    }

    /// On a strip somewhere - the shown workspace or a hidden one. A window of a
    /// hidden workspace is as much a member of its strip as any other; it is simply
    /// parked, and parking is not a kind of absence.
    fn strip_member(&self, id: WindowId) -> bool {
        self.workspaces.on_any_strip(id)
    }

    /// The window enters its column through a placement-restore call.
    fn force_restore(&mut self, id: WindowId) {
        // Dropping the last target is what makes the next relayout write again: the
        // rectangle has not changed, only the way it has to be applied.
        self.assigned.remove(&id);
        self.pending_restore.insert(id);
    }

    /// The drop point of a native title-bar drag, turned into a place on the strip.
    /// The seam, or for a lifted window the column slot, nearest the drop, measured against the
    /// columns as they are laid out now.
    fn reinsert_at(&mut self, id: WindowId, drop: (f64, f64)) {
        if !self.strip_member(id) && !self.carried(id) {
            return;
        }
        let Some(rec) = self.managed.get(&id).cloned() else {
            return;
        };
        // The strip is the one under the drop, which is not always the window's last monitor.
        let mon = pointer::monitor_at(&self.monitors, drop).unwrap_or(rec.monitor);
        if self.monitor(mon).is_none() {
            return;
        }
        let was_lifted = self.carried(id);
        self.unstrip(id);
        // A lifted window dropped maximized leaves that state by placement-restore, as every
        // window entering a column does (a plain move cannot strip it); a click that never
        // lifted changes nothing.
        if rec.maximized && was_lifted {
            self.force_restore(id);
        }
        // The strip position of the drop, and the seam it falls into - one pure rule
        // (ticket 28), shared with the hint the second overlay drew during the drag,
        // so the two can never disagree.
        let held = self.lift_of(id).and_then(|l| l.aim).map(|a| a.target);
        let place = was_lifted.then(|| self.drop_place(mon, id, drop, held)).flatten();
        let at = self.seam_at(mon, self.workspaces.active_index(mon), Newcomer::Window(id), drop.0, drop.0).map_or(0, |(at, _)| at);
        if let Some(rec) = self.managed.get_mut(&id) {
            rec.entry_x = drop.0;
            rec.monitor = mon;
            rec.maximized = rec.maximized && !was_lifted;
        }
        let width = self.new_column_width(mon);
        let strip = self.workspaces.strip_mut(mon);
        if let Some(DropPlace::Join { col, slot, .. }) = place {
            column::merge_at(strip, col, slot, id);
            return;
        }
        let at = at.min(strip.len());
        // Born at the configured default width, as the overview's drop and adoption are.
        let mut col = column::single(id);
        col.width = width;
        strip.insert(at, col);
    }
    /// Which strip a window sits on, and where along it - **the shown workspaces
    /// only**. Every caller is a gesture aimed at what is on screen; a window on a
    /// hidden workspace has no column the user can point at.
    fn column_of(&self, id: WindowId) -> Option<(MonitorId, usize)> {
        self.workspaces.monitor_ids().into_iter().find_map(|mon| {
            self.workspaces
                .strip(mon)
                .iter()
                .position(|c| c.windows.contains(&id))
                .map(|i| (mon, i))
        })
    }

    /// Where a keyboard action is addressed. **Focus picks the column** - and with
    /// focus not on the strip at all, the column is the active workspace's own
    /// remembered focus, on the monitor the last activation named (issue 15). That is
    /// the second half of the cursor doctrine, and it is what makes a click into an
    /// unmanaged window leave the keyboard where the user is rather than where the
    /// program last was.
    ///
    /// With nothing remembered either, the first column of the first strip answers,
    /// because a keystroke on a desktop that has never been touched must still do
    /// something.
    fn focus_position(&self) -> Option<(MonitorId, usize)> {
        self.focused
            .and_then(|f| self.column_of(f))
            .or_else(|| {
                let m = self.action_monitor()?;
                let idx = self
                    .workspaces
                    .active_workspace(m)
                    .and_then(|w| w.focused)
                    .and_then(|id| self.column_of(id))
                    .filter(|(had, _)| *had == m)
                    .map_or(0, |(_, i)| i);
                (!self.workspaces.strip(m).is_empty()).then_some((m, idx))
            })
            .or_else(|| {
                self.workspaces
                    .monitor_ids()
                    .into_iter()
                    .find(|m| !self.workspaces.strip(*m).is_empty())
                    .map(|m| (m, 0))
            })
    }

    /// **The frame steps off the end of a strip onto the next monitor**, and stands on
    /// the column nearest where it came from: the first one entering from the left, the
    /// last entering from the right - the strips read as one line across the screens. No
    /// wrap: past the outermost monitor there is nowhere, and the frame stays.
    fn overview_cross(&mut self, mon: MonitorId, right: bool, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(to) = self.monitor_next(mon, right) else {
            return Vec::new();
        };
        let mut out = self.focus_monitor(to, at_ms);
        if !self.workspaces.strip(to).is_empty() {
            let end = if right { Action::FocusColumnFirst } else { Action::FocusColumnLast };
            out.extend(self.act(end, at_ms));
        }
        out.push(PlacementIntent::OverviewMotion(std::mem::take(&mut self.motion)));
        out.extend(self.repicture());
        out
    }

    /// Which window of a column a keyboard action lands on: the column's **own**
    /// focused window, so walking to a column and back finds it where it was left.
    fn column_window(&self, mon: MonitorId, idx: usize) -> Option<WindowId> {
        let c = self.workspaces.strip(mon).get(idx)?;
        c.windows.get(c.focus).copied()
    }

    /// One named window of a column, for the one caller that means a window other than
    /// the focused one: the vertical gesture, which is aimed by the eye.
    fn column_window_at(&self, mon: MonitorId, idx: usize, win: usize) -> Option<WindowId> {
        self.workspaces.strip(mon).get(idx)?.windows.get(win).copied()
    }

    /// **The viewport follows focus**: the minimal scroll that brings the focused
    /// column fully into view, from wherever the viewport already is. One keystroke, no
    /// separate scroll step - and "minimal" is what makes a column already on screen
    /// cost no movement at all. That is `center-focused-column = "never"`; the other two
    /// of niri's words centre it ([`follow_offset`]).
    ///
    /// The same function the vertical offset uses one axis over
    /// ([`crate::model::strip::scroll_to_show`]),
    /// so a column wider than the viewport aligns to its left edge rather than
    /// oscillating between two impossible constraints.
    fn follow(&mut self, mon: MonitorId, idx: usize) {
        let Some(m) = self.monitor(mon).cloned() else {
            return;
        };
        let widths = self.actual_widths(mon, &m);
        if idx >= widths.len() {
            return;
        }
        let xs = positions(&widths, self.gap(&m));
        let from = self.workspaces.offset(mon);
        let area = self.area(&m);
        let prev = self.followed.and_then(|id| self.column_of(id)).filter(|(m, _)| *m == mon).map(|(_, i)| i);
        self.followed = self.column_window(mon, idx);
        // The offset belongs to the **workspace** - which is the whole of "returning
        // to a workspace shows it exactly as it was left".
        self.workspaces
            .set_offset(mon, follow_offset(self.center_focused, &xs, &widths, idx, prev, area.w, from));
    }

    /// One rung of the width cycle, the full-width toggle, or the width a new column
    /// would have been born at. The ladder needs the column's **actual** width, never
    /// the assigned one: from 47 % "wider" means 1/2, not "the next preset after a
    /// remembered index" (issue 17).
    fn resize(&mut self, mon: MonitorId, idx: usize, action: Action) {
        let Some(m) = self.monitor(mon).cloned() else {
            return;
        };
        let actual = self
            .actual_widths(mon, &m)
            .get(idx)
            .copied()
            .unwrap_or_default();
        let (area, gap) = (self.area(&m), self.gap(&m));
        // Both are read before the strip is borrowed mutably, and both are what config
        // says rather than what this module decides.
        let fresh = self.new_column_width(mon);
        let cycle = self.width_cycle.clone();
        let Some(col) = self.workspaces.strip_mut(mon).get_mut(idx) else {
            return;
        };
        match action {
            Action::WidthWider => col.width.wider(&cycle, actual, area.w, gap),
            Action::WidthNarrower => col.width.narrower(&cycle, actual, area.w, gap),
            // **Reset means "what a new column here would get"**, not a constant: a
            // window rule's `default-width` is the same hook, so the verb undoes a
            // gesture rather than overriding a declaration.
            Action::ResetColumnWidth => col.width = fresh,
            _ => col.width.toggle_full(),
        }
    }

    /// **Centre the focused column in the viewport.** A scroll and nothing else -
    /// the column's width, membership and focus are untouched.
    ///
    /// The follow that every verb ends with cannot undo this: a centred column is fully
    /// in view, and following is the *minimal* shift that makes it so, which is none.
    fn center(&mut self, mon: MonitorId, idx: usize) {
        let Some(m) = self.monitor(mon).cloned() else {
            return;
        };
        let widths = self.actual_widths(mon, &m);
        let Some(w) = widths.get(idx).copied() else {
            return;
        };
        let xs = positions(&widths, self.gap(&m));
        let area = self.area(&m);
        self.workspaces
            .set_offset(mon, xs[idx] - (area.w - w) / 2.0);
    }

    /// **Grow the focused column into whatever the viewport is not already showing.**
    /// Every other column standing in the viewport keeps the width it has; what is left
    /// of the layout area once they and their gaps are spent is this column's.
    ///
    /// A custom width, deliberately: the answer is a number of pixels on *this* monitor
    /// and there is no fraction that means it. A cycle step from here is the ladder,
    /// which is exactly what a custom width already gets (issue 17).
    ///
    /// `ponytail:` one pass. Which columns count as visible is read before the resize,
    /// so growing this one can push a neighbour off the edge it was measured on. A
    /// second pass would chase its own tail; it goes in if the one-pass answer is ever
    /// actually complained about.
    fn expand(&mut self, mon: MonitorId, idx: usize) {
        let Some(m) = self.monitor(mon).cloned() else {
            return;
        };
        let (area, gap) = (self.area(&m), self.gap(&m));
        let widths = self.actual_widths(mon, &m);
        if idx >= widths.len() {
            return;
        }
        let xs = positions(&widths, gap);
        let from = self.workspaces.offset(mon);
        let taken: f64 = widths
            .iter()
            .enumerate()
            .filter(|(i, w)| *i != idx && xs[*i] < from + area.w && xs[*i] + **w > from)
            .map(|(_, w)| w + gap)
            .sum();
        let free = area.w - taken;
        if free < 1.0 {
            return;
        }
        if let Some(col) = self.workspaces.strip_mut(mon).get_mut(idx) {
            col.width.set_custom(free);
        }
    }

    /// **Look at workspace `idx` of this monitor**, by index rather than by a step.
    ///
    /// Every index below `workspace::SLOTS` is always in range, because the ten always
    /// exist (ADR 0003) - which is what makes `Alt+7` mean the seventh slot rather than
    /// nothing. The guard below therefore refuses only an index past the whole list,
    /// which above the tenth slot means a tail that has nothing at that index. It stays a
    /// silent refusal and it still creates nothing: a workspace born by number would be
    /// trimmed off the tail on the same turn, and "the twelfth" would quietly become the
    /// eleventh.
    ///
    /// [`Layout::switch_workspace`] is the one-step sibling of this; the two share the
    /// tail rather than one calling the other because a step has a direction to refuse
    /// at the ends of the list and an index has a length to refuse against.
    fn goto_workspace(&mut self, mon: MonitorId, idx: usize, at_ms: u64) -> Vec<PlacementIntent> {
        if idx >= self.workspaces.list(mon).len() || idx == self.workspaces.active_index(mon) {
            return Vec::new();
        }
        let held = self.holds_foreground(mon);
        let was = self.focused;
        self.block_motion(mon, self.workspaces.active_index(mon), idx);
        self.look_at_workspace(mon, idx);
        let mut out = self.relayout(at_ms);
        if let Some(id) = self.focused.filter(|id| Some(*id) != was) {
            out.push(PlacementIntent::Focus { id });
        }
        let out = self.after_strikes(out, at_ms);
        self.foreground_leaves(held, out)
    }

    /// The shared core of a workspace switch: the workspace being left writes down its
    /// focused window before the viewport looks away, and focus moves to the one now shown.
    fn look_at_workspace(&mut self, mon: MonitorId, idx: usize) {
        if self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m) == Some(mon) {
            self.workspaces.active_mut(mon).focused = self.focused;
        }
        self.workspaces.set_active(mon, idx);
        self.focused = self
            .workspaces
            .active_workspace(mon)
            .and_then(|w| w.focused)
            .filter(|id| self.column_of(*id).map(|(m, _)| m) == Some(mon))
            .or_else(|| self.column_window(mon, 0));
    }

    /// **Move the keyboard to another monitor, carrying nothing.**
    ///
    /// This is the one verb that writes the active monitor by hand; every other writer
    /// of it is an external activation (issue 15). Writing it is the whole point: the
    /// target monitor's strip may be empty, and then there is no focus to move and the
    /// next verb must still be addressed to the screen the user asked for.
    fn focus_monitor(&mut self, to: MonitorId, at_ms: u64) -> Vec<PlacementIntent> {
        if self.monitor(to).is_none() {
            return Vec::new();
        }
        if let Some((m, _)) = self.focused.and_then(|f| self.column_of(f)) {
            self.workspaces.active_mut(m).focused = self.focused;
        }
        let was = self.focused;
        self.active_monitor = Some(to);
        self.focused = self
            .workspaces
            .active_workspace(to)
            .and_then(|w| w.focused)
            .filter(|id| self.column_of(*id).map(|(m, _)| m) == Some(to))
            .or_else(|| self.column_window(to, 0));
        let mut out = self.relayout(at_ms);
        if let Some(id) = self.focused.filter(|id| Some(*id) != was) {
            out.push(PlacementIntent::Focus { id });
        }
        self.after_strikes(out, at_ms)
    }

    /// One keyboard verb, performed. Every one of them ends the same way: follow the
    /// focus, lay the strip out again, and let the differ decide who actually moved.
    /// Scrolling is therefore not a separate mechanism - a column that left the
    /// viewport parks and a column that entered it unparks, in the normal placement
    /// episode the relayout already opens.
    fn act(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        if action == Action::Exit {
            return vec![PlacementIntent::Exit];
        }
        // **The two requests to reality are the shell's, whole.** They address the
        // window the person is *looking at*, and that is Windows' foreground - not the
        // model's focus. The two disagree constantly and are allowed to: a full-screen
        // game holds the foreground while the ring stands on a column on the other
        // monitor, and the model answering this verb from its own focus closed that
        // column instead of the game. The shell strikes the live foreground now
        // (`shell::pump::request`), managed or not, and the chord never gets this far.
        //
        // The model hears the outcome the way it hears every other departure: the window
        // leaves the layout when reality reports it gone and is minimized when reality
        // reports it minimized, through the very door a click on the title bar uses. An
        // application that puts up "save your work?" and stays therefore leaves the ring
        // where it was, which is the honest answer and used to be a lie.
        if matches!(action, Action::CloseWindow | Action::MinimizeWindow) {
            return Vec::new();
        }
        // Switching workspaces addresses a **monitor**, not a column, and must work
        // from a workspace that has just been emptied - which has no column to be
        // addressed through. Every other verb below needs one and stops without it.
        if matches!(action, Action::WorkspaceUp | Action::WorkspaceDown) {
            let Some(mon) = self.action_monitor() else {
                return Vec::new();
            };
            return self.switch_workspace(mon, action == Action::WorkspaceDown, at_ms);
        }
        // The workspace verbs that name a workspace rather than a step, and the monitor
        // verbs that carry nothing. All of them address a monitor and none of them needs
        // a column, so they answer here beside the two above.
        match action {
            Action::FocusWorkspace(n) => {
                let Some(mon) = self.action_monitor() else {
                    return Vec::new();
                };
                return self.goto_workspace(mon, n as usize, at_ms);
            }
            Action::FocusWorkspacePrevious => {
                let Some(mon) = self.action_monitor() else {
                    return Vec::new();
                };
                let Some(back) = self.workspaces.previous(mon) else {
                    return Vec::new();
                };
                return self.goto_workspace(mon, back, at_ms);
            }
            Action::FocusMonitorLeft | Action::FocusMonitorRight => {
                let Some(mon) = self.action_monitor() else {
                    return Vec::new();
                };
                let Some(to) = self.monitor_beside(mon, action == Action::FocusMonitorRight) else {
                    return Vec::new();
                };
                return self.focus_monitor(to, at_ms);
            }
            // Monitors are ordered by where they sit, here as everywhere else: the index
            // counts screens from the left, not the order the OS enumerated them in.
            Action::FocusMonitor(n) => {
                let mut ordered: Vec<(f64, MonitorId)> =
                    self.monitors.iter().map(|m| (m.bounds.x, m.id)).collect();
                ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
                let Some((_, to)) = ordered.get(n as usize).copied() else {
                    return Vec::new();
                };
                return self.focus_monitor(to, at_ms);
            }
            _ => {}
        }
        // The floating verbs address no column either: one addresses the monitor's whole
        // layer, the others the window under the foreground - which may itself be a
        // float, and a float has no column to be found through.
        match action {
            Action::ToggleFloatingLayer => return self.toggle_layer(),
            Action::ToggleWindowFloating => return self.toggle_window_floating(at_ms),
            Action::FullscreenWindow => return self.fullscreen_window(at_ms),
            Action::ToggleWindowPinned => return self.toggle_pinned(),
            Action::SwitchFocusBetweenFloatingAndTiling => return self.switch_focus_layer(),
            // Overview addresses no column and no monitor either: it is raised on all
            // of them at once.
            Action::ToggleOverview => return self.toggle_overview(at_ms),
            Action::OverviewZoomIn => return self.overview_zoom_by(1.0, at_ms),
            Action::OverviewZoomOut => return self.overview_zoom_by(-1.0, at_ms),
            Action::ToggleShelfPanel => {
                return self.action_monitor().map_or_else(Vec::new, |m| self.shelf_toggle(m));
            }
            // The Frame shell's drawers are the shell's own business (ADR 0009).
            Action::ToggleLauncher
            | Action::ToggleDashboard
            | Action::ToggleSession
            | Action::ToggleUtilities
            | Action::ToggleNightLight
            | Action::MediaPlayPause
            | Action::MediaNext
            | Action::MediaPrevious
            | Action::NextSkin => {
                return Vec::new();
            }
            // The system levels likewise (`shell::levels`).
            Action::VolumeUp | Action::VolumeDown | Action::ToggleMute | Action::BrightnessUp | Action::BrightnessDown => {
                return Vec::new();
            }
            _ => {}
        }
        let Some((mon, at)) = self.focus_position() else {
            return Vec::new();
        };
        let was = self.focused;
        // A first keystroke with nothing focused claims the fallback column rather than
        // stepping away from it.
        let stepping = was.is_some_and(|f| self.strip_member(f));
        let len = self.workspaces.strip(mon).len();
        let mut idx = at;

        // The vertical axis. Every one of these ends somewhere the ordinary tail of
        // this function cannot reach - another workspace, or another monitor - so they
        // return rather than fall through it.
        match action {
            Action::MoveColumnToWorkspaceUp
            | Action::MoveColumnToWorkspaceDown
            | Action::MoveWindowToWorkspaceUp
            | Action::MoveWindowToWorkspaceDown => {
                let down = matches!(
                    action,
                    Action::MoveColumnToWorkspaceDown | Action::MoveWindowToWorkspaceDown
                );
                let whole = matches!(
                    action,
                    Action::MoveColumnToWorkspaceUp | Action::MoveColumnToWorkspaceDown
                );
                let Some(to) = self.workspaces.neighbour(mon, down) else {
                    return Vec::new();
                };
                let to = Landing { mon, ws: to, at: None };
                return self.transplant(mon, idx, to, whole, at_ms);
            }
            // The same two payloads, aimed at a workspace by number instead of by a
            // step. All ten are always in range (ADR 0003); **an index past the whole
            // list is a silent refusal**, and the guard is here rather than downstream
            // because the transplant would otherwise grow the list to reach the index it
            // was handed.
            Action::MoveColumnToWorkspace(n) | Action::MoveWindowToWorkspace(n) => {
                let to = n as usize;
                if to >= self.workspaces.list(mon).len() {
                    return Vec::new();
                }
                let whole = matches!(action, Action::MoveColumnToWorkspace(_));
                let to = Landing { mon, ws: to, at: None };
                return self.transplant(mon, idx, to, whole, at_ms);
            }
            Action::MoveColumnToMonitorLeft
            | Action::MoveColumnToMonitorRight
            | Action::MoveWindowToMonitorLeft
            | Action::MoveWindowToMonitorRight => {
                let right = matches!(
                    action,
                    Action::MoveColumnToMonitorRight | Action::MoveWindowToMonitorRight
                );
                let whole = matches!(
                    action,
                    Action::MoveColumnToMonitorLeft | Action::MoveColumnToMonitorRight
                );
                let Some(to) = self.monitor_beside(mon, right) else {
                    return Vec::new();
                };
                let ws = self.workspaces.active_index(to);
                let to = Landing { mon: to, ws, at: None };
                return self.transplant(mon, idx, to, whole, at_ms);
            }
            _ => {}
        }

        match action {
            // Every column, parked ones included: the strip is one list and parking is
            // a consequence of where the viewport is, not a property of a column. A
            // **collapsed** one is the other case entirely - it is not on the strip to
            // step onto - and [`Layout::step_column`] is where that is said. Nowhere
            // that way is the same refusal the end of the strip always was: stay put.
            Action::FocusColumnLeft | Action::FocusColumnRight if stepping => {
                idx = self
                    .step_column(mon, idx, action == Action::FocusColumnRight)
                    .unwrap_or(idx);
            }
            // The ends of the strip, named rather than stepped to. No `stepping` guard:
            // "the first column" is where the user asked to be even from a standing
            // start, whereas "one to the left" of nothing is not a step at all.
            Action::FocusColumnFirst | Action::FocusColumnLast => {
                idx = self
                    .end_column(mon, action == Action::FocusColumnLast)
                    .unwrap_or(idx);
            }
            // **An index past the end of the strip is a silent refusal**, exactly as
            // `focus-column-left` is at the left edge.
            Action::FocusColumn(n) => {
                if (n as usize) >= len {
                    return Vec::new();
                }
                idx = n as usize;
            }
            // **Past the neighbour the user can see**, which over a collapsed one is
            // not a swap: swapping with a column of no width moves the picture not at
            // all, and the user presses again to cross a hole that was never there.
            // Lift and re-seat instead - `insert` at the target lands after it going
            // right and before it going left, in one line for both hands.
            Action::MoveColumnLeft | Action::MoveColumnRight => {
                if let Some(to) = self.step_column(mon, idx, action == Action::MoveColumnRight) {
                    let strip = self.workspaces.strip_mut(mon);
                    let col = strip.remove(idx);
                    strip.insert(to, col);
                    idx = to;
                }
            }
            Action::MoveColumnToFirst if idx > 0 => {
                let col = self.workspaces.strip_mut(mon).remove(idx);
                self.workspaces.strip_mut(mon).insert(0, col);
                idx = 0;
            }
            Action::MoveColumnToLast if idx + 1 < len => {
                let col = self.workspaces.strip_mut(mon).remove(idx);
                self.workspaces.strip_mut(mon).push(col);
                idx = len - 1;
            }
            Action::WidthWider
            | Action::WidthNarrower
            | Action::ToggleFullWidth
            | Action::ResetColumnWidth => self.resize(mon, idx, action),
            Action::ExpandColumnToAvailableWidth => self.expand(mon, idx),
            // A scroll, not a rearrangement: nothing about the column changes, so this
            // is the one verb here that touches neither the strip nor a width.
            Action::CenterColumn => self.center(mon, idx),
            // The column-membership verbs. All of them are the same shape: the strip is
            // rearranged by `column`, the moved window loses its height share, and the
            // ordinary tail of this function does the rest.
            Action::ConsumeWindowFromRight | Action::ConsumeWindowFromLeft => {
                let left = action == Action::ConsumeWindowFromLeft;
                if let Some((w, at)) = column::consume(self.workspaces.strip_mut(mon), idx, left) {
                    self.forget_share(w);
                    idx = at;
                }
            }
            Action::ConsumeOrExpelWindowLeft | Action::ConsumeOrExpelWindowRight => {
                let left = action == Action::ConsumeOrExpelWindowLeft;
                if let Some((w, to)) = column::send(self.workspaces.strip_mut(mon), idx, left) {
                    self.forget_share(w);
                    idx = to;
                }
            }
            Action::ExpelWindowToRight | Action::ExpelWindowToLeft => {
                let left = action == Action::ExpelWindowToLeft;
                if let Some((w, to)) = column::expel(self.workspaces.strip_mut(mon), idx, left) {
                    self.forget_share(w);
                    idx = to;
                }
            }
            Action::FocusWindowUp | Action::FocusWindowDown if stepping => {
                // A tabbed column's keyboard steps never land on a minimized tab (ADR 0014).
                let managed = &self.managed;
                column::focus_window(
                    self.workspaces.strip_mut(mon),
                    idx,
                    action == Action::FocusWindowDown,
                    |w| managed.get(&w).is_some_and(|r| r.minimized),
                );
            }
            // Reordering inside the column. Nothing leaves the column, so no height
            // share dies and the strip is not touched at all.
            Action::MoveWindowUp | Action::MoveWindowDown => {
                column::move_window(
                    self.workspaces.strip_mut(mon),
                    idx,
                    action == Action::MoveWindowDown,
                );
            }
            // The display mode, and the only caller of the toggle in the program: the
            // program never switches modes by itself, on anything. The tail of this
            // function then does the rest - the visible tab is the column's focused
            // window, so focus follows it without a line here saying so.
            Action::ToggleTabbed => {
                if let Some(col) = self.workspaces.strip_mut(mon).get_mut(idx) {
                    tabbed::toggle(col);
                }
            }
            _ => {}
        }

        self.focused = self.column_window(mon, idx);
        self.follow(mon, idx);
        let mut out = self.relayout(at_ms);
        if let Some(id) = self.focused.filter(|id| Some(*id) != was) {
            out.push(PlacementIntent::Focus { id });
        }
        self.after_strikes(out, at_ms)
    }

    /// One swallowed pointer event. The deciding all happened in
    /// [`crate::model::pointer`]; everything below performs what it decided with the
    /// three things only the layout knows - where the viewports sit, which column is
    /// focused, and who is currently in the user's hand.
    fn pointer(&mut self, input: PointerInput, at_ms: u64) -> Vec<PlacementIntent> {
        let was_open = self.overview.open;
        // **Shift + wheel in overview, `focus` (niri)**: the vertical notch is the horizontal one,
        // up going left, stepping from the column under the pointer rather than the focused one.
        let input = match input {
            PointerInput::Wheel { horizontal: false, delta, shift: true }
                if was_open && self.overview_mouse.shift_wheel == config::ShiftWheel::Focus =>
            {
                let under = overview::strip_window_at(&self.overview_rows(), self.pointer.cursor());
                if let Some(id) = under.filter(|id| self.column_of(*id).is_some()) {
                    self.focused = Some(id);
                }
                PointerInput::Wheel { horizontal: true, delta: -delta, shift: false }
            }
            _ => input,
        };
        // A scroll takes a caught glide over: it rests where the picture stood, then the wheel acts.
        // A touchpad's finger takes the caught picture as it stands instead (it moves it 1:1), and so
        // does a zoom (it goes on from the off-rest picture instead of snapping it).
        let finger = was_open
            && matches!(input, PointerInput::Wheel { delta, shift: false, .. } if !pointer::is_discrete(delta));
        if self.overview.caught && !finger && matches!(input, PointerInput::Wheel { .. }) {
            self.overview_grab_end(at_ms);
        }
        // **`Ctrl`+wheel and the pinch are the canvas zoom**: out of the strip into
        // overview, and in overview either way.
        if let PointerInput::Zoom { delta } = input {
            return self.overview_zoom_by(f64::from(delta) / f64::from(pointer::NOTCH), at_ms);
        }
        // **Over the zoom bar the wheel zooms without `Ctrl`**, about the monitor's centre.
        if let (true, PointerInput::Wheel { horizontal: false, delta, shift: false }) = (was_open, input) {
            if let Some((monitor, _)) = self.overview_bar_at(self.pointer.cursor()) {
                let zoom = self.overview.zoom * overview::ZOOM_STEP.powf(f64::from(delta) / f64::from(pointer::NOTCH));
                return self.overview_zoom_to(zoom.min(overview::ZOOM_BAR_MAX), Some(monitor), false, at_ms);
            }
        }
        // **Inside overview the wheel needs no `Mod`** (niri): the overlay reports it, so
        // nothing holds its aim - the cursor is the aim - and a touchpad's stream is one
        // workspace per notch of travel rather than one per event.
        let on_overview = was_open && matches!(input, PointerInput::Wheel { .. });
        if on_overview {
            self.pointer.feed(PointerInput::ModUp);
            if let (true, PointerInput::Wheel { delta, horizontal, .. }) = (finger, input) {
                return self.overview_touch(delta, horizontal, at_ms);
            }
        }
        let before = if on_overview { self.wheel_stand(input) } else { None };
        let mut out = self.pointer_event(input, at_ms);
        // The relayout is silent while the session is up, so the picture is redrawn here
        // - the same close the keyboard's verbs get.
        if on_overview && self.overview.open {
            out.push(PlacementIntent::OverviewMotion(std::mem::take(&mut self.motion)));
            out.extend(self.recamera());
            out.extend(before.and_then(|b| self.wheel_throw(b)));
        }
        out
    }

    /// **The hot corner**: the pointer arriving on a monitor's outermost corner pixel
    /// toggles overview, through the chord's own verb. Once per arrival: the pointer has to
    /// leave the pixel before it can fire again, and an arrival that was silenced
    /// (fullscreen in front, a corner not in the monitor's set, a resize in hand) is
    /// still an arrival, so ending the silence under a resting pointer fires nothing.
    ///
    fn hot_corner(&mut self, p: (f64, f64), fullscreen: &[MonitorId], at_ms: u64) -> Vec<PlacementIntent> {
        let hit = self.monitors.iter().find_map(|m| {
            let b = m.bounds;
            let col = if p.0 >= b.x && p.0 < b.x + 1.0 { 0 } else if p.0 < b.right() && p.0 >= b.right() - 1.0 { 1 } else { return None };
            let row = if p.1 >= b.y && p.1 < b.y + 1.0 { 0 } else if p.1 < b.bottom() && p.1 >= b.bottom() - 1.0 { 2 } else { return None };
            // Only a corner of the virtual desktop is a corner: one a neighbour touches is a
            // pixel the pointer slides *through* on its way across the seam (spec story 16).
            let (dx, dy) = (if col == 0 { -1.0 } else { 1.0 }, if row == 0 { -1.0 } else { 1.0 });
            let (cx, cy) = (if col == 0 { b.x } else { b.right() - 1.0 }, if row == 0 { b.y } else { b.bottom() - 1.0 });
            let shared = [(cx + dx, cy), (cx, cy + dy), (cx + dx, cy + dy)]
                .iter()
                .any(|q| self.monitors.iter().any(|o| o.id != m.id && o.bounds.holds(*q)));
            (!shared).then_some((m.id, col + row))
        });
        // The hook reports the pointer unclipped: pushed into the corner it reads off-screen,
        // and a resting hand jitters inward. Only a real departure re-arms.
        let near = |(mon, c): (MonitorId, usize)| {
            self.monitor(mon).is_some_and(|m| {
                let b = m.bounds;
                let x = if c & 1 == 0 { b.x } else { b.right() - 1.0 };
                let y = if c & 2 == 0 { b.y } else { b.bottom() - 1.0 };
                (p.0 - x).abs() < CORNER_REARM_PX && (p.1 - y).abs() < CORNER_REARM_PX
            })
        };
        let on_screen = self.monitors.iter().any(|m| m.bounds.holds(p));
        if hit.is_none() && self.corner_in.is_some_and(|h| near(h) || !on_screen) {
            return Vec::new();
        }
        let arrived = hit.filter(|h| Some(*h) != self.corner_in);
        self.corner_in = hit;
        let Some((mon, corner)) = arrived else {
            return Vec::new();
        };
        let key = self.monitor(mon).and_then(|m| m.key.as_deref());
        let set = key
            .and_then(|k| self.monitor_corners.iter().find(|m| config::same_key(&m.key, k)))
            .map_or(self.hot_corners, |m| m.corners);
        if !set.has(corner) || fullscreen.contains(&mon) || self.pointer.resizing() || self.overview.button_pan.is_some() {
            return Vec::new();
        }
        if !self.overview.open && self.content_drag_open() {
            self.drag_overview = true;
        }
        let bounds = self.monitor(mon).map(|m| m.bounds);
        let mut out = self.toggle_overview(at_ms);
        if let Some(bounds) = bounds.filter(|_| self.corner_effects.0 != 0) {
            out.push(PlacementIntent::CornerFlash { monitor: mon, bounds, corner, effects: self.corner_effects });
        }
        out
    }

    fn pointer_event(&mut self, input: PointerInput, at_ms: u64) -> Vec<PlacementIntent> {
        // **The button coming up ends a content drag**, wherever the load is.
        let mut out = Vec::new();
        if let PointerInput::Button { button: MouseButton::Left, down: false } = input {
            // **The window the load fell into is focused as by a click**, found by the
            // model's own rectangles, floats first. Over the bar, or a picture, none.
            let target = (self.content_drag_open()
                && !self.drag_over_bar
                && !self.overview.open)
                .then(|| self.window_at(self.pointer.cursor()))
                .flatten();
            out = self.end_content_drag(at_ms);
            out.extend(target.map(|id| PlacementIntent::Focus { id }));
            // The activation the press made is followed now, unless the window was lifted off its strip.
            if let Some((mon, col)) = self.follow_owed.take().and_then(|id| self.column_of(id)) {
                self.follow(mon, col);
                out.extend(self.relayout(at_ms));
            }
        }
        // **Every right button event ends the grab in force.** Down and up both, so a
        // second press on the very same pixel reads the strip afresh rather than
        // inheriting a column the first gesture has since moved out from under it.
        if let PointerInput::Button {
            button: MouseButton::Right,
            ..
        } = input
        {
            self.grab = None;
        }
        // **A right press while a drag frame carries a strip window flips its target**,
        // with or without `Mod`: it is never a resize then.
        // With the frame open and nothing in hand (overview, an unmanaged window) it does nothing.
        // A window handed over to overview answers the buttons as any carry there does.
        if let PointerInput::Button { button: button @ (MouseButton::Right | MouseButton::Middle), down: true } = input {
            if self.held_from_strip().is_some() {
                return self.overview_button_pan(button, PointerPhase::Down, self.overview.at, at_ms);
            }
        }
        let frame_open = self.frame_since.is_some_and(|s| at_ms.saturating_sub(s) < DRAG_TIMEOUT_MS);
        if matches!(input, PointerInput::Button { button: MouseButton::Right, down: true }) && (frame_open || self.lift().is_some()) {
            return self.flip_target();
        }
        if matches!(input, PointerInput::Button { button: MouseButton::Middle, down: true }) && (frame_open || self.lift().is_some()) {
            return self.pin_target();
        }
        for act in self.pointer.feed(input) {
            out.extend(self.pointer_act(act, at_ms));
        }
        match input {
            PointerInput::Button { button: MouseButton::Left, down: true } => {
                self.drag_press = Some(self.pointer.cursor());
            }
            PointerInput::Moved { x, y } => {
                self.guess_drag((x, y));
                self.overview_pan_moved((x, y), at_ms);
                // A window handed over from the strip is fed by the pointer the move loop reports.
                if self.held_from_strip().is_some() {
                    out.extend(self.aim_hint((x, y)));
                }
                out.extend(self.overview_clock(at_ms));
                out.extend(self.live_hold_clock(at_ms));
            }
            _ => {}
        }
        out
    }

    fn pointer_act(&mut self, act: Act, at_ms: u64) -> Vec<PlacementIntent> {
        match act {
            // A discrete wheel step is a verb the strip already knows. The viewport
            // follows focus inside it, so there is no second scrolling mechanism.
            Act::Verb(a @ (Action::MoveColumnToWorkspaceUp | Action::MoveColumnToWorkspaceDown)) => {
                // **A carry is about the gesture's monitor**, not the focused one: the
                // column is that monitor's own focused one.
                let Some(mon) = pointer::monitor_at(&self.monitors, self.pointer.aim()) else {
                    return Vec::new();
                };
                let idx = match self.focused.and_then(|f| self.column_of(f)) {
                    Some((m, i)) if m == mon => i,
                    _ => self
                        .workspaces
                        .active_workspace(mon)
                        .and_then(|w| w.focused)
                        .and_then(|id| self.column_of(id))
                        .filter(|(m, _)| *m == mon)
                        .map_or(0, |(_, i)| i),
                };
                let down = a == Action::MoveColumnToWorkspaceDown;
                let (Some(to), true) = (self.workspaces.neighbour(mon, down), idx < self.workspaces.strip(mon).len()) else {
                    return Vec::new();
                };
                self.transplant(mon, idx, Landing { mon, ws: to, at: None }, true, at_ms)
            }
            Act::Verb(a) => self.act(a, at_ms),

            // **The cursor picks the monitor.** Scrolling is about a viewport, a
            // viewport belongs to a monitor, and nothing else honestly says which
            // monitor the user is looking at.
            //
            // ponytail: the offset is not clamped to the strip's extent - the strip is
            // infinite and scrolling into slack is legal (CONTEXT.md). A rubber band at
            // the ends goes in when someone actually misses it.
            Act::Scroll { at, by } => {
                let Some(mon) = pointer::monitor_at(&self.monitors, at) else {
                    return Vec::new();
                };
                let from = self.workspaces.offset(mon);
                self.workspaces.set_offset(mon, from + by);
                let out = self.relayout(at_ms);
                self.after_strikes(out, at_ms)
            }

            // **The vertical axis is workspaces**, as in niri, and the cursor picks the
            // monitor exactly as it does for the horizontal one. A continuous device
            // reports `steps: 0`; one event of intent is one step, or a touchpad would
            // fly through a monitor's whole list on one flick.
            Act::Workspace { up, steps } => {
                let Some(mon) = pointer::monitor_at(&self.monitors, self.pointer.aim()) else {
                    return Vec::new();
                };
                let mut out = Vec::new();
                for _ in 0..steps.max(1) {
                    out.extend(self.switch_workspace(mon, !up, at_ms));
                }
                out
            }

            // **The cursor picks the float or the column here, and focus answers only
            // when it named neither.** Width belongs to the column, whose whole handle
            // on screen is the body of its windows - so grabbing one is pointing at it,
            // exactly as grabbing a window's edge is everywhere else. The gesture moves
            // the *assigned* width starting from the *actual* one - the number on
            // screen, and the number the preset ladder resumes from (issue 17).
            Act::Width { at, by } => {
                let Some(g) = self.grab(at) else {
                    return Vec::new();
                };
                // A float has no column and no share of a viewport: the gesture moves its
                // own rectangle, one axis per act, exactly as it moves a column's width.
                if let Some(id) = g.float {
                    return self.resize_float(id, g, (by, 0.0), at_ms);
                }
                let Some(m) = self.monitor(g.mon).cloned() else {
                    return Vec::new();
                };
                let actual = self
                    .actual_widths(g.mon, &m)
                    .get(g.idx)
                    .copied()
                    .unwrap_or_default();
                // The edge in hand is the one that follows the cursor: grabbed on the
                // left half, the column widens when the hand goes left.
                let want = (actual + if g.left { -by } else { by }).max(1.0);
                let Some(col) = self.workspaces.strip_mut(g.mon).get_mut(g.idx) else {
                    return Vec::new();
                };
                col.width.set_custom(want);
                // A column's place on the strip is its left edge, so growing one moves
                // its right edge. Pulling the *left* edge means the opposite, and the
                // viewport is what says so: scroll by as much as the column grew and
                // the edge that is not in hand stands still.
                if g.left {
                    let from = self.workspaces.offset(g.mon);
                    self.workspaces.set_offset(g.mon, from + want - actual);
                }
                let out = self.relayout(at_ms);
                self.after_strikes(out, at_ms)
            }

            // The other axis of the same gesture, aimed at the same column by the same
            // anchor. A share is a fraction of the viewport's height and never a pixel
            // count, so it survives the workspace moving to a monitor of another
            // height.
            //
            // **The half of the window the press landed on names the seam in hand**, and
            // a seam dragged down grows whatever is above it. The topmost window has no
            // seam above it at all: a column starts at the top of the workspace, and
            // there is nothing up there to take the room from.
            //
            // ponytail: the window below the seam is left auto to absorb what the one
            // above took. One already carrying a share of its own does not give way, and
            // the column overflows instead - which is a legal state, just not the one
            // the hand asked for. Redistributing along the whole column is where that
            // goes the day it is felt.
            Act::Height { at, by } => {
                let Some(g) = self.grab(at) else {
                    return Vec::new();
                };
                if let Some(id) = g.float {
                    return self.resize_float(id, g, (0.0, by), at_ms);
                }
                let target = if g.top { g.win.checked_sub(1) } else { Some(g.win) };
                let Some(win) = target else {
                    return Vec::new();
                };
                let Some(id) = self.column_window_at(g.mon, g.idx, win) else {
                    return Vec::new();
                };
                let Some(m) = self.monitor(g.mon).cloned() else {
                    return Vec::new();
                };
                let area = self.area(&m);
                let Some(now) = self.window_height(g.mon, g.idx, win, area.h) else {
                    return Vec::new();
                };
                let share = (now + by).max(1.0) / area.h;
                self.set_window_height(id, AssignedHeight::Share(share), at_ms)
            }

            // **The drag latch's fourth closing condition**, wired here rather than
            // rebuilt: the hook cannot know which window is in hand, and the model
            // cannot know when the button came up. The event then goes through the one
            // door every drag end goes through, drop point and all.
            Act::ButtonUp { at } => {
                use crate::model::automaton::WindowState;
                let dragging: Vec<WindowId> = self
                    .managed
                    .keys()
                    .copied()
                    .filter(|id| self.automaton.state(*id) == Some(WindowState::Dragging))
                    .collect();
                let mut out = Vec::new();
                for id in dragging {
                    out.extend(self.handle(&DomainEvent::DragEnded {
                        id,
                        cause: DragEndCause::ButtonUp,
                        drop_point: at,
                        at_ms,
                    }));
                }
                out
            }
        }
    }

    /// What one window of a column is currently getting, height-wise: its share with
    /// its own floor taken into account. The number the vertical gesture moves from,
    /// for the same reason the horizontal one starts at the actual width.
    fn window_height(
        &self,
        mon: MonitorId,
        idx: usize,
        win: usize,
        viewport_h: f64,
    ) -> Option<f64> {
        let c = self.workspaces.strip(mon).get(idx)?;
        distribute(viewport_h, &self.height_inputs(c))
            .heights
            .get(win)
            .copied()
    }

    /// Reality's fact, observed anew and never remembered as a constraint: what the
    /// window landed at when it was asked for less. It is recorded only once the
    /// episode closed, because only then is the frame ours rather than the
    /// application's own idea of where it wants to be.
    fn record_floor(&mut self, id: WindowId, frame: Rect) {
        use crate::model::automaton::WindowState;
        if self.automaton.state(id) != Some(WindowState::Settled) {
            return;
        }
        let Some(Target::MoveAndSize(asked)) = self.assigned.get(&id).copied() else {
            return;
        };
        let Some(rec) = self.managed.get_mut(&id) else {
            return;
        };
        // Only a refusal is a floor. Landing at the asked size leaves no floor at all,
        // so a window whose minimum drops is discovered for free on the next episode.
        rec.floor_w = if frame.w > asked.w + 1.0 { frame.w } else { 0.0 };
        rec.floor_h = if frame.h > asked.h + 1.0 { frame.h } else { 0.0 };
    }

    /// A window that ran out of strikes is given up to the floating layer, which
    /// removes it from its column immediately (CONTEXT.md).
    ///
    /// **What this pass reads is [`Diagnostic::StruckOut`], and only
    /// [`Automaton::strike`] ever writes one** - reached from `Automaton::handle` on an
    /// observed frame, a minimize, a tick and a batch outcome, and from nowhere else.
    /// [`Layout::relayout`] cannot produce one: it speaks to the automaton through
    /// `assign_all` and `courier`, both of which emit a batch and nothing besides. So
    /// the pass belongs to the *event handling* a call site does, never to the relayout
    /// it ends with, and a site that struck nothing has nothing here to find.
    ///
    /// That is why five of the twenty-two relayout calls do not run it, each said again
    /// where it stands: `Topology`, `WindowVanished`, `Configured`,
    /// [`Layout::set_window_height`] and `Layout::overview_drop`. The sixth is the
    /// recursion at the end of this function.
    fn after_strikes(&mut self, intents: Vec<PlacementIntent>, at_ms: u64) -> Vec<PlacementIntent> {
        let struck: Vec<WindowId> = intents
            .iter()
            .filter_map(|i| match i {
                PlacementIntent::Diagnostic(Diagnostic::StruckOut { id, .. }) => Some(*id),
                _ => None,
            })
            .collect();
        if struck.is_empty() {
            return intents;
        }
        let mut out = intents;
        for id in struck {
            // Given up to the floating layer, which is a place on a workspace like any
            // other - not a limbo outside them, or a hidden workspace would leave it
            // behind on screen.
            self.float_window(id, None, (None, None));
        }
        // The sixth relayout without a strike pass, and the legitimate one: this *is*
        // the strike pass, and the strip closing over the freed slot is its own last
        // step. Wrapping it would recur forever.
        out.extend(self.relayout(at_ms));
        out
    }

    /// The rectangle a window is parked by: `laid`, no smaller than its frame really is. A
    /// parked window is given no size, so it can be wider than its column (left alone on a
    /// hidden workspace, back from a restart) and parked by the column stood half on screen.
    fn park_size(&self, id: WindowId, laid: Rect) -> Rect {
        let real = self.managed.get(&id).map_or(laid, |r| r.last_frame);
        Rect::new(laid.x, laid.y, laid.w.max(real.w), laid.h.max(real.h))
    }

    /// The actual width of every column on one monitor: the widest its windows landed
    /// at. This, never the assigned width, is what places the next column.
    fn actual_widths(&self, monitor: MonitorId, m: &MonitorDesc) -> Vec<f64> {
        self.column_widths(self.workspaces.strip(monitor), m)
    }

    /// The same, for a strip named directly - which is what overview needs, showing
    /// every workspace of a monitor and not only the one it is displaying.
    fn column_widths(&self, strip: &[Column], m: &MonitorDesc) -> Vec<f64> {
        self.column_plans(strip, m).iter().map(|p| p.actual).collect()
    }

    /// **Every column is collapsed when every one of its windows is minimized**, and
    /// this is the one place that is decided. The column keeps its slot on the strip -
    /// it is where the window comes back to when the taskbar gives it back - and gives
    /// up its width while it is gone, so the strip closes over the hole.
    fn collapsed(&self, c: &Column) -> bool {
        c.windows
            .iter()
            .all(|w| self.managed.get(w).is_none_or(|r| r.minimized))
    }

    /// The height arithmetic's inputs for one column, and the one copy of them.
    ///
    /// **A minimized window keeps its slot and takes none of the column's height**: a
    /// fixed share of nothing, so the windows still on the desktop split the whole of
    /// it. An auto of zero cannot say that - an auto takes a turn at the remainder,
    /// which is exactly the empty band the user is left staring at.
    fn height_inputs(&self, c: &Column) -> Vec<HeightInput> {
        c.windows
            .iter()
            .map(|w| match self.managed.get(w) {
                Some(r) if !r.minimized => HeightInput {
                    assigned: r.height,
                    floor: r.floor_h,
                },
                _ => HeightInput::share(0.0, 0.0),
            })
            .collect()
    }

    /// **The next column the user can actually see**, stepping over the collapsed ones.
    /// The whole horizontal axis reads this rather than `idx ± 1`: a collapsed column
    /// takes no room on the strip, so a step onto it is a step into a hole nobody can
    /// see, and the user has to press again to get out of it.
    ///
    /// `None` when there is none that way, which is the ordinary refusal at either end
    /// of the strip - and is also what a strip of nothing but collapsed columns says.
    fn step_column(&self, mon: MonitorId, from: usize, right: bool) -> Option<usize> {
        let strip = self.workspaces.strip(mon);
        let mut i = from;
        loop {
            i = if right { i + 1 } else { i.checked_sub(1)? };
            if !self.collapsed(strip.get(i)?) {
                return Some(i);
            }
        }
    }

    /// The same rule at the ends: the first or the last column that is on screen.
    fn end_column(&self, mon: MonitorId, last: bool) -> Option<usize> {
        let strip = self.workspaces.strip(mon);
        let live = |i: &usize| !self.collapsed(&strip[*i]);
        match last {
            true => (0..strip.len()).rev().find(live),
            false => (0..strip.len()).find(live),
        }
    }

    /// The width arithmetic of every column on one strip. The single funnel: the
    /// relayout lays the real strip out with this, and every gesture that measures the
    /// strip - the drop seam, the scroll, the width ladder, the overview picture -
    /// measures the same numbers.
    fn column_plans(&self, strip: &[Column], m: &MonitorDesc) -> Vec<WidthPlan> {
        let (area, gap) = (self.area(m), self.gap(m));
        strip
            .iter()
            .map(|c| {
                // A minimized window has no floor to honour: a floor is the width it
                // last landed at, and it is not on the desktop to land anywhere.
                let floors: Vec<f64> = c
                    .windows
                    .iter()
                    .map(|w| match self.managed.get(w) {
                        Some(r) if !r.minimized => r.floor_w,
                        _ => 0.0,
                    })
                    .collect();
                // A fullscreen column is as wide as its monitor in the strip's arithmetic;
                // the width it will go back to is left untouched on the column.
                let assigned = match (self.collapsed(c), c.fullscreen) {
                    (true, _) => 0.0,
                    (false, Some(_)) => m.bounds.w,
                    (false, None) => c.width.resolve(area.w, gap),
                };
                plan_column_widths(assigned, &floors)
            })
            .collect()
    }

    /// **The lone-column rule**, in the one place that sees every strip: a workspace
    /// holding exactly one column lends it the full width, and takes the loan back the
    /// moment a second column stands beside it.
    ///
    /// Run from [`Layout::relayout`], which is where every mutation funnels, so no verb
    /// that adds or drops a column - a birth, a death, expel, consume, a transplant, a
    /// drop out of the overview - has to remember the rule. It is idempotent and reads
    /// the flag on every pass, so switching the rule off hands every held width back on
    /// the next turn.
    ///
    /// **Every** workspace, not only the one on screen: a hidden workspace comes back
    /// looking as it was left, and "as it was left" includes this.
    fn width_when_alone(&mut self) {
        // **Not while a column is in hand**: the lift takes it off its strip for the drag only, and
        // the neighbour left alone must not swell to the full width under the user's aim.
        if self.lift().is_some_and(|l| l.lifted) {
            return;
        }
        let rule = self.full_width_when_alone;
        let managed = &self.managed;
        for ws in self.workspaces.all_mut() {
            let strip = &mut ws.strip;
            // By the count of columns **on screen**: a collapsed (minimized) neighbour
            // takes no room, so the one column the user sees is alone. A window coming
            // back off the taskbar is a neighbour arriving, and the loan ends then.
            let shown: Vec<bool> = strip
                .iter()
                .map(|c| !c.windows.iter().all(|w| managed.get(w).is_none_or(|r| r.minimized)))
                .collect();
            let alone = rule && shown.iter().filter(|s| **s).count() == 1;
            for (col, shown) in strip.iter_mut().zip(&shown) {
                if alone && *shown {
                    col.width.fill_alone();
                } else {
                    col.width.release_alone();
                }
            }
        }
        if !rule {
            return;
        }
        // **The lone column is placed as focus is followed**: the scroll that
        // showed it at its old width would push the full width half off the screen, and a
        // lone column narrowed by hand (or capped by its window) is centred under `always`
        // rather than pinned to the left edge.
        let mode = self.center_focused;
        for m in self.monitors.clone() {
            let (view, gap) = (self.area(&m).w, self.gap(&m));
            let placed: Vec<(usize, f64)> = self
                .workspaces
                .list(m.id)
                .iter()
                .enumerate()
                .filter_map(|(i, ws)| {
                    let widths = self.column_widths(&ws.strip, &m);
                    // A collapsed (minimized) column has no width and does not count.
                    let mut shown = widths.iter().enumerate().filter(|(_, w)| **w > 0.0);
                    let (idx, _) = shown.next()?;
                    if shown.next().is_some() {
                        return None;
                    }
                    // From the workspace's own offset: a lone column already wholly on screen
                    // (center-column put it there) stays, one cut off by the old scroll snaps in.
                    Some((i, follow_offset(mode, &positions(&widths, gap), &widths, idx, None, view, ws.offset)))
                })
                .collect();
            for (i, offset) in placed {
                self.workspaces.ensure(m.id, i).offset = offset;
            }
        }
    }

    /// The whole arithmetic, in one pass: widths, positions, heights, presence, and
    /// the one call per window that carries it. Only windows whose target actually
    /// changed are written - everything else would be an episode for nothing.
    fn relayout(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        // Newcomers open on the pass right after their adoption or not at all: one laid
        // later - its hidden workspace switched to, overview closed - is not opening.
        let opening = std::mem::take(&mut self.opening);
        // The way back is armed by focus reaching the newborn and dropped by focus
        // going anywhere else - every focus change passes through here.
        if let Some(r) = self.return_to.as_mut() {
            match self.focused {
                Some(f) if f == r.newborn => r.armed = true,
                Some(f) if f == r.prev && !r.armed => {}
                _ => self.return_to = None,
            }
        }
        // Fullscreen leaves a column with the window it names, however that window left
        // (expelled, moved, closed): the peers it parked come back.
        for strip in self.workspaces.all_strips_mut() {
            for c in strip.iter_mut() {
                if c.fullscreen.is_some_and(|f| !c.windows.contains(&f.window())) {
                    c.fullscreen = None;
                }
            }
        }
        // **A tabbed column never shows a minimized window while it holds one on the
        // desktop** (ADR 0014) - however it got there: minimized in place, adopted
        // minimized, a change of membership. The one exception is the tab a click asked
        // back, which is laid once, for its placement-restore, and never moved after.
        // Handed to the first window on the desktop, as the focus hand-off does.
        let (managed, restoring) = (&self.managed, &self.restoring);
        let shown = |w: &WindowId| managed.get(w).is_some_and(|r| !r.minimized);
        for strip in self.workspaces.all_strips_mut() {
            for c in strip.iter_mut().filter(|c| c.tabbed) {
                if c.windows.get(c.focus).is_some_and(|v| !shown(v) && !restoring.contains(v)) {
                    if let Some(f) = c.windows.iter().position(shown) {
                        c.focus = f;
                    }
                }
            }
        }
        // **Overview mutates the model and nothing else.** No target is computed, so no
        // target changes, so no episode opens and no curtain is raised: entering,
        // dragging for a minute and leaving unchanged costs exactly zero intents, and
        // whatever *did* change lands in the one relayout that closing performs.
        //
        // The workspace list is normalized only between gestures. A window lifted out
        // of a workspace empties it, and rearranging the list right then would move the
        // row the user is aiming at out from under the cursor (issue 19).
        if self.overview.open {
            if self.held().is_none() {
                self.workspaces.normalize(self.fully_observed);
                // The picture shows the widths the desktop will have when overview closes.
                self.width_when_alone();
            }
            return Vec::new();
        }
        // The ten-slots invariant, restored at the one place every mutation funnels
        // through. **Trimming the tail waits for the first full observation** (ticket 35),
        // not for the persistent strip to be emptied: the seats name workspaces by
        // index, and with a file written once a second the strip is now read on every
        // ordinary start, so "the file has been consumed" is no longer a moment - a
        // window adopted late would find the list already renumbered under it. The gate
        // that already means "the desktop has been seen whole" is the right one, and it
        // is the same gate the seating itself closes on (CONTEXT.md, *Seat*).
        //
        // Accepted cost, recorded in ticket 35: a minimized window adopted after the
        // gate loses its seat.
        self.workspaces.normalize(self.fully_observed);
        // **Sticky floats ride along** (CONTEXT.md, *Sticky*): pinned on top, or a rule
        // said so. Here because every change of which workspace a monitor shows - a
        // switch, a migration, overview closing - ends in this pass.
        let (floating, intake) = (&self.floating, &self.intake);
        self.workspaces.gather_sticky(|id| is_sticky(floating, intake, id));
        self.width_when_alone();

        let mut computed: Vec<(WindowId, Target)> = Vec::new();
        // Where the curtain's stand-ins travel: the **strip** rectangle, not the
        // target. A parked window's target is a point beyond the desktop edge, and a
        // stand-in flying to x=32000 is not what leaving the viewport looks like.
        let mut laid: Vec<(WindowId, MonitorId, Rect)> = Vec::new();
        // The hidden tabs of every shown workspace, at their column's rectangle: the curtain
        // tucks the ones that were on screen a pass ago under the visible tab.
        let mut tucked: Vec<(WindowId, MonitorId, Rect)> = Vec::new();
        // Windows of a workspace nobody is looking at. They have no rectangle on
        // screen, so they must not stand in for themselves in a raised curtain.
        let mut unseen: Vec<WindowId> = Vec::new();
        // The floating layer: stored geometry in, one target out. Kept apart from the
        // columns because the model is a **courier** for these, not their author.
        let mut floats: Vec<(WindowId, Target)> = Vec::new();
        // The floats on screen at their stored rectangles, for the curtain's workspace slide.
        let mut shown_floats: Vec<(WindowId, MonitorId, Rect)> = Vec::new();
        // **The focus ring's whole life table**, decided where the rectangles already
        // are. One rule - *we do not draw around what cannot be seen* - and every case
        // is that rule met: a window of an inactive workspace never reaches the branch
        // below, nor does a hidden tab, nor a column scrolled out of the viewport, nor a
        // float of a sunken layer. Overview and a thickness of zero are answered before
        // the loop, and a foreign foreground is answered by not being here at all: the
        // ring follows the *model's* focus, which is where the next NiriWin key goes.
        let mut ring: Option<(MonitorId, WindowId, Rect)> = None;
        // Every window laid out this pass, and whether it covers its monitor's work area.
        let mut placed: Vec<(WindowId, bool)> = Vec::new();
        // **The tab strip's whole life table is the one above**, which is why it is
        // decided on the same lines and not on a table of its own. It belongs to the column
        // (ADR 0017), so every stacked tabbed column gets one, focused or not.
        let mut strip_hints: Vec<(MonitorId, OverlayHint)> = Vec::new();
        let mut cuts: Vec<(MonitorId, OverlayHint)> = Vec::new();

        for m in &self.monitors {
            // **The margin, entering the whole pass in one place.** Everything below
            // this line - the width fractions, the height shares, the peeking edge,
            // parking, the drop seam - reads the layout area and grows no margin term
            // of its own.
            let area = self.area(m);
            let active = self.workspaces.active_index(m.id);
            let standing = self.overview_standing(m);
            let offsets: Vec<f64> = self.workspaces.list(m.id).iter().map(|s| s.offset).collect();
            // **Every** workspace of the monitor, not only the one on screen: a hidden
            // workspace is dead-parked, and dead parking is placement like any other.
            for (ws, space) in self.workspaces.list(m.id).iter().enumerate() {
                let shown = ws == active;
                let strip = &space.strip;
                for (id, rect) in &space.floats {
                    if self.managed.get(id).is_none_or(|r| r.minimized) {
                        continue;
                    }
                    floats.push((
                        *id,
                        if shown {
                            Target::MoveAndSize(*rect)
                        } else {
                            let (x, y) = park_point(self.desktop, m.bounds, self.park_size(*id, *rect));
                            Target::MoveOnly { x, y }
                        },
                    ));
                    placed.push((*id, rect.contains(&m.work_area)));
                    if shown {
                        shown_floats.push((*id, m.id, *rect));
                    } else {
                        unseen.push(*id);
                    }
                    // A float of a **sunken** layer sits under the strip's windows, so
                    // there is nothing on screen to draw around. This is the one case
                    // the geometry alone cannot see - the rectangle is perfectly
                    // visible, and the window is not.
                    if shown && Some(*id) == self.focused && !self.floating.is_sunken(m.id) {
                        ring = self.ring_at(*id, *rect, m.work_area, m.id);
                    }
                }
                let (left, right) = (
                    seam_veil::across(&self.monitors, m, false),
                    seam_veil::across(&self.monitors, m, true),
                );
                let seams = [left.is_some(), right.is_some()];
                let differs = |o: Option<&MonitorDesc>| o.is_some_and(|o| o.scale != m.scale);
                let (left_differs, right_differs) = (differs(left), differs(right));
                let plans = self.column_plans(strip, m);
                // **The one projection, at zoom 1**: this workspace shown, at its own scroll.
                // Where a window stands is read off its tile; what is asked of reality
                // (the request against the actual width, parking, the clip) stays below.
                let camera = overview::Camera {
                    zoom: 1.0,
                    shown: ws,
                    shift: 0.0,
                    offsets: offsets.clone(),
                    pan: None,
                    selected: None,
                };
                // No row when the canvas has no height (a monitor in mid-topology-change):
                // then the strip's own arithmetic places the windows, as it always did.
                let row = standing.row(&camera, ws);
                let widths: Vec<f64> = plans.iter().map(|p| p.actual).collect();
                let xs = positions(&widths, self.gap(m));

                for (i, c) in strip.iter().enumerate() {
                    // **The strip's band comes out of the tabbed column and out of
                    // nothing else**: an untabbed column is laid out in the whole area,
                    // and only the one that has a strip standing over it gives up the
                    // height for it. A tabbed column of one has no strip standing over
                    // it either ([`tabbed::stacked`]), so it pays nothing.
                    let carea = self.column_area(m, area, tabbed::stacked(c));
                    let cell = row.as_ref().map(|r| &r.columns[i]);
                    let col = match cell {
                        Some(cell) => Rect::new(cell.rect.x, carea.y, cell.rect.w, carea.h),
                        None => column_rect(xs[i], widths[i], space.offset, carea),
                    };
                    let plan = tabbed::plan(c, &self.height_inputs(c), carea.h);
                    let v_offset = column::offset(&plan, c.focus, carea.h);
                    // At an internal monitor seam a column keeps its whole rectangle and
                    // is **cut** by a hint (`OverlayHint::SeamCut`); the shell veils the
                    // part past the seam. Parking it whole left a column-shaped hole.
                    // Between monitors of different scale Windows would rescale a
                    // window lying mostly past the seam, so there the older resize-clip
                    // stays (owner's decision, seam-edge spec), judged by the scale of
                    // the neighbour across the edge that is crossed.
                    for (j, id) in c.windows.iter().enumerate() {
                        // A minimized window keeps its slot and is not placed: reality
                        // authored the state, and the model does not fight a window
                        // that is not on the desktop to fight over.
                        if self.managed.get(id).is_none_or(|r| r.minimized) && !self.pending_restore.contains(id) {
                            continue;
                        }
                        // Presence reason 3, decided in one place.
                        // A fullscreen column shows only the window it names.
                        let hidden_tab = match c.fullscreen {
                            Some(Fullscreen::App(w)) => w != *id,
                            Some(Fullscreen::Verb(_)) => j != c.focus,
                            None => tabbed::hidden(c, j),
                        };
                        // Always the assigned width - the observed one never enters a
                        // request. Only the single equalizing pass asks for the actual.
                        let w = if plans[i].equalize.contains(&j) {
                            plans[i].actual
                        } else {
                            plans[i].request
                        };
                        // A tabbed column draws only its visible tab, which stands where
                        // every hidden tab of it is laid (`tabbed::plan`): the first tile.
                        let rect = match cell {
                            Some(cell) => {
                                // `.or(first)`: a hidden tab has no tile of its own.
                                let Some(tile) = cell.tiles.iter().find(|t| t.id == *id).or(cell.tiles.first()) else {
                                    continue;
                                };
                                // Asked for its share, laid out at what it landed on: the same
                                // pair as the widths one axis over - the tile's height is the
                                // request, and the width is the one chosen above.
                                Rect::new(tile.rect.x, tile.rect.y, w, tile.rect.h)
                            }
                            None => window_rect(Rect::new(col.x, col.y, w, col.h), plan.top_of(j), plan.requests[j], v_offset),
                        };
                        // A fullscreen column is its monitor's bounds - no margin, gap, bar
                        // band or tab strip - carried by the scroll like any column: its
                        // strip rectangle is as wide as the monitor, so it lies flush on the
                        // bounds exactly when the viewport is flush on it.
                        let rect = match c.fullscreen {
                            Some(_) => Rect::new(col.x - (area.x - m.bounds.x), m.bounds.y, m.bounds.w, m.bounds.h),
                            None => rect,
                        };
                        // The seam, cut. Only the horizontal edges: a column spans the
                        // area's height by construction, so what hangs over a seam is
                        // always the part of it past the monitor's left or right edge,
                        // and clipping the other axis would take a bite out of an
                        // over-tall column instead.
                        let whole = rect;
                        let mixed_dpi = (left_differs && rect.x < m.bounds.x)
                            || (right_differs && rect.right() > m.bounds.right());
                        let rect = if mixed_dpi {
                            Rect::from_edges(rect.x.max(area.x), rect.y, rect.right().min(area.right()), rect.bottom())
                        } else {
                            rect
                        };
                        // Reason 2 first: a workspace nobody is looking at says nothing
                        // through its rectangles, and its windows park dead - always,
                        // there being nowhere to show a live-parking sliver. A column
                        // clipped to nothing at all is reason 1 by the same predicate:
                        // an empty rectangle intersects nothing.
                        let p = presence(&PresenceInput {
                            rect,
                            // The layout area, so a column that has slid wholly into
                            // the margin band parks - without a sliver, by the same
                            // predicate, on a rectangle one inset smaller.
                            viewport: area,
                            workspace_shown: shown,
                            hidden_tab,
                        });
                        // A column wholly past the seam clips to a negative width; parking
                        // reads the size, so it parks by the whole one.
                        let park_by = if p == Presence::Present { rect } else { self.park_size(*id, whole) };
                        computed.push((*id, target_for(p, park_by, self.desktop, m.bounds)));
                        // What the user sees of it: the whole rectangle, trimmed to
                        // its own monitor where it crosses an internal seam.
                        let mut visible = rect;
                        if p == Presence::Present && !mixed_dpi {
                            visible = seam_veil::visible(rect, m.bounds, seams);
                        }
                        placed.push((*id, visible.contains(&m.work_area)));
                        // A non-visible tab has no rectangle on screen either, so it
                        // must not stand in for itself in a raised curtain - the same
                        // answer, and for the same reason, as a hidden workspace's.
                        if shown && hidden_tab {
                            tucked.push((*id, m.id, rect));
                        }
                        if shown && !hidden_tab {
                            laid.push((*id, m.id, rect));
                            if p == Presence::Present && !mixed_dpi {
                                // Nothing past a seam (a peeking edge, a vertical overhang): no cut.
                                if (seams[0] && rect.x < m.bounds.x) || (seams[1] && rect.right() > m.bounds.right()) {
                                    cuts.push((
                                        m.id,
                                        OverlayHint::SeamCut { id: *id, whole: rect, visible, seams },
                                    ));
                                }
                            }
                            // Focus may still name a tab that a join just hid (a rule
                            // stacking an arrival onto it): the visible tab stands in.
                            let focus_here = Some(*id) == self.focused
                                || self
                                    .focused
                                    .and_then(|f| c.windows.iter().position(|w| *w == f))
                                    .is_some_and(|k| tabbed::hidden(c, k));
                            if p == Presence::Present && c.fullscreen.is_none() {
                                // No ring and no tab strip is drawn over a fullscreen column,
                                // however far it is scrolled. Every present tabbed column
                                // shows its strip; only the focused one carries the ring.
                                if focus_here {
                                    ring = self.ring_at(*id, visible, m.work_area, m.id);
                                }
                                strip_hints.extend(self.strip_at(m, c, col, visible, focus_here));
                            }
                        } else {
                            unseen.push(*id);
                        }
                    }
                }
            }
        }

        for id in unseen {
            self.curtains.unsee(id);
        }
        self.ring = ring;
        self.strips = strip_hints;
        self.cuts = cuts;

        // The courier's own diff. A float whose workspace is shown is targeted at the
        // rectangle we wrote down, which is the rectangle it is already at, so nothing
        // is written and the user keeps authoring its geometry.
        let mut restores = Vec::new();
        let mut couriered = Vec::new();
        let mut flown = BTreeMap::new();
        for (id, target) in floats {
            if self.assigned.get(&id) == Some(&target) {
                continue;
            }
            self.assigned.insert(id, target);
            self.seeded_floats.remove(&id);
            if let Target::MoveAndSize(r) = target {
                flown.insert(id, r);
                // A plain move does not bring a minimized float back.
                if self.pending_restore.contains(&id) {
                    restores.push(PlacementIntent::PlacementRestore { id, rect: r });
                }
            }
            couriered.push((id, target));
        }
        let courier = self.automaton.courier(couriered);

        let mut rechecks = Vec::new();
        let mut changed = Vec::new();
        for (id, target) in computed {
            if self.assigned.get(&id) == Some(&target) {
                continue;
            }
            self.assigned.insert(id, target);
            if self.pending_restore.contains(&id) {
                if let Target::MoveAndSize(rect) = target {
                    restores.push(PlacementIntent::PlacementRestore { id, rect });
                    rechecks.push(PlacementIntent::VerifyFrame { id });
                }
            }
            changed.push((id, target));
        }
        self.pending_restore.clear();

        // The curtain, decided in `model::curtain` and only reported here. It must be
        // asked even when nothing changed: it is what remembers where every stand-in
        // starts from next time.
        use crate::model::automaton::WindowState;
        let moving: BTreeSet<WindowId> = changed.iter().map(|(id, _)| *id).collect();
        // The window the user is holding travels real and is never a participant.
        let dragged: BTreeSet<WindowId> = laid
            .iter()
            .map(|(id, _, _)| *id)
            .filter(|id| self.automaton.state(*id) == Some(WindowState::Dragging))
            // A float landing from a drop lands where its picture was: it never flies there.
            .chain(self.refloat.map(|(r, _)| r))
            .collect();
        // The ring's **second publisher**: while the curtain is up the render thread
        // interpolates it from this participant's stand-in, so it travels in the same
        // frame as the thumbnail instead of jumping at the end.
        let ringed = ring.map(|(_, _, _)| ()).and(self.focused);
        // The movement's kind, spent here (ticket 36). Cleared on the next line and not
        // at the end of the verb that set it: every path out of a verb goes through this
        // one call, and a motive left standing would flavour the next scroll.
        let motion = std::mem::take(&mut self.motion);
        let switched = self.switched.take().filter(|_| matches!(motion, Motion::Workspace { .. }));
        let mut curtain = self
            .curtains
            .plan(&laid, &tucked, &moving, &dragged, ringed, motion, switched, &opening, &flown, &shown_floats, at_ms);

        // Where each monitor's floating layer sits in the stack. Z-order is invisible to
        // the differ above - no event ever reports it - so the layer keeps a memo of its
        // own and speaks only when its membership or its raised/sunken state moved.
        let mut stacking = Vec::new();
        for mon in self.workspaces.monitor_ids() {
            let floats = self.floats_on(mon);
            stacking.extend(self.floating.plan(mon, floats, false));
        }

        // The overlay family, spoken for by one publisher and only when it moved. This
        // pass may well have placed nothing at all - focus travelled, a layer sank -
        // and the ring still has to follow, so the decorations are asked for before the
        // "nothing changed" door below and not after it.
        let mut decorations = self.decorations();
        decorations.extend(self.corner_shapes());
        // The bar, asked for beside them and by the same argument: it too is republished
        // by passes that placed nothing - a workspace switch moves no window on a monitor
        // whose workspaces are all empty, and the pill still has to follow.
        let bars = self.bar_snapshot();
        decorations.extend(self.opacities(placed));
        // The stand-ins wear what the real windows were told, so nothing flashes opaque in flight.
        for intent in &mut curtain {
            if let PlacementIntent::RaiseCurtain { participants, .. } = intent {
                for p in participants {
                    p.opacity = self.opacity_told.get(&p.id).copied().unwrap_or(100);
                }
            }
        }

        if changed.is_empty() && courier.is_empty() {
            // `curtain` is usually empty on this branch - `moving` *is* `changed` - but
            // not by construction: a strip rectangle can move with no target behind it
            // (two full-width columns swapping places), and that episode is raised here
            // and nowhere else. A door that silently eats an episode is how a return
            // flight goes missing on the one pass that changed nothing.
            let mut out = curtain;
            out.extend(stacking);
            out.extend(decorations);
            out.extend(bars);
            return out;
        }
        let mut out = restores;
        // The floating layer parks before the incoming workspace lands, for the same
        // reason a batch parks before it enters: two workspaces briefly on screen
        // together is exactly what the ordering rule exists to prevent.
        out.extend(courier);
        out.extend(curtain);
        out.extend(self.automaton.assign_all(changed, at_ms));
        out.extend(rechecks);
        // Last: the windows are where they belong before anything is said about which
        // of them is on top of which, or about what is drawn around them.
        out.extend(stacking);
        out.extend(decorations);
        out.extend(bars);
        out
    }

    /// The ring around one rectangle, if there is a ring to draw around it.
    ///
    /// **A window covering the whole work area gets none**, stated geometrically so
    /// that no notion of "fullscreen" has to be invented: the ring lives outside the
    /// frame bounds, and outside a rectangle that fills the *work area* there is
    /// nothing left to live in. The layout area was the older reader here and was
    /// wrong by one margin: a full-width column fills the layout area exactly and the
    /// margin band around it is precisely where the ring lives, so the widest column
    /// on the strip was the one column drawn without a focus ring. A thickness of zero
    /// is the same answer said the other way - a ring nobody can see and a ring that
    /// does not exist are the same picture.
    fn ring_at(
        &self,
        id: WindowId,
        rect: Rect,
        work: Rect,
        monitor: MonitorId,
    ) -> Option<(MonitorId, WindowId, Rect)> {
        (self.ring_px > 0.0 && !rect.contains(&work)).then_some((monitor, id, rect))
    }

    /// The tab strip above one column, if there is a strip to draw above it.
    ///
    /// **The ring's life table, word for word, and not a second one written out.** This
    /// is called from exactly the line [`Layout::ring_at`] is called from, so every
    /// extinguishing rule is inherited rather than restated: overview, an inactive
    /// workspace, a sunken layer, a column scrolled out of the viewport, a hidden tab
    /// and a foreign foreground are all already answered by the time control reaches
    /// here.
    ///
    /// Two rules are its own. The column is a **stack** - tabbed, and holding more than
    /// the one window a strip would have nothing to switch between ([`tabbed::stacked`])
    /// - which is what the strip is a picture of; and a height of zero draws nothing,
    /// which is the ring's thickness of zero one axis over.
    ///
    /// The rectangle sits in the band **the column itself gave up** for it
    /// ([`Layout::column_area`]): its bottom is the column's top edge, so the strip
    /// stands on the column it belongs to and takes nothing from anybody else's.
    /// "A column covering the whole layout area" is no longer a case either - a tabbed
    /// column never covers it, having handed this band back.
    fn strip_at(
        &self,
        m: &MonitorDesc,
        c: &Column,
        col: Rect,
        visible: Rect,
        focused: bool,
    ) -> Option<(MonitorId, OverlayHint)> {
        // The **same** band [`Layout::column_area`] took out of this column, ceiling and
        // all - a height of zero is how the strip is turned off, and a ceiling that ate
        // the whole band turns it off the same way.
        let band = self.strip_band(m);
        (band > 0.0 && tabbed::stacked(c)).then(|| {
            (
                m.id,
                OverlayHint::TabStrip {
                    // Cut at the seams as the ring is (`visible`): a peeking column's strip does
                    // not hang over the neighbouring monitor.
                    rect: Rect::new(visible.x, col.y - band, visible.w, band),
                    tabs: c.windows.clone(),
                    active: c.focus,
                    focused,
                    column: c.windows[0],
                    minimized: c.windows.iter().map(|w| self.managed.get(w).is_some_and(|r| r.minimized)).collect(),
                },
            )
        })
    }

    /// **A click on a tab**, in screen coordinates, resolved against the strip the model
    /// itself published - so the tab the user pointed at and the tab that gets the focus
    /// come out of one rectangle and can never disagree.
    ///
    /// **No new verb.** The visible tab *is* the column's focused window (ticket 30), so
    /// this is the move `focus-window-up`/`down` already makes, addressed by name
    /// rather than by direction. A second verb would mean a second focus to keep in
    /// agreement with the first.
    ///
    /// A resolver over [`Layout::land`] and nothing more: the strip is a pointing surface
    /// like the overview overlay and the bar, so it says the same three names they do.
    /// Making a hidden tab the column's visible one is the landing's own work.
    fn tab_click(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        let Some((mon, rect, tabs)) = self.strip_under(at) else {
            return Vec::new();
        };
        let n = tabs.len();
        if n == 0 {
            return Vec::new();
        }
        // Equal slots across the strip, resolved by the **same** function the icons are
        // drawn in (ticket 3): one division, so the tab under the finger and the tab
        // that takes the focus cannot part company at a boundary.
        let id = tabs[tabbed::slot_at(rect.w, n, at.0 - rect.x)];
        // **A dimmed tab is a request to reality** (ADR 0014): the one call that can
        // unpark a minimized window, at the rectangle the landing's pass gives the
        // visible tab. The tab stays dimmed until reality reports the restore.
        // shortcut: a restore Windows ignores leaves the tab visible-but-empty until
        // the user steps away; upgrade with a timeout if that is ever seen.
        if self.managed.get(&id).is_some_and(|r| r.minimized) {
            self.restoring.insert(id);
            self.force_restore(id);
        }
        self.land(mon, self.workspaces.active_index(mon), Some(id), at_ms)
    }

    /// The published strip whose rectangle holds the point; a point in none is nothing.
    fn strip_under(&self, at: (f64, f64)) -> Option<(MonitorId, Rect, &[WindowId])> {
        self.strips.iter().find_map(|(mon, h)| match h {
            OverlayHint::TabStrip { rect, tabs, .. } if rect.holds(at) => Some((*mon, *rect, tabs.as_slice())),
            _ => None,
        })
    }

    /// The column a strip press began on (found by its first window, the column's identity
    /// the hint carries), else the focused one: a drag or drop that left the rectangle still
    /// belongs to it.
    fn pressed_column(&self, g: Option<Gesture>) -> Option<(MonitorId, usize)> {
        let Some((mon, first)) = g.and_then(|g| g.strip) else {
            return self.focus_position();
        };
        let col = self.workspaces.strip(mon).iter().position(|c| c.windows.first() == Some(&first))?;
        Some((mon, col))
    }

    /// The seam's owner when the gesture belongs to no single window - a column dragged
    /// by its tab strip. A null handle is never a top-level window, so no observation
    /// can ever name it, which is exactly the property wanted here.
    const COLUMN_GESTURE: WindowId = WindowId(0);

    /// **The strip is the column's handle**: a drag on it, past the threshold the shell
    /// keeps, asks where the column would land right now. The column itself does not
    /// move - what moves is the insertion seam, which is the same one a native title-bar
    /// drag draws and is resolved by the same rule the drop below lands by.
    ///
    /// The seam is filed under [`Self::COLUMN_GESTURE`] rather than under a window,
    /// because this gesture is the *column's* and not any one window's: [`Self::drag_hint`]
    /// takes down the seam of the window it is observing, and the rescan that observes
    /// the dragged column's own windows would otherwise blank a seam the hand is still
    /// holding.
    fn strip_drag(&mut self, at: (f64, f64)) -> Vec<PlacementIntent> {
        let Some((mon, hint, _)) = self.drop_seam(at) else {
            return Vec::new();
        };
        self.seam = Some((Self::COLUMN_GESTURE, mon, hint));
        self.decorations()
    }

    /// **The drop.** The column leaves its place and lands in the seam that was showing,
    /// on whatever monitor the release happened over - which is the whole of the
    /// cross-monitor case: [`Self::transplant`] already activates the workspace it lands
    /// on, pulls focus after it and dissolves the height shares. Nothing here is a
    /// special case, so the movement is animated by the ordinary pass.
    fn strip_drop(&mut self, at: (f64, f64), at_ms: u64, pressed: Option<Gesture>) -> Vec<PlacementIntent> {
        // The seam dies with the gesture that needed it, before the pass that publishes
        // what is left - the same order `DragEnded` observes.
        self.seam = None;
        let Some((to_mon, _, idx)) = self.drop_seam(at) else {
            return self.decorations();
        };
        let Some((from, col)) = self.pressed_column(pressed) else {
            return self.decorations();
        };
        let to = Landing {
            mon: to_mon,
            ws: self.workspaces.active_index(to_mon),
            at: Some(idx),
        };
        self.transplant(from, col, to, true, at_ms)
    }

    /// The seam under a point, in one computation: which monitor it is on, where the
    /// mark is drawn and which index a drop would insert at. One function, so the seam
    /// the user is looking at and the place the column lands can never disagree - the
    /// same argument `reinsert_at` and [`Self::drag_hint`] stand on, said once for both
    /// halves of a gesture instead of twice.
    fn drop_seam(&self, at: (f64, f64)) -> Option<(MonitorId, OverlayHint, usize)> {
        let mon = pointer::monitor_at(&self.monitors, at)?;
        let m = self.monitor(mon)?;
        let widths = self.actual_widths(mon, m);
        let xs = positions(&widths, self.gap(m));
        let offset = self.workspaces.offset(mon);
        let work_x = self.area(m).x;
        let idx = pointer::seam_index(&widths, &xs, pointer::strip_x(at.0, work_x, offset));
        // The column in hand lands at its own width.
        let w = self.focus_position().and_then(|(_, c)| widths.get(c).copied()).unwrap_or_default();
        let lane = self.column_area(m, self.area(m), false);
        let hint = curtain::seam_hint(&widths, &xs, offset, work_x, at.0, self.gap(m), self.device(m, SEAM_BAR), (lane.y, w, lane.h));
        Some((mon, hint, idx))
    }

    /// **What the resize gesture has hold of**: the float or the column under the point
    /// the button went down on, and the half of it the press landed on - the focused
    /// column when that point named neither, because a press in a gap, in a margin, or
    /// past the end of the strip still has to do something.
    ///
    /// **The layer is asked first** ([`Self::float_under`]), because it is above the
    /// strip: a press that lands on a float is aimed at that window, not at the column
    /// it happens to be covering.
    ///
    /// Read once per gesture and then remembered: the edge being pulled runs away under
    /// the hand, and a shrinking column slides out from under the press point
    /// altogether, so a target read afresh every frame would hand the rest of the drag
    /// to whoever slid in underneath. The memo is dropped on every right button event
    /// ([`Self::pointer`]).
    ///
    /// Built out of the same three lines `drop_seam` is, and deliberately not out of
    /// `drop_seam` itself: a drop asks which *seam* it is nearest and always answers,
    /// a grab asks which *column* it is on and may answer nothing.
    fn grab(&mut self, at: (f64, f64)) -> Option<Grab> {
        if let Some(g) = self.grab {
            return Some(g);
        }
        // **The floating layer is hit first, because it is on top.** A press on a float is
        // a press on that window and nothing else; the column underneath is not what the
        // eye was pointing at. The monitor comes out of the *float*, not out of the press
        // point - they are the same one in the ordinary case and are not when a hand has
        // carried the float elsewhere ([`Self::float_under`]).
        let floating = self.float_under(at).map(|(mon, id, r)| Grab {
            mon,
            idx: 0,
            left: at.0 < r.x + r.w / 2.0,
            win: 0,
            top: at.1 < r.y + r.h / 2.0,
            float: Some(id),
        });
        let hit = floating.or_else(|| {
            let mon = pointer::monitor_at(&self.monitors, at)?;
            let m = self.monitor(mon)?;
            let widths = self.actual_widths(mon, m);
            let xs = positions(&widths, self.gap(m));
            let area = self.area(m);
            let strip_x = pointer::strip_x(at.0, area.x, self.workspaces.offset(mon));
            let idx = pointer::column_at(&widths, &xs, strip_x)?;
            let (win, top) = self.window_under(mon, idx, m, area, at.1);
            Some(Grab {
                mon,
                idx,
                left: strip_x < xs[idx] + widths[idx] / 2.0,
                win,
                top,
                float: None,
            })
        });
        // A press that named no column falls back to focus, and to the plain edges: a
        // gesture aimed at nothing landed on no half of anything.
        let g = hit.or_else(|| {
            let (mon, idx) = self.focus_position()?;
            let win = self.workspaces.strip(mon).get(idx).map_or(0, |c| c.focus);
            Some(Grab {
                mon,
                idx,
                left: false,
                win,
                top: false,
                float: None,
            })
        })?;
        self.grab = Some(g);
        Some(g)
    }

    /// **The float under a point**, with its rectangle - the other half of the strip's
    /// own hit test ([`pointer::column_at`]), asked first because the layer is above the
    /// strip - and with the monitor the float's **workspace** is on, which is what its
    /// geometry has to be read and written through.
    ///
    /// **Every monitor's shown workspace is asked, not the press point's.** A float's
    /// rectangle is a virtual-desktop one and nothing reseats a float between monitors -
    /// `rec.monitor` is fixed at adoption and moves only when a monitor goes away
    /// ([`crate::model::resync`]) - so a float a hand has carried to the next screen, or
    /// one lying across the seam, belongs to one monitor's workspace while being looked at
    /// on another. Asking only the press monitor dropped the gesture through to the focus
    /// fallback, which then resized a column on a screen the cursor was not even on.
    ///
    /// A **sunken** float answers nothing: it sits under its own monitor's columns, so
    /// there is nothing of it on screen to point at. That is the same rule that keeps the
    /// focus ring off a sunken float, and the one case geometry alone cannot see - the
    /// rectangle is perfectly visible and the window is not.
    ///
    /// **A pinned float was never sunk**, so it is never hidden either: sinking it would
    /// strip the very bit the user set, which is why such a window is in no stacking list
    /// at all ([`crate::model::floating`]). It stays on top of everything and it stays
    /// pointable - and that is why the sunken test is asked per float rather than per
    /// layer.
    ///
    /// ponytail: overlapping floats are ordered by the only thing the model can honestly
    /// see - the focused one first, then by monitor and id - because the layer's own MRU
    /// is Windows' and no event reports it. Ordering by a live `GetWindow`/`GW_HWNDNEXT`
    /// read is the upgrade, it is a shell read, and it goes in beside the one
    /// `Floating::plan` already wants it for.
    fn float_under(&self, at: (f64, f64)) -> Option<(MonitorId, WindowId, Rect)> {
        let mut under: Vec<(MonitorId, WindowId, Rect)> = Vec::new();
        for mon in self.workspaces.monitor_ids() {
            let sunken = self.floating.is_sunken(mon);
            let Some(space) = self.workspaces.active_workspace(mon) else {
                continue;
            };
            for (id, r) in &space.floats {
                let shows = !sunken || self.floating.is_pinned(*id);
                let alive = self.managed.get(id).is_some_and(|w| !w.minimized);
                if shows && alive && r.holds(at) {
                    under.push((mon, *id, *r));
                }
            }
        }
        let focused = self.floating.focused_float();
        under
            .iter()
            .find(|(_, id, _)| Some(*id) == focused)
            .or(under.first())
            .copied()
    }

    /// **A float resized by the hand** - the one thing that moves a float's rectangle
    /// without reality having moved it first. The courier writes the new rectangle out on
    /// the next pass, and a rule that named one falls silent for good: a hand on the
    /// frame is somebody else authoring it ([`Layout::reseed`]).
    ///
    /// The edge that is *not* in hand stands still, which is the whole of what the
    /// quadrant of the press means - and is why the origin moves by as much as the extent
    /// changed rather than by the cursor's delta: at the floor the cursor keeps going and
    /// the edge does not.
    fn resize_float(
        &mut self,
        id: WindowId,
        g: Grab,
        (dx, dy): (f64, f64),
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        // Read from the workspace the monitor is **showing**, which is the same one
        // `float_under` found it in. A workspace switched mid-gesture therefore ends it
        // rather than writing through: what the stored rectangle of a parked float means
        // is its parking spot, and authoring that would lose the geometry being couriered
        // ([`crate::model::workspace::Workspaces::note_float`]).
        let Some(mut r) = self
            .workspaces
            .active_workspace(g.mon)
            .and_then(|s| s.floats.get(&id))
            .copied()
        else {
            return Vec::new();
        };
        // One axis, said once. At the floor the cursor keeps going and the edge does not,
        // which is why the origin moves by the change in extent rather than by the delta.
        let axis = |origin: f64, extent: f64, near: bool, by: f64| {
            let want = (if near { extent - by } else { extent + by }).max(1.0);
            (if near { origin + extent - want } else { origin }, want)
        };
        (r.x, r.w) = axis(r.x, r.w, g.left, dx);
        (r.y, r.h) = axis(r.y, r.h, g.top, dy);
        self.workspaces.note_float(id, r);
        let out = self.relayout(at_ms);
        self.after_strikes(out, at_ms)
    }

    /// The managed window drawn at a point: the floating layer first, then the strip.
    /// Unlike [`Self::grab`] it remembers nothing.
    fn window_at(&self, at: (f64, f64)) -> Option<WindowId> {
        if let Some((_, id, _)) = self.float_under(at) {
            return Some(id);
        }
        let mon = pointer::monitor_at(&self.monitors, at)?;
        let m = self.monitor(mon)?;
        let widths = self.actual_widths(mon, m);
        let xs = positions(&widths, self.gap(m));
        let area = self.area(m);
        let strip_x = pointer::strip_x(at.0, area.x, self.workspaces.offset(mon));
        let idx = pointer::column_at(&widths, &xs, strip_x)?;
        let (win, _) = self.window_under(mon, idx, m, area, at.1);
        self.workspaces.strip(mon).get(idx)?.windows.get(win).copied()
    }

    /// **Which window of a column the press landed on, and on which half of it** - laid
    /// out exactly as the paint pass lays it out, because the answer has to be the one
    /// the eye gave. A tabbed column's tabs lie on top of one another, so the window
    /// under any press in it is the visible one.
    fn window_under(
        &self,
        mon: MonitorId,
        idx: usize,
        m: &MonitorDesc,
        area: Rect,
        y: f64,
    ) -> (usize, bool) {
        let Some(c) = self.workspaces.strip(mon).get(idx) else {
            return (0, false);
        };
        if c.tabbed {
            return (c.focus, false);
        }
        let carea = self.column_area(m, area, c.tabbed);
        let plan = tabbed::plan(c, &self.height_inputs(c), carea.h);
        let mut edge = carea.y - column::offset(&plan, c.focus, carea.h);
        let last = plan.heights.len().saturating_sub(1);
        for (i, h) in plan.heights.iter().enumerate() {
            if y < edge + h || i == last {
                return (i, y < edge + h / 2.0);
            }
            edge += h;
        }
        (0, false)
    }

    /// A window's effective corner shape: its rule's, else `[window] corners`.
    fn corners_of(&self, id: WindowId) -> CornerShape {
        self.rule_corners.get(&id).copied().unwrap_or(self.corners)
    }

    /// **Corner shapes, told once per change** to every managed window.
    fn corner_shapes(&mut self) -> Vec<PlacementIntent> {
        self.rule_corners.retain(|id, _| self.managed.contains_key(id));
        self.rule_float_size.retain(|id, _| self.managed.contains_key(id));
        self.corners_told.retain(|id, _| self.managed.contains_key(id));
        let mut ids: Vec<WindowId> = self.managed.keys().copied().collect();
        ids.sort_unstable();
        let mut out = Vec::new();
        for id in ids {
            let shape = self.corners_of(id);
            if self.corners_told.insert(id, shape) != Some(shape) {
                out.push(PlacementIntent::Corners { id, shape });
            }
        }
        out
    }

    /// **Window opacity, told once per change.** `placed` is every window this pass laid out,
    /// with whether it covers its whole monitor's work area (the focus ring's test): that one is
    /// always 100, else the global for the model's focus. A window not laid out (minimized)
    /// keeps what it was told, and a window back from a park is simply laid out again.
    fn opacities(&mut self, placed: Vec<(WindowId, bool)>) -> Vec<PlacementIntent> {
        self.opacity_told.retain(|id, _| self.managed.contains_key(id));
        self.rule_opacity.retain(|id, _| self.managed.contains_key(id));
        self.rule_identity.retain(|id, _| self.managed.contains_key(id));
        let mut out = Vec::new();
        for (id, covers) in placed {
            let (rule_active, rule_inactive) = self.rule_opacity.get(&id).copied().unwrap_or_default();
            let percent = match (covers, Some(id) == self.focused) {
                (true, _) => 100,
                (_, true) => rule_active.unwrap_or(self.active_opacity),
                _ => rule_inactive.unwrap_or(self.inactive_opacity),
            };
            if self.opacity_told.insert(id, percent).unwrap_or(100) != percent {
                out.push(PlacementIntent::Opacity { id, percent });
            }
        }
        out
    }

    /// The monitor a lift's thumbnail is drawn on: under the pointer, else the window's own.
    fn lift_monitor(&self, id: WindowId) -> Option<MonitorId> {
        pointer::monitor_at(&self.monitors, self.pointer.cursor()).or_else(|| self.managed.get(&id).map(|r| r.monitor))
    }

    /// **The drag thumbnail** of a window in hand aimed at the strip, on the monitor under the
    /// pointer: the column's size times `drag-thumbnail-scale`, its width floored at 320 px and
    /// never above the window's own, the aspect kept. Where it is drawn is the shell's, per frame.
    ///
    /// **Aimed at the floating layer**, a lifted strip window's thumbnail takes the size it will
    /// float at (`floating-width` x `floating-height`, or a rule's `floating-size`), opaque: the
    /// drop puts the window exactly where that picture is.
    fn drag_thumbnail(&self) -> Option<(MonitorId, OverlayHint)> {
        if let Some(c) = self.held() {
            return self.overview_thumbnail(c);
        }
        let l = self.lift().filter(|l| !l.resizing && (l.at_strip() || (l.at_floating() && !l.float) || self.cued(l)))?;
        let id = l.id()?;
        let mon = self.lift_monitor(id)?;
        let (from, grip) = match self.cued(l) {
            // The float cue: the picture stands where the real window is, which is hidden.
            true => {
                let at = self.managed.get(&id)?.last_frame;
                (at, at.grip_of(self.pointer.cursor()))
            }
            false => (l.frame, l.grip),
        };
        let (w, h, opacity) = if l.at_strip() {
            let (w, h) = self.thumb_size(l.frame);
            (w, h, THUMB_OPACITY)
        } else if l.float {
            (from.w, from.h, 1.0)
        } else {
            let (w, h) = self.float_dims(id)?;
            (w, h, 1.0)
        };
        let floating = !l.at_strip();
        let sticky = self.thumb_sticky(l.target, floating, id);
        Some((mon, OverlayHint::DragThumbnail { id, from, w, h, grip, opacity, floating, sticky, parts: Vec::new() }))
    }

    /// Whether a thumbnail wears the sticky look: aimed at sticky, or a floating window a rule keeps sticky
    /// (not a pinned one aimed at the plain layer).
    fn thumb_sticky(&self, target: CarryTarget, floating: bool, id: WindowId) -> bool {
        target == CarryTarget::Sticky || (floating && self.intake.is_sticky(id))
    }

    /// The thumbnail of what stood at `frame` on screen: its size times `drag-thumbnail-scale`, the width
    /// floored at 320 px and never above the frame's own, the aspect kept.
    pub(super) fn thumb_size(&self, frame: Rect) -> (f64, f64) {
        let w = (frame.w * self.thumb_scale).max(THUMB_MIN_W).min(frame.w);
        (w, w * frame.h / frame.w.max(1.0))
    }

    /// **The drag thumbnail of a window or a column carried in overview**, on the monitor under the pointer: the
    /// size of its tile at the lift (`Carry::frame`, so it never breathes with the zoom) by the same
    /// rule as the strip's, held by the grip read at the press. Aimed at a floating layer it is the
    /// floating size times the zoom of the camera it is seen through, opaque. The real window is not
    /// touched, so nothing here sends a `DragOpacity`.
    fn overview_thumbnail(&self, c: &Carry) -> Option<(MonitorId, OverlayHint)> {
        let id = *c.flight_ids().first()?;
        let parts = match &c.hand {
            overview::Hand::Column { parts, .. } => parts.clone(),
            overview::Hand::Window { .. } => Vec::new(),
        };
        let mon = pointer::monitor_at(&self.monitors, self.overview.at).or(c.origin.monitor()).or(c.back.map(|b| b.0))?;
        let floating = c.target.floating();
        let (w, h, opacity) = if floating {
            let m = self.monitor(mon)?;
            let zoom = self.overview_camera(m).zoom.max(overview::zoom_min(self.overview_area(m).h));
            // A float taken in overview keeps its own stored size.
            let (w, h) = match c.back {
                Some((_, _, r)) => (r.w, r.h),
                None => self.float_dims(id)?,
            };
            (w * zoom, h * zoom, 1.0)
        } else {
            let (w, h) = self.thumb_size(c.frame);
            (w, h, THUMB_OPACITY)
        };
        let sticky = self.thumb_sticky(c.target, floating, id);
        Some((mon, OverlayHint::DragThumbnail { id, from: c.frame, w, h, grip: c.grip, opacity, floating, sticky, parts }))
    }

    /// **The float cue**: a float in hand is its own real window only while aimed at the kind of
    /// layer it was taken as. Aimed at the other kind, its stickiness would change at the drop, so
    /// it is shown as a thumbnail in the new target's colour and the real window is hidden. A window
    /// a rule keeps sticky never changes kind.
    fn cued(&self, l: &Carry) -> bool {
        l.float
            && !l.resizing
            && l.target.floating()
            && l.id().is_some_and(|id| !self.rule_sticky(Some(id)) && (l.target == CarryTarget::Sticky) != is_sticky(&self.floating, &self.intake, id))
    }

    /// **The overlay family's one publisher.** Three tenants share it - the drag seam,
    /// the focus ring and the tab strip - so none may write a monitor's list on its own:
    /// a hint list is the whole of what that monitor draws, and a tenant writing it
    /// alone would rub the others out.
    ///
    /// Speaks only when a monitor's list actually changed. Without that the ring, which
    /// is republished by every pass whether or not a window moved, would make a pass
    /// that placed nothing talk.
    fn decorations(&mut self) -> Vec<PlacementIntent> {
        // A window in hand aimed at the strip is a thumbnail: its rectangle frames nothing.
        // ...and so is the window flying to its slot: the ring comes back when it lands.
        let ring = self.ring.filter(|(_, id, _)| !self.overview.open && !self.carried(*id) && !self.lift_of(*id).is_some_and(|l| self.cued(&l)) && self.flight_id() != Some(*id));
        // Out with the ring, and by the same line: overview draws the model rather than
        // the screen, and a tabbed column says so there with the spines on its tile.
        let strips = if self.overview.open { Vec::new() } else { self.strips.clone() };
        let thumb = self.drag_thumbnail();
        // Where the thumbnail of a dropped window flies to: the slot it was placed in.
        let flight = self.flight_slot().zip(self.flight_id()).map(|((mon, to), id)| (mon, OverlayHint::DragFlight { id, to }));
        let monitors: Vec<MonitorId> = self.monitors.iter().map(|m| m.id).collect();
        // **A monitor that left takes its memo with it.** A `MonitorId` is an
        // `HMONITOR`, and Windows hands those values out again - a display switched off
        // and back on can return as the very same id. A memo that outlived the monitor
        // would then match the list the *new* one is owed and swallow it, leaving the
        // shell drawing whatever the dead one last stood at.
        self.overlays.retain(|m, _| monitors.contains(m));
        let mut out = Vec::new();
        for monitor in monitors {
            let mut hints: Vec<OverlayHint> = Vec::new();
            if let Some((_, id, rect)) = ring.filter(|(mon, _, _)| *mon == monitor) {
                hints.push(OverlayHint::FocusRing {
                    id,
                    rect,
                    corners: self.corners_of(id),
                    thickness: self.ring_px,
                    floating: self.workspaces.float_seat(id).is_some(),
                    sticky: self.workspaces.float_seat(id).is_some()
                        && is_sticky(&self.floating, &self.intake, id),
                });
            }
            hints.extend(strips.iter().filter(|(mon, _)| *mon == monitor).map(|(_, hint)| hint.clone()));
            // Overview too: the real windows have not moved under it, so the cut stands.
            hints.extend(self.cuts.iter().filter(|(mon, _)| *mon == monitor).map(|(_, h)| h.clone()));
            if let Some((_, hint)) = thumb.as_ref().or(flight.as_ref()).filter(|(mon, _)| *mon == monitor) {
                hints.push(hint.clone());
            }
            if let Some((_, _, hint)) = self.seam.as_ref().filter(|(_, mon, _)| *mon == monitor) {
                hints.push(hint.clone());
            }
            // Overview's insert hint: the strip's own seam or join, seen through the camera.
            if let Some((_, hint)) = self.insert_hint.as_ref().filter(|(mon, _)| *mon == monitor) {
                hints.push(hint.clone());
            }
            // A monitor never spoken to draws nothing, so "no memo" and "an empty list"
            // are the same state: the first pass over a fresh monitor must not announce
            // an overlay it is not asking for.
            let shown = self.overlays.get(&monitor);
            if shown.map_or(hints.is_empty(), |h| *h == hints) {
                continue;
            }
            self.overlays.insert(monitor, hints.clone());
            out.push(PlacementIntent::Overlay { monitor, hints });
        }
        out
    }

    /// **The top bar's snapshot, one per monitor** - the whole of what that monitor's
    /// bar says, pushed out by the same one-way channel the overlay hints use.
    ///
    /// Beside [`Layout::decorations`] and deliberately **not inside** it. Three things
    /// separate them and each one alone would be enough:
    ///
    /// * the hint list is put out while overview is up and the bar must survive
    ///   overview - the bar is the only place a floating window is visible there;
    /// * the bar is not of the overlay family in Win32 either: it is a registered
    ///   application bar, so it *takes* space instead of covering it;
    /// * a hint list is the whole of one monitor's picture and has exactly one author,
    ///   which is precisely the property a fourth tenant would break.
    ///
    /// Every workspace of the monitor is in it, not only the one on screen: that is what
    /// the bar is *for*. **Since ADR 0003 that is ten pills, and the long row of grey
    /// numbers the reference screenshot had is now what we ship on purpose** - it is the
    /// only thing that tells the user the ten slots are there to be jumped to. This
    /// paragraph used to promise the opposite, in the sentence directly above the loop
    /// that produces them.
    ///
    /// Speaks only when a monitor's snapshot moved, for [`Layout::decorations`]'s reason:
    /// this is recomputed by every pass, and a pass that placed nothing must be silent.
    fn bar_snapshot(&mut self) -> Vec<PlacementIntent> {
        let monitors: Vec<MonitorId> = self.monitors.iter().map(|m| m.id).collect();
        let mut out = Vec::new();
        let tasks = self.task_facts(&monitors);
        for monitor in monitors {
            let active = self.workspaces.active_index(monitor);
            let managed = &self.managed;
            let list = self.workspaces.list(monitor);
            // One pill per workspace, and a monitor always has its ten of them: the
            // list is created when the monitor is named (see the `Topology` arm), so
            // there is no longer an empty list to fake a single workspace for.
            let pills: Vec<bar::Pill> = (0..list.len())
                .map(|i| {
                    let ws = &list[i];
                    // The column, as its windows' programs. Nothing about the display
                    // mode is read here, and that is the whole of "display mode is not
                    // shown on the bar": it is not filtered out downstream, it never
                    // enters.
                    let columns: Vec<(WindowId, Vec<bar::Exe>)> = ws
                        .strip
                        .iter()
                        // **A collapsed column is not on the bar.** It gave up its width
                        // on the strip, and the bar is a picture of the strip: a pill
                        // still carrying it would say a column stands where the user can
                        // plainly see there is none. Its windows are in the taskbar,
                        // which is where reality put them and where they are clicked
                        // back from.
                        .filter(|c| !self.collapsed(c))
                        .map(|c| {
                            (
                                // What a click on this column's icon lands on: the
                                // column's own focused window, which is also the one
                                // window of it the desktop is showing.
                                c.windows.get(c.focus).copied().unwrap_or(WindowId(0)),
                                c.windows
                                    .iter()
                                    .map(|w| managed.get(w).and_then(|r| r.exe.clone()))
                                    .collect(),
                            )
                        })
                        .collect();
                    // Its 1-based number on this monitor, and behind it the name config
                    // gave it - `3 · web`, the same word every slot list in Settings and
                    // Rules shows, so a name never hides which `Alt+digit` reaches it.
                    let label = crate::model::settings::slot_label(i, ws.name.as_deref());
                    bar::pill(label, i == active, &columns)
                })
                .collect();
            // The floating layer of the workspace on screen, and how it is standing.
            // Overview's rows carry no floats at all, so this is the only place one is
            // visible while overview is up - and the flag travels as a value rather than
            // as a getter, which is why the layer still has no state readable from
            // outside the model.
            let floats: Vec<(WindowId, bar::Exe)> = self
                .floats_on(monitor)
                .into_iter()
                .map(|id| (id, self.managed.get(&id).and_then(|r| r.exe.clone())))
                .collect();
            let sunken = self.floating.is_sunken(monitor);
            let mut zones = self
                .drag_bars
                .get(&monitor)
                .map(|shelvable| bar::zones(&self.drag_switches, *shelvable, self.shelf_count()))
                .unwrap_or_default();
            if let Some((_, spot, _)) = self.drag_hold.filter(|h| h.0 == monitor) {
                for z in zones.iter_mut().filter(|z| z.spot == spot) {
                    z.state = bar::ZoneState::Held;
                }
            }
            let snapshot = BarSnapshot {
                monitor,
                // The zones stand instead of the pills.
                pills: if zones.is_empty() { pills } else { Vec::new() },
                zones,
                shelf: self.drag_switches.shelf.then_some(bar::ShelfView { at: self.shelf_button, count: self.shelf.len() }),
                floats,
                sunken,
                tasks: tasks.clone(),
                // The one field the bar's snapshot adds (ticket `look/20`): always the
                // `workspace` movement, `dy` unused - see `BarSnapshot::motion`'s own doc.
                motion: Motion::Workspace { dy: 0.0 },
            };
            if self.bars.get(&monitor) == Some(&snapshot) {
                continue;
            }
            self.bars.insert(monitor, snapshot.clone());
            out.push(PlacementIntent::Bar(snapshot));
        }
        out
    }

    /// **What the Tasks widget needs of the model**: where every managed window stands, who has
    /// the focus and the order they had it in. Changes only when a window opens, closes, moves
    /// or takes the focus.
    fn task_facts(&mut self, monitors: &[MonitorId]) -> tasks::Facts {
        if let Some(f) = self.focused.filter(|f| self.managed.contains_key(f)) {
            if self.recent.first() != Some(&f) {
                self.recent.retain(|w| *w != f);
                self.recent.insert(0, f);
            }
        }
        let managed = &self.managed;
        self.recent.retain(|w| managed.contains_key(w));
        let mut placed = Vec::new();
        for &monitor in monitors {
            for (ws, w) in self.workspaces.list(monitor).iter().enumerate() {
                for (col, c) in w.strip.iter().enumerate() {
                    placed.extend(c.windows.iter().map(|&id| tasks::Placed { id, monitor, ws, col }));
                }
                // A float stands after the columns of its workspace.
                placed.extend(w.floats.keys().map(|&id| tasks::Placed { id, monitor, ws, col: usize::MAX }));
            }
        }
        tasks::Facts {
            placed,
            focused: self.focused,
            recent: self.recent.clone(),
            current: monitors.iter().map(|&m| (m, self.workspaces.active_index(m))).collect(),
        }
    }

    /// **A click on a task**: land on the window wherever it stands, and ask a minimized one back.
    fn land_window(&mut self, id: WindowId, at_ms: u64) -> Vec<PlacementIntent> {
        let Some((m, ws)) = self.seat_of(id).map(|(m, ws, _)| (m, ws)).or_else(|| self.workspaces.float_seat(id).map(|(m, ws, _)| (m, ws)))
        else {
            return Vec::new();
        };
        let back = self.ask_back(id);
        let mut out = self.land(m, ws, Some(id), at_ms);
        // Minimized alone it may still be the model's focus: the foreground has to follow it all the same.
        if back && !out.iter().any(|i| matches!(i, PlacementIntent::Focus { .. })) {
            out.push(PlacementIntent::Focus { id });
        }
        out
    }

    /// **A minimized window is asked back**: counted as on the desktop from here on, so its column has a
    /// width and its float a target to come back at (a collapsed column has neither, and was parked instead).
    /// Reality keeps the last word: a window that did not come is minimized again at its next observation.
    /// Whether it was.
    fn ask_back(&mut self, id: WindowId) -> bool {
        let Some(rec) = self.managed.get_mut(&id).filter(|r| r.minimized) else { return false };
        rec.minimized = false;
        self.as_seen.remove(&id);
        self.force_restore(id);
        true
    }

    /// **Move this window (not the focused one) to workspace `ws` of `mon`**: the window is
    /// landed on first, so the existing move applies to it and focus follows it.
    fn move_named_window(&mut self, id: WindowId, mon: MonitorId, ws: usize, at_ms: u64) -> Vec<PlacementIntent> {
        let Some((from, w0, _)) = self.seat_of(id) else {
            return Vec::new();
        };
        if ws >= self.workspaces.list(mon).len() {
            return Vec::new();
        }
        let was = self.focused;
        self.land(from, w0, Some(id), at_ms);
        let Some((_, _, col)) = self.seat_of(id) else {
            return Vec::new();
        };
        let mut out = self.transplant(from, col, Landing { mon, ws, at: None }, false, at_ms);
        // `land` already moved focus, so `transplant` saw no change to announce.
        if was != Some(id) && !out.iter().any(|i| matches!(i, PlacementIntent::Focus { .. })) {
            out.push(PlacementIntent::Focus { id });
        }
        out
    }

    // ------------------------------------------------------------- the vertical axis

    /// Whether the foreground stands on this monitor's strip or floating layer: the
    /// question a workspace switch asks **before** the viewport looks away.
    fn holds_foreground(&self, monitor: MonitorId) -> bool {
        self.focused.is_some_and(|f| {
            self.column_of(f).map(|(m, _)| m) == Some(monitor)
                || self.workspaces.float_seat(f).map(|(m, _, _)| m) == Some(monitor)
        })
    }

    /// **A parked window never keeps the foreground.** A switch that left this monitor
    /// with nothing to focus, from a foreground that was on it, hands the foreground to
    /// the desktop - first in the returned intents, ahead of the batch that parks.
    fn foreground_leaves(&self, held: bool, mut out: Vec<PlacementIntent>) -> Vec<PlacementIntent> {
        // Overview writes no desktop; its close hands the foreground over (`close_overview`).
        if held && self.focused.is_none() && !self.overview.open {
            out.insert(0, PlacementIntent::ForegroundToDesktop);
        }
        out
    }

    /// **How far the departing block travels** when this monitor's viewport moves from
    /// one workspace to another (ticket 36): one work area - the curtain's, which slides
    /// a copy of the desktop with each block - and overview's gap between two workspaces,
    /// signed by the direction of the move, so that going *down* lifts the workspace being
    /// left out through the top edge. The windows themselves park to the right exactly as they always did - this
    /// is where the picture goes and not where the window goes.
    ///
    /// [`Motion::Strip`] when the viewport did not move at all: a column dropped onto
    /// the workspace already on screen is a movement along the strip, whichever verb
    /// carried it there.
    fn block_motion(&mut self, mon: MonitorId, from: usize, to: usize) {
        self.switched = Some(mon);
        self.motion = match self.monitor(mon) {
            Some(m) if from != to => {
                let step = m.work_area.h * (1.0 + overview::WORKSPACE_GAP);
                Motion::Workspace { dy: if to > from { -step } else { step } }
            }
            _ => Motion::Strip,
        };
    }

    /// **Look at the workspace one step up or down.** The departing one keeps its
    /// scroll offset and its focused window and takes both back on return; the
    /// arriving one is dead-parked no longer.
    ///
    /// This is also the door ticket 28's vertical wheel axis comes through.
    pub fn switch_workspace(
        &mut self,
        monitor: MonitorId,
        down: bool,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        let held = self.holds_foreground(monitor);
        // The workspace owns its focused window, so it is written down before the
        // viewport looks away - not derived afterwards from a focus that has moved on.
        if self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m) == Some(monitor) {
            self.workspaces.active_mut(monitor).focused = self.focused;
        }
        let from = self.workspaces.active_index(monitor);
        if !self.workspaces.switch(monitor, down) {
            return Vec::new();
        }
        let mut lowered = Vec::new();
        // Which way the viewport went, and therefore which way the workspace it left
        // rises out of it (ticket 36).
        self.block_motion(monitor, from, self.workspaces.active_index(monitor));
        let was = self.focused;
        self.focused = self
            .workspaces
            .active_workspace(monitor)
            .and_then(|w| w.focused)
            // Still there, and still here: a remembered window that has since been
            // carried off to another monitor is not this workspace's focus any more.
            .filter(|id| self.column_of(*id).map(|(m, _)| m) == Some(monitor))
            .or_else(|| self.column_window(monitor, 0));
        lowered.extend(self.relayout(at_ms));
        let mut out = lowered;
        if let Some(id) = self.focused.filter(|id| Some(*id) != was) {
            out.push(PlacementIntent::Focus { id });
        }
        let out = self.after_strikes(out, at_ms);
        self.foreground_leaves(held, out)
    }

    /// One column - or just its focused window - to another workspace, on this monitor
    /// or the one beside it. Focus follows what it moved, the way niri's does: a move
    /// the user cannot see the result of is a move they have to go looking for.
    ///
    /// Where it is going travels as one value ([`Landing`]) rather than as three
    /// positional arguments: monitor, workspace and place on the strip are answered
    /// together at every call site, and two bare `usize` in a row are exactly the pair a
    /// reader has to count commas to tell apart.
    fn transplant(
        &mut self,
        from: MonitorId,
        col_idx: usize,
        to: Landing,
        whole_column: bool,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        let Landing { mon: to_mon, ws: to_ws, at } = to;
        let was = self.focused;
        // Where the viewport was left looking, before it follows the column away.
        self.workspaces.active_mut(from).focused = self.focused;
        let Some((idx, moved)) =
            self.workspaces
                .transplant(from, col_idx, to_mon, to_ws, whole_column, at)
        else {
            return Vec::new();
        };
        for id in &moved {
            // A fixed height share dies with the window's membership of a column, and
            // the monitor a window is on is what its next column is sorted against.
            self.forget_share(*id);
            if let Some(rec) = self.managed.get_mut(id) {
                rec.monitor = to_mon;
            }
        }
        self.block_motion(to_mon, self.workspaces.active_index(to_mon), to_ws);
        self.workspaces.set_active(to_mon, to_ws);
        self.focused = self.column_window(to_mon, idx);
        // Focus followed the column; when it is the same window no foreground echo comes
        // back to say so, and the next workspace verb would act on the monitor it left.
        if from != to_mon {
            self.active_monitor = Some(to_mon);
        }
        // The lone-column loan is settled before the scroll: a column still holding the full
        // width it had alone would be scrolled to as that, and land pinned to the left edge.
        self.width_when_alone();
        self.follow(to_mon, idx);
        let mut out = self.relayout(at_ms);
        if let Some(id) = self.focused.filter(|id| Some(*id) != was) {
            out.push(PlacementIntent::Focus { id });
        }
        self.after_strikes(out, at_ms)
    }

    /// Which monitor a verb that names no column is aimed at: **the active monitor** -
    /// the one the last external activation was on (issue 15) - or the one focus is on,
    /// or, on a desktop nothing has been touched on yet, the first one there is.
    ///
    /// A monitor that has since been unplugged is not an answer; its workspaces have
    /// already moved elsewhere and the activation that named it is stale.
    ///
    /// Deliberately **not** [`Self::focus_position`]: its fallback hunts for a strip
    /// with something on it, and a second workspace switch would then wander onto the
    /// neighbouring monitor the moment this one's workspace went empty.
    fn action_monitor(&self) -> Option<MonitorId> {
        self.active_monitor
            .filter(|m| self.monitor(*m).is_some())
            .or_else(|| self.focused.and_then(|f| self.column_of(f)).map(|(m, _)| m))
            .or_else(|| self.monitors.first().map(|m| m.id))
    }

    /// The full bounds of the monitor chords act on, for the chord sheet to centre on.
    pub fn action_monitor_bounds(&self) -> Option<Rect> {
        self.action_monitor().and_then(|m| self.monitor(m)).map(|m| m.bounds)
    }

    /// **A name, from config** (ticket 33) - the first of the three reasons a workspace
    /// lives, and the only one this module cannot discover for itself. A named
    /// workspace exists from startup and while empty, because a window rule pointing at
    /// it has to find it there before the window arrives.
    pub fn name_workspace(&mut self, monitor: MonitorId, idx: usize, name: &str) {
        self.as_seen.clear();
        self.workspaces.ensure(monitor, idx).name = Some(name.to_string());
    }

    /// The monitor to the left or right of this one, by where they actually sit. There
    /// is no ordering of monitors except the geometric one.
    ///
    /// **The row wraps**: off the right-hand end lands on the leftmost monitor and back,
    /// so every monitor is one press from every other. A lone monitor still answers
    /// `None` - it is not its own neighbour.
    fn monitor_beside(&self, mon: MonitorId, right: bool) -> Option<MonitorId> {
        self.monitor(mon)?;
        self.monitor_next(mon, right)
            .or_else(|| {
                self.monitors
                    .iter()
                    .filter(|m| m.id != mon)
                    .min_by(|a, b| {
                        if right {
                            a.bounds.x.total_cmp(&b.bounds.x)
                        } else {
                            b.bounds.x.total_cmp(&a.bounds.x)
                        }
                    })
                    .map(|m| m.id)
            })
    }

    /// The nearest monitor that way, and none past the outermost - [`Self::monitor_beside`]
    /// without the wrap.
    fn monitor_next(&self, mon: MonitorId, right: bool) -> Option<MonitorId> {
        let here = self.monitor(mon)?.bounds.x;
        self.monitors
            .iter()
            .filter(|m| if right { m.bounds.x > here } else { m.bounds.x < here })
            .min_by(|a, b| {
                let (a, b) = ((a.bounds.x - here).abs(), (b.bounds.x - here).abs());
                a.total_cmp(&b)
            })
            .map(|m| m.id)
    }
}

/// **Where a transplant is aimed**: the monitor, the workspace on it, and where along
/// that workspace's strip the column lands. `at: None` is the right-hand end, which is
/// where every keyboard verb puts it; a drop by the mouse names the seam it fell into.
///
/// One value rather than three arguments, because the three are answered together and
/// never apart - and because `(MonitorId, usize, Option<usize>)` at a call site is a
/// row of numbers only the signature can tell apart.
struct Landing {
    mon: MonitorId,
    ws: usize,
    at: Option<usize>,
}
