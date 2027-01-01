//! The outbound half of the seam: **placement intents**.
//!
//! Everything the model decides leaves through here, and the shell only applies it.
//! If something looks like it needs a decision in the shell, the decision belongs in
//! the model and the shell reports or applies it - there is no third place.
//!
//! Later tickets extend these enums; adding a variant is the whole cost.

use crate::model::config::{self, CornerShape};
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::predicate::RefusalReason;

/// What one window is asked to do. The variants are the **DPI order rule** made
/// unrepresentable-if-violated (issue 13): there is no way to spell "resize a window
/// that stays parked", because that call divides a non-PMv2 window's size by the
/// scale ratio of the monitor it is parked behind, cumulatively.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// Move only - no size travels. Parking, and every placement that leaves the
    /// window outside the viewport.
    MoveOnly { x: f64, y: f64 },
    /// Move and size in one call: the call that brings the window into the viewport.
    /// The only place a size is ever allowed to travel.
    MoveAndSize(Rect),
}

impl Target {
    pub fn carries_size(&self) -> bool {
        matches!(self, Target::MoveAndSize(_))
    }

    pub fn position(&self) -> (f64, f64) {
        match self {
            Target::MoveOnly { x, y } => (*x, *y),
            Target::MoveAndSize(r) => (r.x, r.y),
        }
    }
}

/// One window's line in a batch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatchEntry {
    pub id: WindowId,
    pub target: Target,
}

/// One deferred-positioning batch: the unit a placement episode group writes in.
///
/// The order is a **constraint, not a hint**: the windows leaving the viewport are
/// moved out before the windows taking their place are moved in, or the two are
/// briefly on screen together. [`PlacementBatch::new`] enforces it, so a caller
/// cannot get it wrong by assembling entries in the order they thought of them.
#[derive(Clone, Debug, PartialEq)]
pub struct PlacementBatch {
    pub generation: u64,
    entries: Vec<BatchEntry>,
}

impl PlacementBatch {
    pub fn new(generation: u64, entries: impl IntoIterator<Item = BatchEntry>) -> Self {
        let (parking, entering): (Vec<_>, Vec<_>) =
            entries.into_iter().partition(|e| !e.target.carries_size());
        PlacementBatch {
            generation,
            entries: parking.into_iter().chain(entering).collect(),
        }
    }

    /// In application order: parking first, entering second.
    pub fn entries(&self) -> &[BatchEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Who stands in for whom while the curtain is up. The stand-in is drawn at the
/// column's **actual** width - drawing it at the assigned width is exactly the
/// squashed picture that was observed on the issue 09 bench.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Participant {
    pub id: WindowId,
    /// Where the stand-in is now, and **where the picture travels** (ticket 36).
    ///
    /// `to` is not the window's destination and was never required to be: the real
    /// place is authored by the placement arithmetic and leaves through
    /// [`PlacementIntent::Batch`], parking included. This is the *visual* destination,
    /// and the two part company in exactly two episodes - a workspace the user leaves
    /// rises out of the viewport as a block while its windows park to the right, and a
    /// window sent to a neighbouring monitor flies toward that neighbour on the monitor
    /// it is leaving instead of standing still on it.
    pub from: Rect,
    pub to: Rect,
    /// Whether this stand-in is the floating layer's rather than the strip's. **The
    /// one thing the renderer cannot work out for itself**: it composes the stand-ins
    /// in the desktop's own z-order, and among the strip's own that order is invisible
    /// - columns do not overlap at rest - while the layer's is the whole point of the
    /// layer. So the strip's stand-ins may be re-ordered to show a column crossing the
    /// screen and the layer's may not.
    pub floating: bool,
    /// A **sticky** float: it rides along with every workspace switch, so the renderer
    /// draws it above everything else in the episode, the sliding blocks and desks included.
    pub sticky: bool,
    /// **A newcomer opening in its column** (`window-opening` spec): `from` is the column
    /// shrunk about its centre and the renderer fades the picture in as it grows. The
    /// real window is already in the column, hidden under the desk like every other.
    pub opening: bool,
    /// **A window becoming a hidden tab** (the launch video's "stack into tabs"): `to` is
    /// its column's rectangle, and the renderer draws it under the strip's other pictures,
    /// fading it out as it slides under the visible tab instead of blinking it away.
    pub tucking: bool,
    /// The window's effective opacity in percent (`window-opacity` spec): the renderer draws
    /// the stand-in at it, times the opening fade, so a flying window never flashes opaque.
    pub opacity: u8,
}

/// **Which movement this episode is.** One value per raise, because the two knobs are
/// per movement and the shell has to know which pair to spring the stand-ins on.
///
/// It is also the whole of "the visual destination is not the window's destination":
/// the direction rule falls out of the variant rather than being a second field, and
/// the placement arithmetic underneath does not learn that any of this happened.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Motion {
    /// Along the strip: a scroll, a width change, a column born or gone. The default,
    /// and by far the commonest.
    #[default]
    Strip,
    /// Between workspaces. `dy` is how far the **departing** block travels vertically -
    /// one work area plus overview's gap between workspaces (the shell slides the
    /// wallpaper by the same), signed by the direction the viewport moved, so that leaving
    /// downwards lifts the old workspace out through the top edge.
    Workspace { dy: f64 },
    /// Overview's own tuning label: the two knobs overview's open, close and carry springs
    /// ride (`motion::tuning`). The model never raises the curtain with it - overview is
    /// not a curtain episode; its camera is drawn by `shell::overview_ui`.
    Overview,
}

