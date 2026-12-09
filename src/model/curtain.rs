//! The curtain, as the model sees it: **a state of a monitor**, never of a window.
//!
//! Windows are only ever *participants* of a raised curtain, presence and the curtain
//! are two independent axes, and monitors never share one (CONTEXT.md). Everything
//! about pixels, springs, thumbnails and devices lives in `src/shell/curtain.rs`; this
//! file decides only *when* a curtain is up and *who* stands in for whom.
//!
//! Four rules carry the file and none of them may be simplified away:
//!
//! * **Lowering is settle plus a one-shot frame-bounds verification.** The spring
//!   settling is a signal from the shell; the verification is [`PlacementIntent::VerifyFrame`]
//!   for every participant. Events only accelerate - a window that reported its arrival
//!   early simply answers the verification early. Correctness never depends on one.
//! * **A deadline exists at every phase.** komorebi's open bug is a curtain whose
//!   lowering trigger ("every window reported in") can never fire - `Win+D` mid-scroll
//!   is exactly that case. Here the curtain comes down on time no matter what is heard,
//!   and the layout underneath is corrected by the ordinary placement machinery.
//! * **The dragged window is never a participant.** It travels real.
//! * **Curtain and overview are mutually exclusive states of a monitor _at rest_.**
//!   Opening overview mid-scroll lowers the curtain first; while overview is up nothing
//!   moves, so no curtain can be raised. Getting there is the exception that proves it:
//!   opening and closing overview *is* a curtain episode, the stand-ins travelling
//!   between the real rectangles and the tiles, and overview is up only once that
//!   motion is over. Narrowed by ticket
//!   `.scratch/niriwin-v1/issues/37-overview-animated-by-the-curtain.md`.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::{Motion, OverlayHint, Participant, PlacementIntent};

/// A curtain that never hears its spring settle comes down anyway after this long. It
/// is insurance against a wedged renderer, not a schedule: the ordinary path is far
/// shorter, and the animation itself is a few hundred milliseconds.
pub const RAISE_DEADLINE_MS: u64 = 3_000;

/// The verification is a read of frame bounds the shell performs immediately, so its
/// answers arrive in the same turn. This deadline covers the participants that cannot
/// answer at all - a window destroyed between the settle and the read.
pub const VERIFY_DEADLINE_MS: u64 = 500;

/// How big an opening window's picture starts, as a share of its column - niri's
/// `window-open` grows a window in from a little smaller, not from a point.
pub const OPENING_SCALE: f64 = 0.9;

/// What one monitor is doing. `Overview` is not a phase of the curtain but the
/// monitor's *other* state, kept here because the exclusion has to be expressible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Down,
    /// Raised, the real windows travelling underneath.
    Up,
    /// The spring settled; the one-shot frame-bounds verification is outstanding.
    Verifying,
}

#[derive(Clone, Debug)]
struct Monitor {
    phase: Phase,
    /// The monitor's other state. While it is true no curtain is ever raised here -
    /// except the one that carries the state itself, which is raised from
    /// [`Curtains::overview`] and not from [`Curtains::plan`].
    overview: bool,
    participants: Vec<Participant>,
    /// Participants whose frame-bounds read has not come back yet.
    awaiting: BTreeSet<WindowId>,
    /// Absolute time. Reached in any phase but `Down`, the curtain is lowered.
    deadline_ms: u64,
}

impl Monitor {
    fn down() -> Self {
        Monitor {
            phase: Phase::Down,
            overview: false,
            participants: Vec::new(),
            awaiting: BTreeSet::new(),
            deadline_ms: 0,
        }
    }

    /// Down, and everything that costs to say. There is exactly one of these, so the
    /// four lowering paths cannot disagree about it.
    fn lower(&mut self, monitor: MonitorId) -> Vec<PlacementIntent> {
        self.phase = Phase::Down;
        self.participants.clear();
        self.awaiting.clear();
        self.deadline_ms = 0;
        let mut out = Vec::new();
        out.push(PlacementIntent::LowerCurtain { monitor });
        out
    }
}

