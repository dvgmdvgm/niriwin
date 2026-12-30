//! Overview: **the monitor's other state**, and the only place a window can be dragged.
//!
//! Settled by issue `19-overview-mode.md` (with `21`'s two rollbacks folded in: no
//! warm-up, no window region - neither of which is model business anyway). Like the
//! curtain it is a state of a *monitor*, windows are only ever its participants, and
//! the two are mutually exclusive - `model::curtain` owns that exclusion and this
//! module never re-decides it.
//!
//! Four rules carry the file and none of them may be simplified away:
//!
//! * **While overview is up the model mutates and the desktop does not.** No placement
//!   intent leaves the model until the session closes; then everything that changed
//!   lands in **one** placement episode, and the real foreground changes once.
//! * **The workspace list rearranges only on a drop.** A window lifted out of a
//!   workspace empties it, and the emptied row stays a visible, droppable row until
//!   the gesture ends - otherwise the target the user is aiming at moves out from under
//!   the cursor at the exact moment they aim.
//! * **A column now has a handle.** The old rule here read *"a column has nothing on
//!   screen to take hold of until a tab bar exists"* - a precondition, not a refusal.
//!   The plate is that handle, so the condition is met rather than pending:
//!   `docs/decisions/0002-a-column-gets-a-handle.md`.
//! * **The drop rule is one pure function over the picture the model itself computed.**
//!   The overlay of ticket 38 draws these rectangles and decides nothing: a seam
//!   between columns opens a new column, a column's body merges into it, and the two
//!   are told apart by the **rule of thirds** - the outer thirds insert, the middle
//!   third merges. A foreign workspace and a foreign monitor are not a third and
//!   fourth kind of answer: they are the same two answers addressed to another row.

use crate::model::column::Column;
use crate::model::edge_scroll;
use crate::model::events::MouseButton;
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::width::ColumnWidth;

/// One column of a strip, as the layout has already computed it: where it sits along
/// the strip, how wide it actually is, and each of its windows with the top and height
/// the strip gave it. Nothing here is decided by this module - it only projects.
#[derive(Clone, Debug, PartialEq)]
pub struct StripColumn {
    pub x: f64,
    pub w: f64,
    /// `(id, top inside the column, height)`, top to bottom. A tabbed column reports
    /// exactly its visible tab: overview draws what is on screen, and the other tabs
    /// are not (presence reason 3).
    pub windows: Vec<(WindowId, f64, f64)>,
    /// **How many tabs the column holds**, and zero when it is not tabbed - so this is
    /// "is it tabbed, and how deep" in one number, with a column of one tab no more a
    /// special case here than anywhere else.
    ///
    /// Without it a tabbed column of three would be drawn exactly like a column of one,
    /// in the one place a person goes to be shown everything: `windows` above reports
    /// only the visible tab, and the tab strip is out while overview is up. This is the
    /// only place a hidden tab is visible other than above the focused column.
    pub tabs: usize,
    /// The column's own focused window, whose icon and title name the plate. `None`
    /// only for a column with no windows, which the strip never holds - so this draws
    /// an empty plate rather than a caller having to guard against a panic.
    pub head: Option<WindowId>,
    /// The name the user gave this column (`Column::name`), which outranks the window
    /// title on the plate when it is set.
    pub name: Option<String>,
}

/// One window's tile in the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub id: WindowId,
    /// What is drawn: a float's window cut to its row's view.
    pub rect: Rect,
    /// The whole window in the picture, cut or not (a strip tile's is its `rect`).
    pub full: Rect,
}

impl Tile {
    /// The part of the window `rect` shows, as fractions of the whole one.
    pub fn shown(&self) -> Rect {
        let (w, h) = (self.full.w.max(1.0), self.full.h.max(1.0));
        Rect::new((self.rect.x - self.full.x) / w, (self.rect.y - self.full.y) / h, self.rect.w / w, self.rect.h / h)
    }
}

/// One column of one row. Has no `Default` impl and is not built with
/// `..Default::default()` anywhere - there is no such call today, and there should
/// never be one: every field here is load-bearing, tests included.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub rect: Rect,
    pub tiles: Vec<Tile>,
    /// The column's tab count, carried through unscaled: a count is not a length, and
    /// the spines the overlay draws from it are a **sign, not a handle** - dragging in
    /// overview stays dragging a window, and no drop target is resolved against them.
    pub tabs: usize,
    /// The band `PLATE_H` tall at the top of `rect`, taken out of the tiles below it
    /// rather than drawn over them - never overlapped by a thumbnail.
    pub plate: Rect,
    /// Carried unscaled from [`StripColumn::head`].
    pub head: Option<WindowId>,
    /// Carried unscaled from [`StripColumn::name`].
    pub name: Option<String>,
}

/// One workspace of one monitor, as a row of the overview picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub monitor: MonitorId,
    pub workspace: usize,
    /// The workspace's 1-based number on its monitor, as the bar's pill spells it.
    pub number: usize,
    /// The name config gave the workspace, if any; the shell draws `number · name`.
    pub name: Option<String>,
    /// **Where a pointer is in this row**: the band - plate and copy, the monitor's whole
    /// width - cut to the monitor's own layout area. A row standing off the screen has no
    /// height here, so it cannot answer a press on the monitor above or below.
    pub rect: Rect,
    /// **The workspace as the screen shows it, at the canvas zoom** - niri's scaled copy.
    /// Never cut: the scale of the row is `view.h` over the layout area's height.
    pub view: Rect,
    pub columns: Vec<Cell>,
    /// **The workspace's floating layer above its strip**, bottom to top, each cut to `view`.
    /// Fixed against the strip's scroll and the row's pan: only the canvas and the zoom move it.
    pub floats: Vec<Tile>,
    /// **Screen pixels a drag has scrolled this row's strip by**, on top of the
    /// workspace's own scroll, and zero for every row that is not being dragged along
    /// (R-18). Negative when the drag pulled the strip's left end into view.
    ///
    /// Nothing in `src` reads it: the columns arrive already offset, which is the point
    /// - there is no second coordinate space for a renderer or a rule to keep in step
    /// with. It is here because a scrolled row is a **fact about the picture**, and the
    /// picture is what this model publishes and what its tests read; asserting that a
    /// row moved by inspecting where its columns ended up would be asserting the
    /// symptom. Do not treat it as load-bearing for drawing - it is not.
    pub pan: f64,
    /// **The keyboard's row**: the shown workspace of the monitor the keyboard addresses.
    /// Exactly one row in the whole picture carries it, and none while something is in
    /// hand - the keyboard's target is then the drag's, not a frame's.
    pub selected: bool,
    /// The focused column of the selected row, by index into `columns`. `None` on every
    /// other row, and on a selected row with no column to focus.
    pub focus: Option<usize>,
}

/// Where a drop lands. The four drop targets of issue `19` are these two shapes times
/// the `(monitor, workspace)` they name - a foreign workspace and a foreign monitor
/// differ from the home row in their address and in nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropTarget {
    /// A new column of the window's own, at seam `at` of that row's strip.
    Seam {
        monitor: MonitorId,
        workspace: usize,
        at: usize,
    },
    /// Into the body of an existing column - the middle third - at slot `at` of its windows
    /// (`0..=len`): the boundary nearest the pointer, the one the join hint is drawn on.
    Merge {
        monitor: MonitorId,
        workspace: usize,
        column: usize,
        at: usize,
    },
    /// Outside every row. The gesture is abandoned and the window goes back where it
    /// was lifted from.
    Nowhere,
}

impl DropTarget {
    /// The monitor the target is on; none for `Nowhere`.
    pub fn monitor(&self) -> Option<MonitorId> {
        match self {
            DropTarget::Seam { monitor, .. } | DropTarget::Merge { monitor, .. } => Some(*monitor),
            DropTarget::Nowhere => None,
        }
    }
}

/// Where a carry's drop would land: the strip, the floating layer, or the floating layer pinned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CarryTarget {
    Strip,
    Floating,
    Sticky,
}