/// How visible the real window in hand is: the drag opacity intent's three levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragLevel {
    Normal,
    /// 75 %: the window itself dimmed. No lift asks for it yet; a window that is layered by
    /// itself will be carried this way where it cannot be hidden.
    Translucent,
    /// Alpha 0: the real window is invisible and its drag thumbnail is what the eye follows.
    Hidden,
}

/// Content of the overlay family, in screen coordinates. One list per monitor, and the
/// list is the **whole** of what that monitor draws: the tenants share a family of
/// windows, so neither may write the list on its own.
///
/// Not `Copy`: [`OverlayHint::TabStrip`] carries the tabs it draws, and a fixed upper
/// bound on how many windows a column may hold is not a number this program has.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayHint {
    /// Where a dropped window would open a new column: the rectangle the window will occupy,
    /// in screen coordinates at the current view offset.
    InsertionSeam { rect: Rect },
    /// Where a dropped window would join an existing column: the tile the window gets in it
    /// once the heights are shared out, in screen coordinates. The other kind of insert hint.
    JoinBar { rect: Rect },
    /// **The drag thumbnail**: a live picture of window `id`, `w` x `h` px, held under the cursor
    /// at `grip` (the grabbed point as a fraction of the picture) and drawn at `opacity` (0..1).
    /// The model says what; the shell positions it every frame from the live cursor.
    /// `floating` names the target (the floating layer, else the strip) and `sticky` a sticky float:
    /// the shell frames the picture in that target's colour.
    /// `from` is the rectangle (screen coordinates) the lift's shrink starts from. `parts` is empty for a
    /// window; for a column it names its visible windows with their places in the picture, as fractions
    /// of it (`id` is its head), and the shell registers one live picture per part.
    DragThumbnail { id: WindowId, from: Rect, w: f64, h: f64, grip: (f64, f64), opacity: f64, floating: bool, sticky: bool, parts: Vec<(WindowId, Rect)> },
    /// **The drag thumbnail's flight**: after a drop into the strip the thumbnail of `id` flies from
    /// where it last was to `to`, the slot the drop resolved to, on the strip's springs. The shell
    /// reports the landing with `DragFlightSettled`; the hint stays until then.
    DragFlight { id: WindowId, to: Rect },
    /// **The focus ring**: the frame drawn around the model's focused window, and the
    /// whole of what the program draws on top of the desktop at rest. There is exactly
    /// one in the program, because there is exactly one focus.
    ///
    /// `rect` is the window's own rectangle and `thickness` is drawn **outside** it, so
    /// the ring never eats a pixel of the window it surrounds. A hint is emitted only
    /// when there is a ring to draw: a thickness of zero produces no hint at all, and
    /// neither does a window that cannot be seen.
    ///
    /// `id` is whose ring it is, and it is here for the **depth**: at rest the shell
    /// slots the ring directly above this window in the z-order instead of leaving it
    /// topmost, so a floating window standing over the focused column covers the ring
    /// exactly where it covers the column. A topmost ring drew a frame over the float.
    FocusRing {
        id: WindowId,
        rect: Rect,
        thickness: f64,
        /// The window is in the floating layer: the ring wears `floating-ring`, not the
        /// accent, so a float is told apart from a column at a glance.
        floating: bool,
        /// The float is sticky (pinned, or a rule's `sticky = true`): the ring wears
        /// `sticky-ring`, so a float that follows the screen is told apart from one that parks.
        sticky: bool,
        /// The window's resolved corner shape: the ring's radius comes from it.
        corners: CornerShape,
    },
    /// **The tab strip**: the row of icons standing above a column, present exactly when
    /// that column is stacked and tabbed (ADR 0017). It is a property of its column, one per
    /// such column shown; `focused` says which holds the focus. A column peeking over an
    /// inner monitor seam has its strip cut to the visible part, as the ring is.
    ///
    /// `rect` sits **above** the layout area - the top edge is floored at this height,
    /// which is why the strip costs the windows underneath it not one pixel - and
    /// `tabs` is the column's windows in column order, `active` the index of the one
    /// showing. Content is icons: a title does not fit a narrow column and flickers with
    /// the browser's churn, and a segment answers only "something is hidden".
    TabStrip {
        rect: Rect,
        tabs: Vec<WindowId>,
        active: usize,
        /// The column holds the focus (the ring's own "focus here" test, a focused hidden
        /// tab included); an unfocused strip marks its visible tab in the stroke colour.
        focused: bool,
        /// The column's identity: its first window, the model having no column id.
        /// shortcut: a reorder of the column's tabs changes it, so the shell re-creates that
        /// strip's window once; upgrade with a model column id if that flicker is ever seen.
        column: WindowId,
        /// Parallel to `tabs`: that window is minimized, off the desktop, and its tab is
        /// drawn dimmed (ADR 0014). Reality's flag, read and never guessed.
        minimized: Vec<bool>,
    },
    /// **The seam cut**: a present window crossing an internal horizontal monitor seam.
    /// It keeps its `whole` rectangle; `visible` is that rectangle trimmed horizontally
    /// to the monitor that shows it (the monitor, not the layout area), and the rest is
    /// the shell's to veil. One per such window, at rest.
    SeamCut {
        id: WindowId,
        whole: Rect,
        visible: Rect,
        /// `[left, right]`: which edges of the monitor border another monitor. The shell
        /// veils and cuts only those; the outer edge of the desktop peeks.
        seams: [bool; 2],
    },
}