/// Where each managed window was last actually seen. A floating window is a
/// participant with a stationary target, and this is the only place its rectangle can
/// come from: the model does not place floating windows and therefore computes nothing
/// for them.
#[derive(Clone, Copy, Debug)]
struct Seen {
    monitor: MonitorId,
    frame: Rect,
}

/// Every monitor's curtain, plus the little the stand-ins need to be drawn where the
/// windows actually are.
#[derive(Default)]
pub struct Curtains {
    monitors: BTreeMap<MonitorId, Monitor>,
    /// Reality's last word on every managed window.
    seen: BTreeMap<WindowId, Seen>,
    /// The previous *laid out* rectangle and the monitor it was laid on - where the
    /// stand-in starts from. It is not the previous target: a parked window's target is
    /// a point beyond the desktop edge, and a stand-in flying to x=32000 is not what
    /// leaving the viewport looks like. The curtain animates the strip, so it animates
    /// strip rectangles.
    ///
    /// The monitor rides along for two answers neither the rectangle nor `seen` can
    /// give: a window that arrives from the screen next door must not replay its flight
    /// on landing, and a workspace that has just left the screen has no rectangle
    /// anywhere else - it was unseen this very pass.
    last: BTreeMap<WindowId, (MonitorId, Rect)>,
    /// The floats on screen as of the previous pass - the `last` of the floating layer.
    floats_shown: BTreeMap<WindowId, (MonitorId, Rect)>,
}

impl Curtains {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reality's last word about a managed window. Fed for every managed window on
    /// every observation, and read only when a stand-in is needed.
    pub fn saw(&mut self, id: WindowId, monitor: MonitorId, frame: Rect) {
        self.seen.insert(id, Seen { monitor, frame });
    }

    /// The window is not on the desktop to stand in for - it is minimized. Reality
    /// authored that, and a stand-in of a window nobody can see is a ghost.
    pub fn unsee(&mut self, id: WindowId) {
        self.seen.remove(&id);
    }

    /// Out of the model entirely. A window that cannot answer must not hold the
    /// curtain up waiting for it.
    pub fn forget(&mut self, id: WindowId) -> Vec<PlacementIntent> {
        self.seen.remove(&id);
        self.last.remove(&id);
        self.floats_shown.remove(&id);
        let mut out = Vec::new();
        for (mon, m) in self.monitors.iter_mut() {
            m.participants.retain(|p| p.id != id);
            if m.awaiting.remove(&id) && m.awaiting.is_empty() && m.phase == Phase::Verifying {
                out.extend(m.lower(*mon));
            }
        }
        out
    }

    /// Whether this monitor is showing a curtain right now. Read by tests and by the
    /// exclusion rules; nothing else in the model branches on it.
    pub fn is_up(&self, monitor: MonitorId) -> bool {
        self.monitors
            .get(&monitor)
            .is_some_and(|m| m.phase != Phase::Down)
    }