impl CarryTarget {
    /// The right button: strip and floating layer swap; sticky goes to the strip.
    pub(crate) fn flipped(self) -> CarryTarget {
        match self {
            CarryTarget::Strip => CarryTarget::Floating,
            CarryTarget::Floating | CarryTarget::Sticky => CarryTarget::Strip,
        }
    }

    /// Aimed at a floating layer, sticky or not.
    pub(crate) fn floating(self) -> bool {
        self != CarryTarget::Strip
    }

    /// The middle button: strip or floating layer aim at sticky, sticky at the floating layer.
    pub(crate) fn pinned(self) -> CarryTarget {
        match self {
            CarryTarget::Sticky => CarryTarget::Floating,
            CarryTarget::Strip | CarryTarget::Floating => CarryTarget::Sticky,
        }
    }
}

/// What is in the user's hand: a window, or - since `docs/decisions/0002` - a whole
/// column, taken by its plate. Two shapes, not one struct with an optional column,
/// because a window's `width` and a column's `grab` mean nothing on the other one.
#[derive(Clone, Debug)]
pub(crate) enum Hand {
    Window {
        id: WindowId,
        /// The assigned width of the column the window **was**, when it was the whole
        /// of it. A window that came out of a shared column starts a new column at the
        /// default width, exactly as `column::expel` does.
        width: Option<ColumnWidth>,
    },
    /// **A whole column, carried.** No width is kept beside it: the gap it opens is
    /// projected afresh every move, against the row the pointer is over - which can change
    /// mid-drag, and takes its work area's own arithmetic with it when it does.
    Column {
        column: Column,
        /// Its visible windows with their places in the thumbnail, as fractions of it, laid out
        /// as the column lays them out (a tabbed column names its visible tab alone).
        parts: Vec<(WindowId, Rect)>,
    },
}

/// **The one carry**: what is in hand in either mode, where it came from, whether it is lifted,
/// its target, the grip and the place last held. The strip's drag frame and overview's pointer
/// both feed it (CONTEXT.md, *Drag frame*); lifted, it is on no strip.
#[derive(Clone, Debug)]
pub(crate) struct Carry {
    pub(crate) hand: Hand,
    /// Where it was lifted from, spelled as a drop target. A gesture that lands nowhere - or a
    /// session that closes with it still in hand - is applied to *this*, so there is one placing
    /// path and not a second undo path beside it. A strip carry is never put back: `Nowhere`.
    pub(crate) origin: DropTarget,
    pub(crate) lifted: bool,
    /// A column in hand is always aimed at the strip: right and middle presses do nothing to it
    /// ([`Carry::flip`], [`Carry::pin`]).
    pub(crate) target: CarryTarget,
    /// Where in the tile it was taken, as fractions of its width and height: what the thumbnail
    /// is held by.
    pub(crate) grip: (f64, f64),
    /// The place last held (a column's: the seam it last accepted, and where it was earned). The
    /// hint and the drop both read it, so the pointer must leave its zone by [`HOLD_PX`] to change it.
    pub(crate) aim: Option<Aim>,
    /// The window's frame at the drag frame's opening, which the lift is measured from; in overview,
    /// its tile at the lift.
    pub(crate) frame: Rect,
    /// Strip only: a float in hand starts aimed at the floating layer and is never lifted off a column.
    pub(crate) float: bool,
    /// Strip only: a float whose size left the one it was taken with is a border resize, none of
    /// the frame's business (no hint, no flip, no dimming, no drop).
    pub(crate) resizing: bool,
    /// Taken by overview's pointer, not the strip's drag frame: each feed sees only its own.
    pub(crate) in_overview: bool,
    /// A float taken in overview: the layer (monitor, workspace) and rectangle it was taken from. A
    /// put-back returns it there, and its thumbnail is its own stored size times the zoom.
    pub(crate) back: Option<(MonitorId, usize, Rect)>,
    /// A strip carry passed into overview by the session opening: what closing the session with it still
    /// in hand gives back. `None` for a carry that was overview's from the start.
    pub(crate) from_strip: Option<StripHold>,
}

/// What a carry had at the strip when the session took it: its frame there and the grip it was held by.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StripHold {
    pub(crate) frame: Rect,
    pub(crate) grip: (f64, f64),
}

impl Carry {
    fn of(hand: Hand, origin: DropTarget, lifted: bool, target: CarryTarget, grip: (f64, f64), frame: Rect, float: bool) -> Carry {
        Carry { hand, origin, lifted, target, grip, aim: None, frame, float, resizing: false, in_overview: false, back: None, from_strip: None }
    }

    /// The strip's carry passed into the session: overview's pointer holds it by the same grip, as the
    /// thumbnail `tile`. `back` is the float seat it left, if it was a float.
    pub(crate) fn pass_in(self, tile: Rect, back: Option<(MonitorId, usize, Rect)>) -> Carry {
        let hold = StripHold { frame: self.frame, grip: self.grip };
        Carry { in_overview: true, frame: tile, aim: None, from_strip: Some(hold), float: false, back, ..self }
    }

    /// The session closed with it in hand: the strip's again, by its frame and grip. Returns the float seat
    /// to put the layer back on - a float is its own real window again, a lifted tiled one stays hidden.
    pub(crate) fn pass_out(&mut self) -> Option<(MonitorId, usize, Rect)> {
        let hold = self.from_strip.take().expect("a carry passed in");
        let back = self.back.take();
        (self.in_overview, self.frame, self.grip, self.aim) = (false, hold.frame, hold.grip, None);
        (self.float, self.lifted) = (back.is_some(), back.is_none());
        back
    }

    /// A window taken in overview: lifted at once, aimed at the strip. `tile` is its rectangle on
    /// screen at the lift: where the thumbnail shrinks from, and what its size is taken from.
    pub(crate) fn window(id: WindowId, origin: DropTarget, width: Option<ColumnWidth>, grip: (f64, f64), tile: Rect) -> Carry {
        Carry { in_overview: true, ..Carry::of(Hand::Window { id, width }, origin, true, CarryTarget::Strip, grip, tile, false) }
    }

    /// A float taken in overview, lifted at once and aimed at `target`; `back` is where it came from.
    pub(crate) fn float(id: WindowId, back: (MonitorId, usize, Rect), target: CarryTarget, grip: (f64, f64), tile: Rect) -> Carry {
        Carry { target, back: Some(back), ..Carry::window(id, DropTarget::Nowhere, None, grip, tile) }
    }

    /// A column taken by its plate in overview.
    /// `frame` is the box of its windows on screen at the lift; `grip` the press point as fractions of it.
    pub(crate) fn column(column: Column, origin: DropTarget, grip: (f64, f64), frame: Rect, parts: Vec<(WindowId, Rect)>) -> Carry {
        Carry { in_overview: true, ..Carry::of(Hand::Column { column, parts }, origin, true, CarryTarget::Strip, grip, frame, false) }
    }

    /// Every window whose tile a drop flies into: the window, or a column's visible windows.
    pub(crate) fn flight_ids(&self) -> Vec<WindowId> {
        match &self.hand {
            Hand::Window { id, .. } => vec![*id],
            Hand::Column { parts, .. } => parts.iter().map(|(id, _)| *id).collect(),
        }
    }

    /// A strip window under an open drag frame, not lifted yet.
    pub(crate) fn frame(id: WindowId, frame: Rect, float: bool, sticky: bool) -> Carry {
        let target = match (float, sticky) {
            (true, true) => CarryTarget::Sticky,
            (true, false) => CarryTarget::Floating,
            _ => CarryTarget::Strip,
        };
        Carry::of(Hand::Window { id, width: None }, DropTarget::Nowhere, false, target, (0.5, 0.5), frame, float)
    }

    pub(crate) fn id(&self) -> Option<WindowId> {
        match self.hand {
            Hand::Window { id, .. } => Some(id),
            Hand::Column { .. } => None,
        }
    }