/// What goes into the append-only session log. A refusal that leaves no trace is how
/// a layout silently breaks around a window nobody can explain.
///
/// **The consumer table is closed at eleven entries.** There are two audiences - the
/// log and the person - and the second is called *escalation*. Escalation names an
/// audience, never a medium: the surface authors it (the tray, a message box, the bar),
/// and [`Diagnostic::escalates`] only says which lines are owed one.
///
/// | # | consumer | audience |
/// |---|---|---|
/// | 1 | [`Diagnostic::NoHardwareDevice`] | log; its escalation is the message box in `gpu::refuse_to_start` and is **not** the escalation channel's |
/// | 2 | [`Diagnostic::Refused`] | log (on a change of verdict) + the refusal ring and its dump; a refusal is the norm for every foreign window |
/// | 3 | [`Diagnostic::Dormant`] | log + **escalation**: from outside, dormancy looks like the program having died |
/// | 4 | [`Diagnostic::FloatingLayerSunken`] | log; its escalation is the bar's own sunken indicator and is **not** the escalation channel's |
/// | 5 | [`Diagnostic::StruckOut`] | log: the window is visible to the eye |
/// | 6 | [`Diagnostic::BatchFailed`] | log |
/// | 7 | [`Diagnostic::ConfigIgnored`] | log + **escalation** |
/// | 8 | [`Diagnostic::ConfigRetired`] | log + **escalation**: the only channel an append-only config has for "write it this way now" |
/// | 9 | [`Diagnostic::RuleDropped`] | log + **escalation**: a silently widened match is the one break tolerance cannot catch |
/// | 10 | [`Diagnostic::RuleTargetMissing`] | log + **escalation**: invisible to the eye, and the cause is static |
/// | 11 | [`Diagnostic::RuleApplied`] | log only |
///
/// Rows 1 and 4 are the two marked entries that [`Diagnostic::escalates`] answers `false`
/// for, so exactly **five** escalate. Both already reach the person through a surface
/// authored elsewhere and neither inherits the escalation channel; answering `true` for
/// them would say the same thing twice, in two places, about one fact.
///
/// Levels are not here, and neither is a registry of grep keys: the only reader is a
/// person working one incident, and a closed key list would need keeping in step with
/// every call site in the program. The law is that **the first word of a log line is
/// the key**; the tag slot belongs to the process.
#[derive(Clone, Debug, PartialEq)]
pub enum Diagnostic {
    /// Observed but not managed. `RefusalReason::Elevated` is deliberately a distinct
    /// reason from resistance: "it is elevated" must never read as "it is fighting".
    Refused {
        id: WindowId,
        reason: RefusalReason,
        identity: String,
    },
    /// Three strikes in one episode: the window went to the floating layer.
    StruckOut { id: WindowId, rect: Rect },
    /// A batch, or a window inside its per-window fallback, failed to place.
    BatchFailed {
        generation: u64,
        id: Option<WindowId>,
    },
    /// We are on a foreign native desktop and manage nothing there.
    Dormant { ours: bool },
    /// Startup could not get a hardware D3D11 device. Message box, this line, exit.
    NoHardwareDevice,
    /// A config line named something that is not there.
    ConfigIgnored { key: String },
    /// The user left a monitor's floating layer sunken - worth saying, because it
    /// looks like windows have gone missing.
    FloatingLayerSunken { monitor: MonitorId },
    /// A key this version no longer answers to, and what to write instead. The config
    /// file is never rewritten, so saying it is the whole of the migration.
    ConfigRetired { key: String, replacement: String },
    /// A window rule was thrown away **whole** because its `match` section named a
    /// property this version does not know. Keeping the rest of the section would
    /// silently widen what the rule catches.
    RuleDropped { key: String },
    /// A rule's `open-on-workspace` or `open-on-output` named a workspace or a monitor
    /// that is not there. `target` is the key and the name it gave, as written.
    RuleTargetMissing { target: String },
    /// Which rule caught this window and what it set. Log only: the live view is the
    /// configurator's window picker, on demand and one window at a time, because an
    /// escalation here would be a notification per window opened.
    RuleApplied {
        id: WindowId,
        matched: String,
        applied: String,
    },
}