    /// The layout has just decided where everything goes. Raise a curtain on every
    /// monitor where something actually moves, with the full participant list.
    ///
    /// * `laid` - every window the model placed, with the rectangle it placed it at.
    /// * `tucked` - the hidden tabs of every shown workspace, at their column's rectangle.
    ///   One that was laid a pass ago has just been hidden, and slides under the visible
    ///   tab fading out instead of blinking away (the launch video's "stack into tabs").
    /// * `moving` - whose target actually changed. Nothing moving means no curtain:
    ///   at rest the desktop is exactly real windows.
    /// * `excluded` - windows inside an open drag frame. The dragged window travels
    ///   real and is never a participant.
    /// * `ringed` - the window the focus ring is drawn around, or `None` when there is
    ///   no ring to draw. Carried through rather than decided here: the life table is
    ///   the layout's, and a second copy of it would be one copy too many.
    /// * `motion` - which movement this episode is (ticket 36). It decides where the
    ///   *pictures* travel and nothing else; every rectangle in `laid` was authored by
    ///   the placement arithmetic and is not touched here.
    /// * `switched` - the monitor a workspace movement is on: raised even with nothing on it.
    /// * `opening` - windows adopted since the last pass, after the first-full-observation
    ///   gate. Those laid here for the first time open instead of flying in.
    /// * `flown` - floats the model itself just put somewhere (a toggle, a rule's spot):
    ///   their stand-in travels there instead of standing still.
    /// * `floats` - every float of a workspace on screen, at its stored rectangle: what a
    ///   workspace switch slides in, and (remembered) what it slides out.
    pub fn plan(
        &mut self,
        laid: &[(WindowId, MonitorId, Rect)],
        tucked: &[(WindowId, MonitorId, Rect)],
        moving: &BTreeSet<WindowId>,
        excluded: &BTreeSet<WindowId>,
        ringed: Option<WindowId>,
        motion: Motion,
        switched: Option<MonitorId>,
        opening: &BTreeSet<WindowId>,
        flown: &BTreeMap<WindowId, Rect>,
        floats: &[(WindowId, MonitorId, Rect)],
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        // **A strip rectangle that moved is a movement**, even when no target changed.
        // Two full-width columns swapping places is exactly that case: the focused one
        // lands on the rectangle it already had, and the other is parked on both sides
        // of the swap - same park point, no target change, and on `moving` alone the
        // screen would sit perfectly still while the strip reordered underneath it.
        // The curtain animates strip rectangles (see `last`), so it is asked about
        // strip rectangles.
        let moved = |id: &WindowId, mon: &MonitorId, to: &Rect| {
            moving.contains(id) || self.last.get(id).is_some_and(|(m, r)| m != mon || r != to)
        };
        let mut affected: BTreeSet<MonitorId> = laid
            .iter()
            .filter(|(id, mon, to)| moved(id, mon, to) && !excluded.contains(id))
            .map(|(_, mon, _)| *mon)
            .chain(flown.keys().filter_map(|id| self.seen.get(id).map(|s| s.monitor)))
            // A workspace switch slides the desktop, windows or none.
            .chain(switched)
            // A tab just hidden has its slide to show, whatever else stood still.
            .chain(
                tucked
                    .iter()
                    .filter(|(id, mon, _)| motion == Motion::Strip && self.last.get(id).is_some_and(|(m, _)| m == mon))
                    .map(|(_, mon, _)| *mon),
            )
            .collect();
        // **The screen a window is leaving is affected too**, and it is the only one
        // that can show the departure. Two cases and no third: a window sent to the
        // monitor next door is laid over *there*, so the screen it left would otherwise
        // empty in a blink; and a workspace the user leaves is laid nowhere at all. A
        // window that merely stopped being laid - minimized, closed, gone to a hidden
        // tab - is deliberately not one of them, or every such window would buy a
        // curtain episode showing nothing moving.
        for id in moving {
            if excluded.contains(id) {
                continue;
            }
            let Some((was, _)) = self.last.get(id) else {
                continue;
            };
            let moved_screen = laid.iter().any(|(w, m, _)| w == id && m != was);
            let left_the_screen =
                matches!(motion, Motion::Workspace { .. }) && !laid.iter().any(|(w, _, _)| w == id);
            if moved_screen || left_the_screen {
                affected.insert(*was);
            }
        }

        let mut out = Vec::new();
        for monitor in affected {
            let m = self.monitors.entry(monitor).or_insert_with(Monitor::down);
            // While overview is up nothing moves, and the two states are exclusive by
            // construction rather than by a check somewhere downstream. **At rest**:
            // the one episode overview does have is raised by [`Curtains::overview`],
            // which is on the other side of this door and not behind it.
            if m.overview {
                continue;
            }
            let mut participants: Vec<Participant> = Vec::new();
            let mut on_strip: BTreeSet<WindowId> = BTreeSet::new();
            for (id, mon, to) in laid {
                if *mon != monitor || excluded.contains(id) {
                    continue;
                }
                on_strip.insert(*id);
                let was = self
                    .last
                    .get(id)
                    .map(|(m, _)| *m)
                    .or_else(|| self.seen.get(id).map(|s| s.monitor));
                let from = match was {
                    // **It has already flown, on the screen it came from.** Starting the
                    // picture at the old monitor's coordinates would play the same
                    // movement a second time, here, from off the edge - one movement has
                    // to read as one movement.
                    Some(m) if m != monitor => *to,
                    _ => self
                        .last
                        .get(id)
                        .map(|(_, r)| *r)
                        .or_else(|| self.seen.get(id).map(|s| s.frame))
                        .unwrap_or(*to),
                };
                // **A newcomer opens in its column** (`window-opening` spec): never laid
                // anywhere before, so there is no strip rectangle to start from, and the
                // spot Windows chose for it is not one either - that flight is the
                // floating desktop the strip is not.
                let opens = opening.contains(id) && !self.last.contains_key(id);
                let from = if opens { to.scaled_about_centre(OPENING_SCALE) } else { from };
                participants.push(Participant {
                    id: *id,
                    // The arriving workspace comes in as a block from the side the
                    // departing one is leaving towards, so the two read as one sheet
                    // sliding rather than as one picture replacing another.
                    from: match motion {
                        Motion::Workspace { dy } => from.translate(0.0, -dy),
                        _ => from,
                    },
                    to: *to,
                    floating: false,
                    sticky: false,
                    opening: opens,
                    tucking: false,
                    opacity: 100,
                });
            }
            // **A workspace switch carries each layer with its block.** A hidden layer was
            // unseen, so `seen` knows neither the one arriving nor the one leaving: what
            // the layout showed last pass and shows now is the only record. A float on
            // screen on both sides of the switch is sticky - it rides along, in place.
            if let Motion::Workspace { dy } = motion {
                for (id, _, rect) in floats.iter().filter(|f| f.1 == monitor && !excluded.contains(&f.0)) {
                    let sticky = self.floats_shown.get(id).is_some_and(|(m, _)| *m == monitor);
                    participants.push(Participant {
                        id: *id,
                        from: if sticky { *rect } else { rect.translate(0.0, -dy) },
                        to: *rect,
                        floating: true,
                        sticky,
                        opening: false,
                        tucking: false,
                        opacity: 100,
                    });
                    on_strip.insert(*id);
                }
                for (id, (mon, rect)) in &self.floats_shown {
                    if *mon != monitor || excluded.contains(id) || floats.iter().any(|f| f.0 == *id) {
                        continue;
                    }
                    participants.push(Participant {
                        id: *id,
                        from: *rect,
                        to: rect.translate(0.0, dy),
                        floating: true,
                        sticky: false,
                        opening: false,
                        tucking: false,
                        opacity: 100,
                    });
                    on_strip.insert(*id);
                }
            }
            // **A window just hidden as a tab tucks under the visible one.** Only along the
            // strip - a workspace switch slides whole blocks, hidden tabs and all - and only
            // a window laid here a pass ago: `last` forgets it below, so it tucks once.
            if motion == Motion::Strip {
                for (id, mon, to) in tucked {
                    let Some((was, from)) = self.last.get(id) else { continue };
                    if *mon != monitor || *was != monitor || excluded.contains(id) {
                        continue;
                    }
                    participants.push(Participant {
                        id: *id,
                        from: *from,
                        to: *to,
                        floating: false,
                        sticky: false,
                        opening: false,
                        tucking: true,
                        opacity: 100,
                    });
                    on_strip.insert(*id);
                }
            }
            // Floating windows are participants too, with a stationary target: they
            // stand in for themselves, in place. A curtain that covered them without
            // standing in for them would blink them out on every scroll of the strip.
            for (id, s) in &self.seen {
                if s.monitor != monitor || on_strip.contains(id) || excluded.contains(id) {
                    continue;
                }
                // Unless the layout has just put it on another screen: then the picture
                // travels **toward that neighbour**, in the neighbour's own coordinates.
                // The shell clamps the endpoint to this monitor's stage, so the stand-in
                // slides out through the right edge and stops once it is gone.
                let to = laid
                    .iter()
                    .find(|(w, m, _)| w == id && *m != monitor)
                    .map(|(_, _, r)| *r)
                    .or_else(|| flown.get(id).copied())
                    .unwrap_or(s.frame);
                participants.push(Participant {
                    id: *id,
                    from: s.frame,
                    to,
                    floating: true,
                    sticky: false,
                    opening: false,
                    tucking: false,
                    opacity: 100,
                });
            }
            // **The workspace the user just left, leaving as a block.** Its windows are
            // on no strip and in nothing seen - they were unseen this very pass, being
            // on a workspace nobody is looking at - so the previous lay-out is the only
            // record of them there is, and `moving` is what keeps a stale record from
            // being replayed on every later pass.
            if let Motion::Workspace { dy } = motion {
                for (id, (mon, was)) in &self.last {
                    if *mon != monitor
                        || on_strip.contains(id)
                        || excluded.contains(id)
                        || !moving.contains(id)
                        || laid.iter().any(|(w, _, _)| w == id)
                    {
                        continue;
                    }
                    participants.push(Participant {
                        id: *id,
                        from: *was,
                        to: was.translate(0.0, dy),
                        floating: false,
                        sticky: false,
                        opening: false,
                        tucking: false,
                        opacity: 100,
                    });
                }
            }
            // Raising a curtain that is already up is a **retarget**: the shell keeps
            // each stand-in's position and velocity and aims it somewhere else. A
            // restart from the new start rectangle is the visible stutter that issue 09
            // put a switch on precisely so the difference could be seen.
            m.phase = Phase::Up;
            m.awaiting.clear();
            m.deadline_ms = at_ms + RAISE_DEADLINE_MS;
            m.participants.clone_from(&participants);
            // The ring rides on a stand-in, so it can only ride on one that is here.
            let focused = ringed.filter(|id| participants.iter().any(|p| p.id == *id));
            out.push(PlacementIntent::RaiseCurtain {
                monitor,
                participants,
                focused,
                motion,
            });
        }

        // A window that left the strip is no longer *laid*: its next flight back starts
        // from where it stands now (`seen`), not from the column it left.
        let gone: Vec<WindowId> = self.seen.keys().filter(|id| !laid.iter().any(|(w, _, _)| w == *id)).copied().collect();
        for id in gone {
            self.last.remove(&id);
        }
        // A hidden tab has no strip rectangle: shown again, it appears in place rather than
        // flying from wherever it stood before it was hidden.
        for (id, _, _) in tucked {
            self.last.remove(id);
        }
        for (id, mon, rect) in laid {
            self.last.insert(*id, (*mon, *rect));
        }
        self.floats_shown = floats.iter().map(|(id, mon, rect)| (*id, (*mon, *rect))).collect();
        out
    }