    pub(crate) fn is_column(&self) -> bool {
        matches!(self.hand, Hand::Column { .. })
    }

    /// Lifted off a column, or a float aimed at the strip: a window on no strip that a drop would insert.
    pub(crate) fn carried(&self) -> bool {
        self.lifted || (self.float && self.target == CarryTarget::Strip)
    }

    /// Carried and aimed at the strip: what the thumbnail shows and the drop flies.
    pub(crate) fn at_strip(&self) -> bool {
        self.carried() && self.target == CarryTarget::Strip
    }

    /// Lifted and aimed at the floating layer: the thumbnail grows back.
    pub(crate) fn at_floating(&self) -> bool {
        self.lifted && self.target.floating()
    }

    /// **The right button**: the target flips between the strip and the floating layer; from sticky
    /// it goes to the strip. Returns the target it left; `None` for a column, which has none.
    pub(crate) fn flip(&mut self) -> Option<CarryTarget> {
        if self.is_column() {
            return None;
        }
        let was = self.target;
        self.target = was.flipped();
        Some(was)
    }

    /// **The middle button**: strip or floating layer aim at sticky, sticky at the floating layer.
    /// Returns the target it left; `None` for a column.
    pub(crate) fn pin(&mut self) -> Option<CarryTarget> {
        if self.is_column() {
            return None;
        }
        let was = self.target;
        self.target = was.pinned();
        Some(was)
    }

    /// The pointer held `target`: outside every row there is no place to hold.
    pub(crate) fn hold(&mut self, target: DropTarget) {
        self.aim = (target != DropTarget::Nowhere).then_some(Aim { target, since: 0.0 });
    }
}

/// **A seam answered, and the position along the strip at which it was answered.**
///
/// `since` is what makes [`MOVE_PX`] a threshold at all, and it took a defect to learn
/// it: measuring instead from the standing seam's *own* drawn edge compares two things
/// that are already up to half a column apart the moment the seam is accepted, so the
/// gate stands open everywhere except within 16 px of that edge - which is exactly
/// where the answer could not change anyway. The threshold has to be travel *since the
/// last change*, and nothing else is one.
///
/// Along the strip, not across the screen: it carries the row's pan, so a row scrolling
/// under a motionless pointer earns a new answer exactly as a moving pointer does.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Aim {
    pub(crate) target: DropTarget,
    pub(crate) since: f64,
}

/// **A row being dragged along under the pointer** (R-18). One at a time, because one
/// drag is in flight at a time.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pan {
    pub(crate) monitor: MonitorId,
    pub(crate) workspace: usize,
    /// Screen px the strip has given up, never negative.
    pub(crate) offset: f64,
    /// How hard the pointer is pulling, `-1..=1`, and zero when it is out of the band.
    pub(crate) pull: f64,
    /// When the pointer entered the band, so the pause can be waited out.
    pub(crate) entered_ms: u64,
    /// The last tick, so the next one knows its own elapsed time.
    pub(crate) ticked_ms: u64,
}

/// **The canvas being carried by a drag held at the top or bottom edge.** One at a time,
/// like [`Pan`], and cleared with the drag.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scroll {
    pub(crate) monitor: MonitorId,
    /// Workspaces the canvas has travelled from the shown one, fractional, negative is up.
    pub(crate) shift: f64,
    /// `-1..=1` like [`Pan::pull`]; zero out of the bands.
    pub(crate) pull: f64,
    pub(crate) entered_ms: u64,
    pub(crate) ticked_ms: u64,
}

/// **niri's swipe tracker**: the pointer's last 150 ms, and the projected end point
/// `pos + v * THROW_S` of a release (deceleration 0.997 per ms).
pub(crate) const HISTORY_MS: u64 = 150;
pub const THROW_S: f64 = 0.3328;
/// A frame budget (ms) without touchpad input is the finger lifting.
pub const TOUCH_QUIET_MS: u64 = 48;

#[derive(Debug, Default)]
pub(crate) struct Tracker(Vec<(u64, (f64, f64))>);

impl Tracker {
    pub(crate) fn push(&mut self, at_ms: u64, at: (f64, f64)) {
        self.0.retain(|(t, _)| t + HISTORY_MS >= at_ms);
        self.0.push((at_ms, at));
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Px per second at a release at `now`: the travel over the history, spread over the time since
    /// its first sample, so a pause before letting go slows it. Nothing recent is no speed.
    pub(crate) fn velocity(&self, now: u64) -> (f64, f64) {
        let mut recent = self.0.iter().filter(|(t, _)| t + HISTORY_MS >= now);
        let (Some(&(t0, a)), Some(&(_, b))) = (recent.next(), self.0.last()) else {
            return (0.0, 0.0);
        };
        let s = now.saturating_sub(t0).max(1) as f64 / 1000.0;
        ((b.0 - a.0) / s, (b.1 - a.1) / s)
    }
}

/// **What a released grab leaves for the shell to glide**: the model has already rested at its snapped
/// camera; the picture is still where the pointer let go, `residual` px short of it (negative: the
/// rest lies ahead), moving at `velocity` px/s. Vertical: the canvas, `pitch` px per workspace.
/// Sideways: the row `workspace`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Throw {
    pub vertical: bool,
    pub workspace: usize,
    pub pitch: f64,
    pub residual: f64,
    pub velocity: f64,
    /// A wheel notch moved the rest of a move already in flight: a glide on the same axis keeps its
    /// speed and aims at the new rest, instead of a new glide starting. The model says so.
    pub retarget: bool,
}

/// The glide of a [`Throw`]: a spring from the residual to nothing, started with the release velocity.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    throw: Throw,
    spring: crate::model::spring::Spring<1>,
    tuning: (f32, f32),
}

impl Glide {
    /// `None` for overview motion off (the caller passes no tuning): the rest is the whole move.
    pub fn start(throw: Throw, tuning: Option<(f32, f32)>) -> Option<Glide> {
        let tuning = tuning?;
        let spring = crate::model::spring::Spring::with_velocity(
            [throw.residual as f32],
            [0.0],
            [throw.velocity as f32],
            tuning,
        );
        Some(Glide { throw, spring, tuning })
    }

    pub fn same_axis(&self, other: &Throw) -> bool {
        (self.throw.vertical, self.throw.workspace) == (other.vertical, other.workspace)
    }

    /// A wheel notch moved the rest `residual` px: the picture stays where it is and keeps its speed.
    pub fn retarget(&mut self, residual: f64) {
        let pos = self.spring.pos()[0] + residual as f32;
        self.spring = crate::model::spring::Spring::with_velocity([pos], [0.0], self.spring.velocity(), self.tuning);
    }

    pub fn step(&mut self, dt: f32) {
        self.spring.step(dt);
    }

    pub fn settled(&self) -> bool {
        self.spring.settled()
    }

    /// The camera on screen now: `rest` shifted by what is left of the throw.
    pub fn camera(&self, rest: &Camera) -> Camera {
        let left = f64::from(self.spring.pos()[0]);
        let mut c = rest.clone();
        if self.throw.vertical {
            c.shift += left / self.throw.pitch;
        } else {
            c.pan = Some((self.throw.workspace, left));
        }
        c
    }
}

/// The axis a grab-to-pan locked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Axis {
    Horizontal,
    Vertical,
}