impl Diagnostic {
    /// Is this line owed the person, and not only the file? See the table on
    /// [`Diagnostic`] - five of eleven answer `true`, and the surface that hears them
    /// decides what it shows.
    pub fn escalates(&self) -> bool {
        matches!(
            self,
            Diagnostic::Dormant { .. }
                | Diagnostic::ConfigIgnored { .. }
                | Diagnostic::ConfigRetired { .. }
                | Diagnostic::RuleDropped { .. }
                | Diagnostic::RuleTargetMissing { .. }
        )
    }
}

/// Everything the model emits.
#[derive(Clone, Debug, PartialEq)]
pub enum PlacementIntent {
    /// Move the real windows, in one batch, in the batch's order.
    Batch(PlacementBatch),
    /// Rewrite the normal rectangle with restore semantics. The only call that can
    /// unpark a minimized window or strip a maximized one - a plain move cannot
    /// express either, because the OS clips the normal rectangle to the desktop.
    /// A mandatory re-check follows: toolkit bounds caches are known to undo it.
    PlacementRestore { id: WindowId, rect: Rect },
    /// **The drag opacity** of a window in hand, at one of three [`DragLevel`]s. Said on the lift
    /// (*hidden*: a thumbnail stands in for it), on a flip, on every drop (*normal*), and when a
    /// hidden window dies (the shell forgets it in its ledger and leaves the dead window alone).
    DragOpacity { id: WindowId, level: DragLevel },
    /// **The window's effective opacity**, whole percent (20..=100), said when it changes: on a
    /// focus change, a reload, entering or leaving whole-monitor cover, an adoption off 100.
    /// 100 means "leave it as it would be without the feature". Never said on release.
    Opacity { id: WindowId, percent: u8 },
    /// Read this window's extended frame bounds now and report them back as
    /// `WindowMoved`. The load-bearing half of the placement episode check (issue 10):
    /// an ack only brings this read forward, so the model asks for it itself rather
    /// than waiting for an event that may never come.
    VerifyFrame { id: WindowId },
    /// **The foreground goes to the desktop**, ahead of the batch that parks the window
    /// holding it: an application that pins the cursor to its own window lets go of it
    /// while it is still on screen. The cursor itself is never moved.
    ForegroundToDesktop,
    /// The curtain is a state of a **monitor**; windows are only ever participants.
    RaiseCurtain {
        monitor: MonitorId,
        participants: Vec<Participant>,
        /// Which participant the focus ring travels with. **The ring's second
        /// publisher**: while the curtain is up the render thread interpolates the ring
        /// from this stand-in, so it arrives in the same frame as the thumbnail rather
        /// than jumping at the end. No separate location tracker exists, and none is
        /// needed - the model already knows who is focused.
        ///
        /// `None` means no ring on this monitor for the length of the episode, which is
        /// the same answer the at-rest hint gives: one life table, two publishers.
        focused: Option<WindowId>,
        /// **Which movement this is**, per episode. The shell springs the stand-ins on
        /// this movement's own two knobs, and answers "off" by creating no window at
        /// all and reporting the settle in the same turn - a branch the model does not
        /// have and must not grow, or the frame-bounds verification would hang off it.
        motion: Motion,
    },
    LowerCurtain { monitor: MonitorId },
    /// Second-overlay content. An empty list means "draw nothing", which in v0 also
    /// means "the overlay need not exist".
    Overlay {
        monitor: MonitorId,
        hints: Vec<OverlayHint>,
    },
    /// Overview is the monitor's other state, mutually exclusive with the curtain.
    /// While it is up no real window moves.
    Overview { monitor: MonitorId, up: bool },
    /// **Scroll or zoom**: only the camera moved. The shell redraws the picture it
    /// already stands through this camera instead of rebuilding it.
    /// `anchor` is the screen point a zoom held still (the pointer), for the shell to glide about;
    /// `follow` says the camera is the pointer's own (a dragged thumb): drawn 1:1, no glide.
    OverviewCamera { monitor: MonitorId, camera: crate::model::overview::Camera, anchor: Option<(f64, f64)>, follow: bool },
    /// A released grab has rested (the camera just before this one); the shell glides the picture
    /// from where it was let go. See [`crate::model::overview::Glide`].
    OverviewThrow { monitor: MonitorId, throw: crate::model::overview::Throw },
    /// **Going in**: the surface carries one camera move from where it stands to
    /// `camera` (zoom 1 on the target, whose tiles are the real windows' rectangles).
    /// It stays up until the model says `Overview { up: false }`, which it does once the
    /// camera has arrived and the placement has too.
    OverviewClose { monitor: MonitorId, camera: crate::model::overview::Camera },
    /// **Coming out**: the same move backwards. The surface goes up at `camera` (zoom 1 on the
    /// shown workspace, exactly where [`PlacementIntent::OverviewClose`] ends) and travels to
    /// the session's camera. No curtain episode: nothing flies for overview.
    OverviewOpen { monitor: MonitorId, camera: crate::model::overview::Camera },