    /// The shell's spring settled on this monitor. This buys the one-shot frame-bounds
    /// verification and nothing else - the curtain stays up until the reads come back.
    pub fn settled(&mut self, monitor: MonitorId, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(m) = self.monitors.get_mut(&monitor) else {
            return Vec::new();
        };
        if m.phase != Phase::Up {
            return Vec::new();
        }
        m.phase = Phase::Verifying;
        m.awaiting = m.participants.iter().map(|p| p.id).collect();
        m.deadline_ms = at_ms + VERIFY_DEADLINE_MS;
        if m.awaiting.is_empty() {
            return m.lower(monitor);
        }
        m.awaiting
            .iter()
            .map(|id| PlacementIntent::VerifyFrame { id: *id })
            .collect()
    }

    /// A frame was read for this window. Whether it *matched* is the automaton's
    /// business - it judges every observed frame against its own expectation, and a
    /// second, weaker copy of that judgement here would be one copy too many. What the
    /// curtain needs is that the read happened.
    pub fn verified(&mut self, id: WindowId) -> Vec<PlacementIntent> {
        let mut out = Vec::new();
        for (mon, m) in self.monitors.iter_mut() {
            if m.phase != Phase::Verifying {
                continue;
            }
            m.awaiting.remove(&id);
            if m.awaiting.is_empty() {
                out.extend(m.lower(*mon));
            }
        }
        out
    }