/// The session. overview draws the model, it does not hold a second copy of it.
#[derive(Debug, Default)]
pub(crate) struct Session {
    pub(crate) open: bool,
    /// The focus the session opened with. The real foreground changes on exit and only
    /// if this moved - entering and leaving without changes must cost nothing.
    pub(crate) entry_focus: Option<WindowId>,
    /// The row the drag is scrolling, if any. Cleared when the carry is taken or ends: a scroll that
    /// outlived its drag would be a position overview has never had and does not want.
    pub(crate) pan: Option<Pan>,
    /// The standing `pan` is a zoom's, the camera's alone: it never folds into the strip's own scroll
    /// (a grab takes it over and clears this).
    pub(crate) lens: bool,
    /// The canvas the drag is carrying up or down, if any. Settled on the nearest
    /// workspace when the hand empties.
    pub(crate) scroll: Option<Scroll>,
    /// A grab-to-pan whose axis has locked: `(axis, row it moves)`. Cleared on release.
    pub(crate) grab: Option<(Axis, MonitorId, usize)>,
    /// The right or middle button standing down on the overlay, and where it went down.
    pub(crate) button_pan: Option<(MouseButton, (f64, f64))>,
    /// The pin each dropped window's last landing wants: requested once, when the session closes,
    /// where it differs from what is observed.
    pub(crate) pins: std::collections::BTreeMap<WindowId, bool>,
    /// Real windows a strip carry passed into this session: hidden since the lift, shown by the
    /// closing episode that places them. A carry passed back out leaves the list.
    pub(crate) passed_in: Vec<WindowId>,
    /// Passed-in windows whose drag the session settled (drop, `Esc`, close): a later button-up or move
    /// loop's end for them, even after the session closed, changes nothing. A new drag of the window clears it.
    pub(crate) late_ends: Vec<WindowId>,
    /// The pointer's recent moves while grabbing, for the release velocity.
    pub(crate) track: Tracker,
    /// The camera was taken over mid-glide (`OverviewCaught`): the canvas and row stand where the
    /// picture was, off any rest, until the next release settles them.
    pub(crate) caught: bool,
    /// Where the grab's axis stood when it locked: `(canvas shift, row pan)`, which it moves from.
    pub(crate) base: (f64, f64),
    /// Where the pointer was last seen. A tick carries a time and nothing else, and the
    /// pull has to be re-read from somewhere.
    pub(crate) at: (f64, f64),
    /// **The canvas zoom of this session**, set when it opens and moved by the zoom
    /// steps. Meaningless while the session is closed.
    pub(crate) zoom: f64,
    /// A touchpad's finger on the canvas: its travel in px and when it last moved.
    pub(crate) touch: Option<(f64, u64)>,
    /// Where the pointer was when the session opened, and whether it has since travelled
    /// [`MOVE_PX`]: a load's landing hold is armed only then.
    pub(crate) from: (f64, f64),
    pub(crate) armed: bool,
    /// The landing hold running: its target and since when; and what was last published.
    pub(crate) landing: Option<(LandKey, u64)>,
    /// Monitors whose surface is still carrying the closing camera move, and whether
    /// that move has arrived. The surface hides when the move has *and* no curtain is up.
    pub(crate) closing: std::collections::BTreeMap<MonitorId, bool>,
    pub(crate) shown: Option<LandView>,
}

/// **niri's own numbers** (`src/layout/monitor.rs`, `mod.rs`): the zoom overview opens
/// at, and the gap between two workspaces as a share of the screen's height.
pub const ZOOM: f64 = 0.5;
pub const WORKSPACE_GAP: f64 = 0.1;
/// One zoom step, as a factor; and the zoom at which a
/// step in stops being overview and lands on the strip.
pub const ZOOM_STEP: f64 = 1.25;
pub const ZOOM_CLOSE: f64 = 0.9;

/// **The lowest zoom of a monitor**: the largest at which all ten rows (plate, copy and the
/// gap between rows each) fit `work_h`. Ten bands and nine gaps: `h*z*(10 + 0.9) + 10*PLATE_H = h`.
pub fn zoom_min(work_h: f64) -> f64 {
    ((work_h - 10.0 * PLATE_H) / (work_h * (10.0 + 9.0 * WORKSPACE_GAP))).max(0.01)
}

/// **The zoom bar's top end** (niri's ceiling for the overview zoom), below [`ZOOM_CLOSE`].
pub const ZOOM_BAR_MAX: f64 = 0.75;
pub const BAR_W: f64 = 14.0;
pub const BAR_THUMB_H: f64 = 28.0;
const BAR_EDGE: f64 = 6.0;

/// **The zoom bar of one monitor**: a slim vertical track at the right edge of its overview
/// area, and the thumb on it. A region of the picture like any other: the model publishes it
/// and resolves presses on it; the shell only draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomBar {
    pub track: Rect,
    pub thumb: Rect,
}

/// The track: the middle half of the area's height, `BAR_EDGE` in from its right edge.
pub fn bar_track(work: Rect) -> Rect {
    Rect::new(work.right() - BAR_EDGE - BAR_W, work.y + work.h / 4.0, BAR_W, work.h / 2.0)
}

/// The bar at `zoom`: logarithmic between the monitor's lowest zoom (bottom) and
/// [`ZOOM_BAR_MAX`] (top); a zoom past either end sits at the end.
pub fn zoom_bar(work: Rect, zoom: f64) -> ZoomBar {
    let (track, low) = (bar_track(work), zoom_min(work.h));
    let t = ((zoom.clamp(low, ZOOM_BAR_MAX) / low).ln() / (ZOOM_BAR_MAX / low).ln()).clamp(0.0, 1.0);
    let y = track.bottom() - BAR_THUMB_H - t * (track.h - BAR_THUMB_H);
    ZoomBar { track, thumb: Rect::new(track.x, y, track.w, BAR_THUMB_H) }
}

/// The zoom whose thumb is centred at `y`: the inverse of [`zoom_bar`].
pub fn bar_zoom(work: Rect, y: f64) -> f64 {
    let (track, low) = (bar_track(work), zoom_min(work.h));
    let t = ((track.bottom() - BAR_THUMB_H / 2.0 - y) / (track.h - BAR_THUMB_H)).clamp(0.0, 1.0);
    low * (ZOOM_BAR_MAX / low).powf(t)
}

/// **What the picture is drawn through**: the canvas zoom, the workspace standing at the
/// centre, and every workspace's own scroll along its strip (missing ones are zero).
#[derive(Clone, Copy, Debug)]
pub struct Canvas<'a> {
    pub zoom: f64,
    pub shown: usize,
    /// Workspaces the canvas is carried off `shown` by an edge scroll; fractional.
    pub shift: f64,
    pub offsets: &'a [f64],
}

/// **The camera**: everything [`picture`] takes besides the columns themselves. Scrolling,
/// panning and zooming change only this; the shell keeps the [`Standing`] picture and
/// draws it through each new camera, so a scroll never rebuilds the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    pub zoom: f64,
    pub shown: usize,
    pub shift: f64,
    pub offsets: Vec<f64>,
    pub pan: Option<(usize, f64)>,
    pub selected: Option<(usize, Option<usize>)>,
}

impl Camera {
    /// **This camera at `zoom`, the point of the picture under `at` held still.** The canvas
    /// position moves (clamped to the first and last workspace) and the row under `at` is panned
    /// (the camera-only `pan`, never the strip's own scroll), read off the picture's own
    /// arithmetic ([`picture`]); [`Standing::refit`] holds the pan to the strip's room.
    pub fn refit(&self, zoom: f64, work: Rect, at: (f64, f64)) -> Camera {
        let (z0, z1) = (self.zoom.max(zoom_min(work.h)), zoom.max(zoom_min(work.h)));
        let step = |z: f64| work.h * z * (1.0 + WORKSPACE_GAP) + PLATE_H;
        let top = |z: f64| work.y + work.h * (1.0 - z) / 2.0 - PLATE_H;
        let shown = self.shown as f64;
        let pos = shown + self.shift;
        let last = self.offsets.len() as f64 - 1.0;
        // The point's workspace and its height inside it, in unscaled px - the plate band does
        // not scale, so the height is read off the row's own top, as `picture` lays it out.
        let ws = (pos + (at.1 - top(z0)) / step(z0)).floor().clamp(0.0, last.max(0.0));
        let v = (at.1 - top(z0) - (ws - pos) * step(z0) - PLATE_H) / z0;
        let mut out = self.clone();
        out.zoom = zoom;
        let pos1 = ws - (at.1 - top(z1) - PLATE_H - v * z1) / step(z1);
        out.shift = (pos1 - shown).clamp(-shown, (last - shown).max(-shown));
        if let Some(off) = self.offsets.get(ws as usize) {
            // A row's left edge is `x0 - offset*z - pan`; the strip x under `at` is what stays.
            let x0 = |z: f64| work.x + work.w * (1.0 - z) / 2.0;
            let pan0 = self.pan.filter(|p| p.0 == ws as usize).map_or(0.0, |p| p.1);
            let strip_x = (at.0 - (x0(z0) - off * z0 - pan0)) / z0;
            out.pan = Some((ws as usize, x0(z1) - off * z1 - (at.0 - strip_x * z1)));
        }
        out
    }
}