    /// **A carried load's landing hold**: the ring filling, then the target's frame
    /// blinking. `None` is "no hold" - left, landed, or the session ended.
    OverviewLanding(Option<crate::model::overview::LandView>),
    /// **Which movement the next overview picture is**, said just before it. A verb
    /// pressed inside overview reflows the picture with the knobs of the movement it is
    /// on the desktop - the strip's for a column verb, the workspace's for a switch or a
    /// carry - which is the mirror rule; a redraw nobody announced is overview's own (a
    /// drop, a window gone).
    OverviewMotion(Motion),
    /// **A hot corner fired**: show `effects` growing out of `corner` (bit order of
    /// `hot-corners`) of the monitor whose bounds are `bounds`. Never said for an empty set.
    CornerFlash { monitor: MonitorId, bounds: Rect, corner: usize, effects: config::CornerEffects },
    /// **The top bar's content for one monitor**, by the same one-way channel as the
    /// overlay hints - and deliberately *not* a getter on the layer state, which would
    /// be a pull across a seam that only pushes.
    ///
    /// It is **not** an [`OverlayHint`] and the bar is not of the overlay family: the
    /// hint list is silenced while overview is up, and the bar has to survive overview.
    /// The bar's window is also outside the family in Win32 - it is a registered
    /// application bar, so it *takes* space rather than covering it.
    Bar(crate::model::bar::BarSnapshot),
    /// The shelf panel, whole: `None` takes it down.
    ShelfPanel(Option<crate::model::bar::ShelfPanel>),
    /// Carry these shelf items out, as one drag, into whatever window the user drops them on.
    /// The shell runs the OLE drag; the items stay where they were. The flag says they all came
    /// from the clipboard history: those may be dropped on the Shelf zone, a shelf item may not.
    CarryOut(Vec<crate::model::events::ShelfItem>, bool),
    /// Insert these loads into the active window: onto the clipboard as one, then `Ctrl+V`.
    Paste(Vec<crate::model::events::LoadItem>),
    /// Write this load to the clipboard, in the formats a carry-out offers.
    PutOnClipboard(crate::model::events::LoadItem),
    /// An entry of the launcher's own history ([`crate::model::lent`], by the id it has there) was thrown away
    /// (`true`), or used again and goes to its front.
    Lender { id: u64, forget: bool },
    /// The file paths the clipboard history holds now: the shell deletes any picture file in
    /// its clipboard folder that is not among them.
    ClipboardKept(Vec<std::path::PathBuf>),
    /// Where this monitor's floating layer sits: above the strip windows (raised) or
    /// below them (sunken), with the windows that make up the layer.
    ///
    /// The **only** z-order the program ever writes as a stack. A window carrying the
    /// always-on-top bit is never in the list: every call this intent makes would strip
    /// that bit, and stripping it here would be an automatic changing somebody else's
    /// state - which would survive our own death with nobody left to undo it. The one
    /// gesture that may write the bit says so itself, through
    /// [`PlacementIntent::PinWindow`], and nothing else ever does. The mutual z-order of
    /// strip windows stays deliberately unmanaged.
    FloatingLayer {
        monitor: MonitorId,
        floats: Vec<WindowId>,
        sunken: bool,
    },
    /// **The window's resolved corner shape**, said when it first resolves and whenever it
    /// changes. The shell hands it to DWM's per-window corner preference.
    Corners { id: WindowId, shape: CornerShape },
    /// The foreground window. Inside overview this changes once, on closing.
    Focus { id: WindowId },
    /// The ordinary exit, asked for by a chord. The unparking cascade that has to run
    /// before the process dies is the lifecycle ticket's (26); the model's part is
    /// saying when, not how.
    Exit,
    /// The window has a place in the model from now on.
    Adopt { id: WindowId },
    /// Dropped from managed back to merely observed. Not closed, not moved by the act
    /// itself, not forgotten - and one-directional: what happens next is a fresh
    /// adoption decision, never a resumption.
    Release { id: WindowId },
    /// **Write the always-on-top bit.** The one intent that asks reality for something
    /// rather than placing a window - and unlike a close or a minimize, which are the
    /// shell's own and never enter this vocabulary, this one lands. It is still an intent that
    /// changes the model by not one bit - the pin is reality's state, and the model
    /// learns the outcome from the next observation of the window's style, through the
    /// very same door the application's own pin comes through.
    ///
    /// `pinned` is what the bit should read afterwards, decided from what was last
    /// observed. The **only** producer is the user's explicit gesture: no automatic
    /// emits this, so a bit the program did not put there is never dropped behind the
    /// user's back.
    PinWindow { id: WindowId, pinned: bool },
    Diagnostic(Diagnostic),
}