    /// The model's only clock. A curtain past its deadline comes down whatever it did
    /// or did not hear - this is the whole answer to `Win+D` in mid-scroll, and to
    /// every other way the shell can take the desktop away from underneath us.
    pub fn tick(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let mut out = Vec::new();
        for (mon, m) in self.monitors.iter_mut() {
            if m.phase != Phase::Down && at_ms >= m.deadline_ms {
                out.extend(m.lower(*mon));
            }
        }
        out
    }

    /// The monitor's other state. Whatever was travelling here is lowered first; while
    /// overview is up, [`Self::plan`] raises nothing here. The transition is no episode:
    /// the overview surface carries the camera move itself, in either direction.
    pub fn overview(&mut self, monitor: MonitorId, up: bool) -> Vec<PlacementIntent> {
        if self.monitors.get(&monitor).is_some_and(|m| m.overview) == up {
            return Vec::new();
        }
        // **Neither way is a curtain episode**: the overview surface carries the camera move
        // itself (`Layout::finish_closing` says when it is down). Here the monitor only
        // changes state, and whatever stood in is lowered.
        let m = self.monitors.entry(monitor).or_insert_with(Monitor::down);
        let mut out = Vec::new();
        if m.phase != Phase::Down {
            out.extend(m.lower(monitor));
        }
        m.overview = up;
        out
    }
}