/// **One camera move** (the overview open/close knobs): a progress spring carries the camera
/// from `from` to `to`, and the backdrop and chrome fade from `fade_from` to `fade_to` with
/// it. Going in and coming out are the same move read in two directions, and a reversal is
/// [`CameraMove::reverse`]: the same spring, aimed back from where it stands and how fast it goes.
pub struct CameraMove {
    from: Camera,
    to: Camera,
    fade_from: f32,
    fade_to: f32,
    /// Progress in thousandths, so the spring's pixel-sized rest threshold means 0.0005.
    progress: crate::model::spring::Spring<1>,
}

impl CameraMove {
    /// `tuning` `None` is overview motion off: the move is over before it starts.
    pub fn new(from: Camera, to: Camera, fade_from: f32, fade_to: f32, tuning: Option<(f32, f32)>) -> Self {
        let mut progress = crate::model::spring::Spring::launched([0.0], [1000.0], tuning.unwrap_or_default());
        if tuning.is_none() {
            progress.snap([1000.0]);
        }
        CameraMove { from, to, fade_from, fade_to, progress }
    }

    pub fn step(&mut self, dt: f32) {
        self.progress.step(dt);
    }

    pub fn settled(&self) -> bool {
        self.progress.settled()
    }

    /// Whether this is the move that brings the backdrop in (overview opening).
    pub fn coming_out(&self) -> bool {
        self.fade_to == 1.0
    }

    /// The move's end changes mid-flight: it goes on to the new camera **from where it
    /// stands**. The camera is `lerp(from, to, p)`; the start is re-solved so that the same
    /// `p` gives the same camera against the new end, so nothing jumps (audit F-OVR-6).
    pub fn retarget_end(&mut self, to: Camera) {
        let p = self.progress_fraction();
        if p >= 1.0 - 1e-6 || p <= -1.0 + 1e-6 {
            self.from = self.camera();
            self.to = to;
            return;
        }
        let now = self.camera();
        let back = |c: f64, t: f64| (c - p * t) / (1.0 - p);
        let at = back(now.shown as f64 + now.shift, to.shown as f64 + to.shift);
        let shown = at.floor().max(0.0);
        let offsets = (0..to.offsets.len())
            .map(|i| back(now.offsets.get(i).copied().unwrap_or(0.0), to.offsets[i]))
            .collect();
        let pan = match (now.pan, to.pan) {
            (Some((w, c)), Some((tw, t))) if w == tw => Some((w, back(c, t))),
            (now_pan, _) => now_pan,
        };
        self.from = Camera { zoom: back(now.zoom, to.zoom), shown: shown as usize, shift: at - shown, offsets, pan, selected: None };
        self.to = to;
    }

    /// Below 0 is a reversal's momentum.
    fn progress_fraction(&self) -> f64 {
        if self.settled() { 1.0 } else { (self.progress.pos()[0] / 1000.0).clamp(-0.5, 1.0) as f64 }
    }

    pub fn fade(&self) -> f32 {
        let p = self.progress_fraction() as f32;
        (self.fade_from + (self.fade_to - self.fade_from) * p).clamp(0.0, 1.0)
    }

    /// The camera is linear in progress: zoom, the canvas position (`shown + shift`, so the
    /// canvas travels to the target row as one monotone move), every row's scroll and the one
    /// panned row's pan (a row missing from either end counts as unpanned there).
    pub fn camera(&self) -> Camera {
        if self.settled() {
            return self.to.clone();
        }
        let (p, (from, to)) = (self.progress_fraction(), (&self.from, &self.to));
        let lerp = |a: f64, b: f64| a + (b - a) * p;
        let at = lerp(from.shown as f64 + from.shift, to.shown as f64 + to.shift);
        let shown = at.round().max(0.0);
        let offsets = (0..to.offsets.len())
            .map(|i| lerp(from.offsets.get(i).copied().unwrap_or(0.0), to.offsets[i]))
            .collect();
        let pan = match (from.pan, to.pan) {
            (None, None) => None,
            (a, b) => {
                let ws = b.or(a).map_or(0, |p| p.0);
                let of = |c: Option<(usize, f64)>| c.filter(|c| c.0 == ws).map_or(0.0, |c| c.1);
                Some((ws, lerp(of(a), of(b))))
            }
        };
        Camera { zoom: lerp(from.zoom, to.zoom), shown: shown as usize, shift: at - shown, offsets, pan, selected: None }
    }

    /// How far a move goes, in a unit the zoom, the canvas position and the strips' scroll share
    /// well enough to scale a velocity by: the zoom span, the workspaces crossed, a thousand px.
    fn span(&self) -> f64 {
        let (a, b) = (&self.from, &self.to);
        let scroll = a.offsets.iter().zip(&b.offsets).map(|(x, y)| (x - y).abs()).fold(0.0, f64::max);
        (a.zoom - b.zoom).abs() + ((a.shown as f64 + a.shift) - (b.shown as f64 + b.shift)).abs() + scroll / 1000.0
    }

    /// Turn around: aim at `to` from the camera and fade this move stands at now. The
    /// velocity carries, scaled by the ratio of the two spans and reversed - the camera
    /// goes on a moment the way it was going, then comes back.
    pub fn reverse(&self, to: Camera, fade_to: f32, tuning: Option<(f32, f32)>) -> CameraMove {
        let from = self.camera();
        let mut back = CameraMove::new(from, to, self.fade(), fade_to, tuning);
        let (old, new) = (self.span(), back.span());
        if tuning.is_some() && new > 1e-3 {
            let v = -self.progress.velocity()[0] * (old / new).min(4.0) as f32;
            back.progress = crate::model::spring::Spring::with_velocity([0.0], [1000.0], [v], tuning.unwrap_or_default());
        }
        back
    }
}

/// **The standing picture of one monitor**: the columns of every workspace and their names
/// (what a drag has in hand is already out of the columns). It
/// changes only when the layout does; [`Standing::rows`] is the one arithmetic that
/// turns it and a [`Camera`] into rows, for the model and for the shell alike.
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub monitor: MonitorId,
    pub work: Rect,
    pub spaces: Vec<Vec<StripColumn>>,
    pub names: Vec<Option<String>>,
    /// Every workspace's floats as `(window, stored rectangle)`, bottom to top (id order, the
    /// layer's focused float last). Overview-only: the strip's relayout never reads them.
    pub floats: Vec<Vec<(WindowId, Rect)>>,
    /// The windows whose drop is still flying in: their slots stand, their tiles are not drawn yet.
    pub hidden: Vec<WindowId>,
}

impl Standing {
    /// [`Camera::refit`] with the row's camera pan held to the strip's room ([`pan_span`]): a zoom
    /// moves the camera, never past the strip's own ends.
    pub fn refit(&self, camera: &Camera, zoom: f64, at: (f64, f64)) -> Camera {
        let mut out = camera.refit(zoom, self.work, at);
        if let Some((ws, p)) = out.pan {
            if let Some(row) = self.rows(&out).get(ws) {
                let (lo, hi) = pan_span(row);
                out.pan = Some((ws, p.clamp(lo, hi)));
            }
        }
        out
    }

    pub fn rows(&self, camera: &Camera) -> Vec<Row> {
        self.picture_of(camera, None)
    }