/// **The picture and its window, in the order the eye can bear.** The overlay is drawn on another
/// thread, so the hide of a window must be asked after its picture and the show before the picture
/// is withdrawn: this puts every `Hidden` after the last overlay of the batch and every `Normal`
/// before the first. The shell cannot wait for the picture to be on screen, so this narrows the
/// gap and does not close it. A batch with no overlay in it is left as it is.
pub fn picture_first(intents: Vec<PlacementIntent>) -> Vec<PlacementIntent> {
    let is_overlay = |i: &PlacementIntent| matches!(i, PlacementIntent::Overlay { .. });
    if !intents.iter().any(is_overlay) {
        return intents;
    }
    let level = |i: &PlacementIntent| match i {
        PlacementIntent::DragOpacity { level, .. } => Some(*level),
        _ => None,
    };
    let (mut hide, mut show, mut out) = (Vec::new(), Vec::new(), Vec::new());
    for i in intents {
        match level(&i) {
            Some(DragLevel::Hidden) => hide.push(i),
            Some(DragLevel::Normal) => show.push(i),
            _ => out.push(i),
        }
    }
    let first = out.iter().position(is_overlay).unwrap_or(0);
    out.splice(first..first, show);
    let last = out.iter().rposition(is_overlay).map_or(0, |p| p + 1);
    out.splice(last..last, hide);
    out
}