/// Where a drop at `strip_x` would open a seam, in strip coordinates: the near edge of
/// the column whose midpoint the drop has not yet passed, or the far end of the strip.
///
/// This is the second overlay's only content in v0. The overlay exists solely while
/// something is in motion, so an empty hint list also means "the overlay need not
/// exist at all".
pub fn seam_at(widths: &[f64], xs: &[f64], strip_x: f64) -> f64 {
    // The one drop rule, shared with the insertion the drop actually performs
    // (ticket 28): the hint and the landing must never be able to disagree.
    let at = crate::model::pointer::seam_index(widths, xs, strip_x);
    match (xs.get(at), xs.last().zip(widths.last())) {
        (Some(x), _) => *x,
        (None, Some((x, w))) => x + w,
        (None, None) => 0.0,
    }
}

/// The insertion hint as the shell will draw it for a drop at `drop_x`, in screen coordinates on
/// the monitor showing this strip: a `bar`-wide strip on the seam - centred in the `gap` between two
/// columns, just inside the strip's edge before the first or after the last - so it never covers a
/// neighbour (owner, 2026-11-28). An empty strip has no neighbour: the hint is the column the drop
/// opens there. `column` is that column's `(y, w, h)`.
pub fn seam_hint(widths: &[f64], xs: &[f64], offset: f64, work_x: f64, drop_x: f64, gap: f64, bar: f64, column: (f64, f64, f64)) -> OverlayHint {
    let strip_x = drop_x - work_x + offset;
    let (x, w) = match (crate::model::pointer::seam_index(widths, xs, strip_x), xs.len()) {
        (_, 0) => (0.0, column.1),
        (0, _) => (xs[0], bar),
        (at, n) if at >= n => (xs[n - 1] + widths[n - 1] - bar, bar),
        (at, _) => (xs[at] - (gap + bar) / 2.0, bar),
    };
    OverlayHint::InsertionSeam {
        rect: Rect::new(x - offset + work_x, column.0, w, column.2),
    }
}