    /// Row `workspace` of [`Standing::rows`] alone, without building the others;
    /// `None` when there is no picture.
    pub fn row(&self, camera: &Camera, workspace: usize) -> Option<Row> {
        self.picture_of(camera, Some(workspace)).pop()
    }

    fn picture_of(&self, camera: &Camera, only: Option<usize>) -> Vec<Row> {
        let canvas = Canvas { zoom: camera.zoom, shown: camera.shown, shift: camera.shift, offsets: &camera.offsets };
        let mut rows = picture_rows(self.monitor, self.work, &self.spaces, canvas, camera.pan, camera.selected, only);
        for r in &mut rows {
            r.name = self.names.get(r.workspace).cloned().flatten();
            r.columns.iter_mut().for_each(|c| c.tiles.retain(|t| !self.hidden.contains(&t.id)));
            // A float is its stored rectangle relative to the work area, times the row's zoom,
            // onto the row's `view`, cut to it; the strip's scroll and the row's pan never reach it.
            let z = r.view.h / self.work.h;
            let view = r.view;
            r.floats = self.floats.get(r.workspace).into_iter().flatten().filter(|(id, _)| !self.hidden.contains(id)).filter_map(|(id, f)| {
                let at = Rect::from_edges(
                    view.x + (f.x - self.work.x) * z,
                    view.y + (f.y - self.work.y) * z,
                    view.x + (f.right() - self.work.x) * z,
                    view.y + (f.bottom() - self.work.y) * z,
                );
                at.intersection(&view).map(|rect| Tile { id: *id, rect, full: at })
            }).collect();
        }
        rows
    }
}

/// niri's rubber band (stiffness 1, limit 0.5): `0` at `0`, towards `0.5` and never there.
pub fn rubber_band(x: f64) -> f64 {
    const LIMIT: f64 = 0.5;
    (1.0 - 1.0 / (x / LIMIT + 1.0)) * LIMIT
}

/// **The dragged window's tile**, as a pure function of its slot, where the press landed
/// and where the pointer is. Before the lift (travel under `LIFT_PX`; latched by `lifted`)
/// it follows the pointer on the rubber band inside its slot; after, the grab point stays
/// under the pointer. Returns the rectangle and whether it is lifted.
pub fn drag_tile(tile: Rect, press: (f64, f64), at: (f64, f64), lifted: bool) -> (Rect, bool) {
    let (dx, dy) = (at.0 - press.0, at.1 - press.1);
    let d = dx.hypot(dy);
    let lift = crate::model::layout::LIFT_PX;
    if lifted || crate::model::layout::lifts(d) {
        return (Rect::new(tile.x + dx, tile.y + dy, tile.w, tile.h), true);
    }
    let k = if d == 0.0 { 0.0 } else { lift * rubber_band(d / lift) / d };
    (Rect::new(tile.x + dx * k, tile.y + dy * k, tile.w, tile.h), false)
}

/// The plate's height, logical px, unscaled with the row - a caption is not a
/// miniature of a caption, the same reasoning as `MARKER_W` beside it and as `ICON_PX`
/// / `SPINE_H` in the shell.
pub const PLATE_H: f64 = 22.0;

/// The picture at niri's own zoom with the first workspace shown and nothing scrolled -
/// what the drop rule's own tests draw.
pub fn rows(monitor: MonitorId, work: Rect, spaces: &[Vec<StripColumn>]) -> Vec<Row> {
    let canvas = Canvas { zoom: ZOOM, shown: 0, shift: 0.0, offsets: &[] };
    picture(monitor, work, spaces, canvas, None, None)
}

/// **The picture of one monitor: niri's zoomed-out canvas**
/// (`.scratch/niri-overview/spec.md`). Every workspace is the layout area at the canvas
/// zoom, centred across; the shown one is centred down the screen and the others stand
/// above and below it, [`WORKSPACE_GAP`] of the screen's height apart. A window's place
/// in its workspace is its place on screen times the zoom, so each strip keeps its own
/// scroll and a column past the screen's edge shows beside the copy.
///
/// The plate stands **above** the copy, `PLATE_H` unscaled (ADR 0002), so the tiles are
/// exactly the screen times the zoom - the same arithmetic as [`zoomed`]. `Cell::rect`
/// spans plate and tiles both: `resolve()` and the hint read it and neither
/// should have to learn about the band.
///
/// What only a session knows rides in: one row scrolled by a drag (`pan`,
/// `(workspace, screen px)`) and the keyboard's row and column (`selected`).
pub fn picture(
    monitor: MonitorId,
    work: Rect,
    spaces: &[Vec<StripColumn>],
    canvas: Canvas,
    pan: Option<(usize, f64)>,
    selected: Option<(usize, Option<usize>)>,
) -> Vec<Row> {
    picture_rows(monitor, work, spaces, canvas, pan, selected, None)
}

/// [`picture`], optionally only the row of one workspace (the layout is still every row's).
fn picture_rows(
    monitor: MonitorId,
    work: Rect,
    spaces: &[Vec<StripColumn>],
    canvas: Canvas,
    pan: Option<(usize, f64)>,
    selected: Option<(usize, Option<usize>)>,
    only: Option<usize>,
) -> Vec<Row> {
    if spaces.is_empty() || work.h <= 0.0 {
        return Vec::new();
    }
    let z = canvas.zoom.max(zoom_min(work.h));
    let (view_w, view_h) = (work.w * z, work.h * z);
    let band = view_h + PLATE_H;
    let step = band + work.h * WORKSPACE_GAP * z;
    let x0 = work.x + (work.w - view_w) / 2.0;
    let y0 = work.y + (work.h - view_h) / 2.0 - PLATE_H - (canvas.shown as f64 + canvas.shift) * step;
    // **At the lowest zoom the whole stack stands on the screen, centred**; one zoom step above it the
    // shown row is centred as ever, and in between the two blend, so a zoom never snaps.
    let low = zoom_min(work.h);
    let t = ((low * ZOOM_STEP - z) / (low * (ZOOM_STEP - 1.0))).clamp(0.0, 1.0);
    let stack_y = work.y + (work.h - ((spaces.len() - 1) as f64 * step + band)) / 2.0;
    let y0 = y0 + (stack_y - y0) * t;
    spaces
        .iter()
        .enumerate()
        .filter(|(workspace, _)| only.is_none_or(|o| o == *workspace))
        .map(|(workspace, cols)| {
            let y = y0 + workspace as f64 * step;
            let cut = |v: f64| v.clamp(work.y, work.bottom());
            let (top, bottom) = (cut(y), cut(y + band));
            let sel = selected.filter(|(ws, _)| *ws == workspace);
            let pan = pan.filter(|(ws, _)| *ws == workspace).map_or(0.0, |(_, p)| p);
            let left = x0 - canvas.offsets.get(workspace).copied().unwrap_or(0.0) * z - pan;
            Row {
                monitor,
                workspace,
                number: workspace + 1,
                name: None, // filled by the layout, which owns the names
                rect: Rect::new(work.x, top, work.w, bottom - top),
                view: Rect::new(x0, y + PLATE_H, view_w, view_h),
                pan,
                floats: Vec::new(), // filled by `Standing`, which owns them
                selected: sel.is_some(),
                focus: sel.and_then(|(_, f)| f).filter(|f| *f < cols.len()),
                columns: cols.iter().map(|c| cell_of(c, left + c.x * z, y, c.w * z, band, z)).collect(),
            }
        })
        .collect()
}

/// One column as a cell at `(x, y)`, `w` wide and `h` tall, its windows scaled by `s`. A
/// row too short to hold a plate draws the plate and no tiles, rather than tiles of
/// negative height (R-03).
fn cell_of(c: &StripColumn, x: f64, y: f64, w: f64, h: f64, s: f64) -> Cell {
    Cell {
        rect: Rect::new(x, y, w, h),
        tabs: c.tabs,
        plate: Rect::new(x, y, w, PLATE_H),
        head: c.head,
        name: c.name.clone(),
        tiles: if h <= PLATE_H {
            Vec::new()
        } else {
            c.windows
                .iter()
                .map(|(id, top, wh)| {
                    let rect = Rect::new(x, y + PLATE_H + top * s, w, wh * s);
                    Tile { id: *id, rect, full: rect }
                })
                .collect()
        },
    }
}

/// The column of a zoomed row whose cell the point is over, by position along the row.
pub fn column_at(row: &Row, at: (f64, f64)) -> Option<usize> {
    if !row.rect.holds(at) {
        return None;
    }
    row.columns.iter().position(|c| at.0 >= c.rect.x && at.0 < c.rect.right())
}

/// How far, in **screen** px, the pointer has to go past the border of the place last held before
/// a window carry's drop place changes. niri-shaped: the same hold in the strip and in overview.
pub const HOLD_PX: f64 = 20.0;

/// The narrowest a column's join zone gets, in screen px, while a seam is held and shrinks it by
/// [`HOLD_PX`] on each side: below that the column would have no join zone at all.
pub const JOIN_MIN_PX: f64 = 10.0;

/// **The one drop rule for a carried window**, the strip's: on the rows of the carry's camera
/// (`Layout::project`), the pointer in screen px and the place last held, the row under the pointer
/// and in it a join (the middle third of a column, at the slot [`join_slot`] names) or the seam the
/// strip's rule names (the column midpoints; a gap's midpoint included). `held` stays - row, column
/// and slot - until the pointer is [`HOLD_PX`] on screen past its border, at any zoom. Outside every
/// row: `Nowhere`.
pub fn aim_window(rows: &[Row], at: (f64, f64), held: Option<DropTarget>) -> DropTarget {
    // The held row stays until the pointer is `HOLD_PX` outside its rectangle, borders included.
    let held_row = held.and_then(|h| match h {
        DropTarget::Seam { monitor, workspace, .. } | DropTarget::Merge { monitor, workspace, .. } => rows
            .iter()
            .find(|r| (r.monitor, r.workspace) == (monitor, workspace))
            .filter(|r| Rect::from_edges(r.rect.x - HOLD_PX, r.rect.y - HOLD_PX, r.rect.right() + HOLD_PX, r.rect.bottom() + HOLD_PX).holds(at)),
        DropTarget::Nowhere => None,
    });
    let Some(row) = held_row.or_else(|| rows.iter().find(|r| r.rect.holds(at))) else {
        return DropTarget::Nowhere;
    };
    let (monitor, workspace) = (row.monitor, row.workspace);
    let held = held.and_then(|h| match h {
        DropTarget::Seam { monitor: m, workspace: w, .. } if (m, w) == (monitor, workspace) => Some(None),
        DropTarget::Merge { monitor: m, workspace: w, column, at } if (m, w) == (monitor, workspace) => Some(Some((column, at))),
        _ => None,
    });
    // The join zone of column `i`, grown (a join is held) or shrunk (a seam is held) by `grow`.
    let in_zone = |c: &Cell, grow: f64| at.0 >= c.rect.x + c.rect.w / 3.0 - grow && at.0 < c.rect.x + c.rect.w * 2.0 / 3.0 + grow;
    // The shrink stops where the zone would be narrower than `JOIN_MIN_PX`: a narrow column stays joinable.
    let shrink = |c: &Cell| -HOLD_PX.min((c.rect.w / 3.0 - JOIN_MIN_PX) / 2.0).max(0.0);
    let over = match held {
        Some(Some((i, _))) if row.columns.get(i).is_some_and(|c| in_zone(c, HOLD_PX)) => Some(i),
        Some(None) => row.columns.iter().position(|c| in_zone(c, shrink(c))),
        _ => row.columns.iter().position(|c| in_zone(c, 0.0)),
    };
    let Some(i) = over else {
        let seam = row.columns.iter().take_while(|c| c.rect.x + c.rect.w / 2.0 < at.0).count();
        return DropTarget::Seam { monitor, workspace, at: seam };
    };
    let (spans, own) = cell_spans(&row.columns[i]);
    let mut slot = join_slot(&spans, own, at.1);
    // The held slot stays until another edge is nearer by twice the margin.
    if let Some((_, s)) = held.flatten().filter(|(c, _)| *c == i) {
        let edges = join_edges(&spans, own);
        if s < edges.len() && (edges[s].0 - at.1).abs() <= (edges[slot].0 - at.1).abs() + 2.0 * HOLD_PX {
            slot = s;
        }
    }
    DropTarget::Merge { monitor, workspace, column: i, at: slot }
}

/// Which window the point is on, if any: a float above the strip first. **Click resolves to "focus this window and
/// close"**. The keyboard's frame ([`Row::selected`]) is not a second selection: it is
/// the model's own focus, drawn, and a click moves it exactly as it always moved focus.
pub fn window_at(rows: &[Row], at: (f64, f64)) -> Option<WindowId> {
    float_at(rows, at).or_else(|| strip_window_at(rows, at))
}

/// [`window_at`] without the floats: what the strip under the point holds, for what resolves against the strip.
pub fn strip_window_at(rows: &[Row], at: (f64, f64)) -> Option<WindowId> {
    let row = rows.iter().find(|r| r.rect.holds(at))?;
    row.columns.iter().flat_map(|c| c.tiles.iter()).find(|t| t.rect.holds(at)).map(|t| t.id)
}

/// The topmost float tile under the point: a row's floats sit above its plates and strip, drawn bottom to top.
pub fn float_at(rows: &[Row], at: (f64, f64)) -> Option<WindowId> {
    rows.iter().find(|r| r.rect.holds(at))?.floats.iter().rev().find(|t| t.rect.holds(at)).map(|t| t.id)
}

/// Which column's plate the point is on, if any - the handle a column drag takes hold
/// of. Uses the same half-open [`holds`] every other hit test here uses, so a point on
/// the boundary between a plate and the tile under it belongs to exactly one of them.
pub fn plate_at(rows: &[Row], at: (f64, f64)) -> Option<(MonitorId, usize, usize)> {
    let row = rows.iter().find(|r| r.rect.holds(at))?;
    row.columns
        .iter()
        .position(|c| c.plate.holds(at))
        .map(|i| (row.monitor, row.workspace, i))
}

/// **The landing seam for a column drag** - Chromium's minimum-slide rule
/// (`docs/agents/knowledge/drag-reorder-mechanics.md` §2, `dragging_tabs_session.cc`):
/// of every candidate index, the one whose left edge is nearest `want_left`. Candidate
/// `k < n` is `columns[k].rect.x`; candidate `n` - past the last column - is
/// `columns[n-1].rect.right()`; an empty row's only candidate is `row.rect.x`.
///
/// `rows` is the picture **without** the held column - it left its strip the moment it
/// was picked up (R-06) - so the candidate geometry never contains the gap the answer
/// itself opens. That is what makes the metric monotonic in the cursor's x, and it is a
/// claim about the *rule*, not about the answer: a midpoint test resolved against a
/// picture the answer itself moved can flip back and forth for ever, and this cannot.
/// Two candidates a pixel apart in merit still swap on a pixel of jitter - that is
/// [`MOVE_PX`]'s job in [`crate::model::layout::Layout::overview_aim`], not this one's.
pub fn seam_for_column(rows: &[Row], monitor: MonitorId, workspace: usize, want_left: f64) -> Option<usize> {
    let row = rows.iter().find(|r| r.monitor == monitor && r.workspace == workspace)?;
    let left_of = |k: usize| seam_left_in(row, k);
    (0..=row.columns.len())
        .min_by(|&a, &b| (left_of(a) - want_left).abs().total_cmp(&(left_of(b) - want_left).abs()))
}

/// **Where seam `at` of one row is actually drawn**, in the row's own (screen)
/// coordinates - the same quantity [`seam_for_column`] picks the nearest of. Exposed so
/// [`crate::model::layout::Layout::overview_aim`] can measure a held drag's threshold
/// against how far *this* has moved, and not against how far the cursor has: an
/// edge-pan slides every candidate under a cursor that never moves, and a cursor-only
/// delta would never see it, while this, read fresh off the picture on every move, does.
pub fn seam_left(rows: &[Row], monitor: MonitorId, workspace: usize, at: usize) -> Option<f64> {
    let row = rows.iter().find(|r| r.monitor == monitor && r.workspace == workspace)?;
    Some(seam_left_in(row, at))
}

fn seam_left_in(row: &Row, k: usize) -> f64 {
    match row.columns.get(k) {
        Some(c) => c.rect.x,
        // ponytail: the tail candidate is the last column's right edge and not that
        // edge plus the gap, so a cursor exactly between the last two candidates picks
        // by a hair. Both answers are "at the end". Add the gap here if a tail drop
        // ever lands one slot early.
        None => row.columns.last().map(|c| c.rect.right()).unwrap_or(row.rect.x),
    }
}

/// The pointer has to travel this far, in logical px, before a column drag's seam is
/// allowed to change again (R-08) - Chromium `kHorizontalMoveThreshold`.
///
/// ponytail: flat, not width-proportional. Chromium scales its own threshold by
/// `target width / standard width`; at overview scale the narrowest realistic column is
/// still wide against 16 px, so the flat value is taken first (DEF-03). Scale it if a
/// very narrow column ever makes this feel sticky.
pub const MOVE_PX: f64 = 16.0;

/// What a carried load is being landed on: a tile's window, or an empty row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LandKey {
    Tile(WindowId),
    Row(MonitorId, usize),
}

/// Where a landing hold is. `Ring` is progress `0..1`; `Blink` is the step `0..6`, the
/// frame lit on even steps - discrete, so animations off lose nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LandPhase {
    Ring(f64),
    Blink(u8),
}

/// A landing hold as published: the frame it is drawn on and how far it has got.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandView {
    pub monitor: MonitorId,
    pub frame: Rect,
    pub phase: LandPhase,
}

/// One blink step (on or off), and the steps in three blinks.
pub const BLINK_MS: u64 = 150;
pub const BLINK_STEPS: u64 = 6;

/// What a load held at `at` would land on: the tile under it, or an empty row. Anything
/// else (a plate, the gap in a row with columns) is not a target.
pub fn land_target(rows: &[Row], at: (f64, f64)) -> Option<(LandKey, MonitorId, Rect)> {
    let row = rows.iter().find(|r| r.rect.holds(at))?;
    let tile = row.columns.iter().flat_map(|c| &c.tiles).find(|t| t.rect.holds(at));
    match tile {
        Some(t) => Some((LandKey::Tile(t.id), row.monitor, t.rect)),
        None => row.columns.is_empty().then_some((LandKey::Row(row.monitor, row.workspace), row.monitor, row.view)),
    }
}

/// Which workspace the point is on. A click on the empty part of a row switches to that
/// workspace and closes - the only way to reach an empty workspace with the mouse.
pub fn row_at(rows: &[Row], at: (f64, f64)) -> Option<(MonitorId, usize)> {
    rows.iter()
        .find(|r| r.rect.holds(at))
        .map(|r| (r.monitor, r.workspace))
}

/// How thick the landing hold's frame is, in logical pixels (the drag itself shows the insert hint, drawn
/// by the curtain).
pub const MARKER_W: f64 = 4.0;

/// **The join rule**, one for overview and the desktop drag frame. A column's join edges are its
/// top, the middle of each gap between tiles, and its bottom - `(y, is an outer edge)`, slot `k` of
/// the column's windows is entry `k`. `spans` are the tiles' `(top, bottom)`; a column with none
/// stands on `own`.
pub fn join_edges(spans: &[(f64, f64)], own: (f64, f64)) -> Vec<(f64, bool)> {
    let (top, bottom) = match (spans.first(), spans.last()) {
        (Some(a), Some(b)) => (a.0, b.1),
        _ => own,
    };
    let mut edges = vec![(top, true)];
    edges.extend(spans.windows(2).map(|p| ((p[0].1 + p[1].0) / 2.0, false)));
    edges.push((bottom, true));
    edges
}

/// The slot whose join edge is nearest `y`.
pub fn join_slot(spans: &[(f64, f64)], own: (f64, f64), y: f64) -> usize {
    let edges = join_edges(spans, own);
    // Reversed so that a tie goes to the lower slot: dropping dead centre appends, as it always did.
    (0..edges.len())
        .rev()
        .min_by(|&a, &b| (edges[a].0 - y).abs().total_cmp(&(edges[b].0 - y).abs()))
        .unwrap_or(0)
}

/// A picture cell's tile spans and its own span, the rule's inputs.
fn cell_spans(c: &Cell) -> (Vec<(f64, f64)>, (f64, f64)) {
    (c.tiles.iter().map(|t| (t.rect.y, t.rect.bottom())).collect(), (c.rect.y, c.rect.bottom()))
}

/// **How far this row could still be scrolled**, in screen pixels: what its strip still
/// overruns it by *as it now stands*, so it falls to zero as the row gives ground.
/// Zero for a strip that fits.
///
/// Measured on the strip **as drawn**, with what is in hand already out of it, and that is the whole of R-18a: on
/// a row whose columns fill it exactly the tail seam sits at the row's own right edge,
/// which no cursor inside the row is nearest to - and it is the gap the drag itself
/// opens that lends the row the room to reach it.
pub fn pan_room(row: &Row) -> f64 {
    let far = row.columns.last().map_or(row.rect.x, |c| c.rect.right());
    (far - row.rect.right()).max(0.0)
}

/// **The offsets a grab may give a row**, `(lowest, highest)` in px from the workspace's own
/// scroll: the strip as it would stand with no pan, so the row can be pulled back as well as on.
pub fn pan_span(row: &Row) -> (f64, f64) {
    let near = row.columns.first().map_or(row.rect.x, |c| c.rect.x) + row.pan;
    let far = row.columns.last().map_or(row.rect.x, |c| c.rect.right()) + row.pan;
    (-(row.rect.x - near).max(0.0), (far - row.rect.right()).max(0.0))
}

/// The same question about the row's left edge: how far the strip's own beginning
/// stands off it, now that a row is drawn at its workspace's scroll and not from the
/// strip's origin.
pub fn pan_room_left(row: &Row) -> f64 {
    let near = row.columns.first().map_or(row.rect.x, |c| c.rect.x);
    (row.rect.x - near).max(0.0)
}

/// **How hard a pointer held at `at` pulls the canvas** off the overview rectangle's top
/// (`-1`, towards the first workspace) or bottom (`1`) edge; the same ramp as [`pan_pull`],
/// in a `band` of its own, and only beside the workspace strip (`strip_x`: its left and right).
pub fn scroll_pull(area: Rect, strip_x: (f64, f64), at: (f64, f64), band: f64) -> f64 {
    // `area` is the overview rectangle before its margin.
    if !area.holds(at) || at.0 < strip_x.0 || at.0 > strip_x.1 {
        return 0.0;
    }
    edge_scroll::ramp(at.1 - area.y, area.bottom() - at.1, band)
}

/// **How hard a pointer held at `at` pulls this row along** (`bounds`: the monitor's
/// overview rectangle before its margin), from `-1` at the left edge
/// to `1` at the right (in `band` pixels, `dnd-edge-view-scroll`) and zero anywhere between the two bands. Linear in the depth
/// into the band, which is niri's own ramp.
pub fn pan_pull(row: &Row, bounds: Rect, at: (f64, f64), band: f64) -> f64 {
    // Down the row's own height, but across the whole un-inset width: the outermost
    // pixel of the screen is the deepest point of the band.
    if !(row.rect.holds((row.rect.x, at.1)) && bounds.holds((at.0, bounds.y))) {
        return 0.0;
    }
    edge_scroll::ramp(at.0 - bounds.x, bounds.right() - at.0, band)
}
