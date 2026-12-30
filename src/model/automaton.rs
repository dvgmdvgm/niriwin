//! The per-window placement automaton: four states, and the normative transition
//! table of the spec transcribed into one `match`.
//!
//! ```text
//! Settled  --model assigns target-----------> Placing   (episode: S=0, generation++)
//! Settled  --foreign move, outside frame----> Placing   (episode: S=1, re-apply)
//! Settled  --MOVESIZESTART------------------> Dragging
//! Settled  --window gone--------------------> (out of the model)
//!
//! Placing  --event/check: rect ~ target-----> Settled   (episode closed)
//! Placing  --foreign move, rect != target,
//!            past grace, S+1 < 3------------> Placing   (S++, re-apply)
//! Placing  --same, S+1 = 3------------------> Floating  (+ diagnostic)
//! Placing  --same, within grace-------------> Placing   (re-apply, S unchanged)
//! Placing  --still at the frame it rested
//!            at, within 6 s patience--------> Placing   (re-apply, S unchanged: slow)
//! Placing  --same, fullscreen or tiled by
//!            a rule-------------------------> Placing   (re-apply, S unchanged)
//! Placing  --shell finds it hung------------> Placing   (nothing written, patience restarts)
//! any      --our whole MoveAndSize rect-----> ours      (a size arriving after the move)
//! Placing  --single-window fallback failed--> same strike scale as above
//! Placing  --model assigns new target-------> Placing   (new episode, S=0)
//! Placing  --MOVESIZESTART------------------> Dragging  (episode abandoned)
//! Placing  --400 ms silence-----------------> read frame bounds: match -> Settled;
//!                                             else S++ and re-apply
//! Placing  --window gone--------------------> (out of the model)
//!
//! Dragging --frame closed-------------------> drop point -> strip position;
//!                                             neighbors -> Placing behind curtain;
//!                                             the window itself -> Placing, never a
//!                                             curtain participant
//! Dragging --window gone--------------------> (out of the model)
//!
//! Floating --explicit user command----------> Placing   (S=0)
//!
//! any      --left for the floating layer----> Floating  (episode abandoned)
//! ```
//!
//! The last row is not a fifth door but the same one the strike-out uses: a window goes
//! to the layer by running out of strikes, by the manual toggle, or by the predicate
//! changing its verdict, and the automaton must be told in all three - a float left
//! `Settled` at the target of the column it just left is one the model will fight over a
//! rectangle it has itself declared not its own.
//!
//! Two things carry the whole design and neither is an event:
//!
//! - the **400 ms check** asks the shell to read frame bounds
//!   ([`PlacementIntent::VerifyFrame`]) and decides on the answer. An ack only brings
//!   that read forward; with acks withheld entirely every sequence still converges.
//! - the **drag latch** closes on any of four conditions, one of which is time, so a
//!   frame can never freeze a window's geometry forever.
//!
//! The strip arithmetic is not here. This module never invents a target: it is given
//! one by [`PlacementAutomaton::assign_all`] and its only initiative is asking for the
//! same target again.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::episode::{
    settled_matches, target_matches, Episode, DRAG_TIMEOUT_MS, EPISODE_CHECK_MS,
    LAG_PATIENCE_MS, NEW_WINDOW_GRACE_MS,
};
use crate::model::events::{DomainEvent, DragEndCause};
use crate::model::geom::Rect;
use crate::model::ids::WindowId;
use crate::model::intents::{BatchEntry, Diagnostic, PlacementBatch, PlacementIntent, Target};

/// Four states per **managed** window. Grace is an episode field, not a fifth state,
/// and neither maximized nor fullscreen gets one: fullscreen is the column's state,
/// read by the layout off the observed frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowState {
    /// Frame bounds agreed with the model's target. No expectation pending, no
    /// episode open.
    Settled,
    /// An episode is open: target, generation, strikes, grace.
    Placing,
    /// The drag latch is open. The model forces no geometry at all.
    Dragging,
    /// In the floating layer. Terminal for the strip: there is no automatic return,
    /// only an explicit user command (issue 10 / Q10).
    Floating,
}

struct Window {
    state: WindowState,
    /// The expectation: what the model last asked this window for. It is replaced by
    /// a new episode, never extinguished by a matching event - duplicates would then
    /// read as foreign movement.
    target: Target,
    episode: Option<Episode>,
    /// The rectangle the window actually settled at, size included. `None` until an
    /// episode has closed at least once.
    settled_frame: Option<Rect>,
    /// The last frame judged foreign. A window that is still at it after we re-applied
    /// is still resisting - which is how a window fighting only over its *size* runs
    /// out of strikes at all, and how a silently failed write keeps counting.
    resisted_frame: Option<Rect>,
    /// End of the young-window grace, inherited by every episode of this window.
    grace_until_ms: u64,
    /// Anything heard about this window, our own writes included. Silence is measured
    /// from here.
    last_activity_ms: u64,
    drag_since_ms: u64,
    /// Reality's authorship. The model never minimizes, never restores, and never
    /// fights a window that is not on the desktop to fight over.
    minimized: bool,
    last_frame: Option<Rect>,
    /// Where the window stood when the open episode asked it to move. Found still
    /// there, it has not answered yet: slow, not resisting - until the patience runs out.
    origin_frame: Option<Rect>,
    /// The patience for [`Self::origin_frame`] counts from here: the episode's opening,
    /// or the last time the shell found the window hung.
    patient_since_ms: u64,
}

/// The automaton for every managed window, plus the generation counter the
/// expectation map is keyed on.
#[derive(Default)]
pub struct PlacementAutomaton {
    windows: BTreeMap<WindowId, Window>,
    generation: u64,
    /// Windows whose own moves are never struck - see [`Self::set_unstruck`]. Beside the
    /// windows and not on them: it is said before the first target registers the window.
    unstruck: BTreeSet<WindowId>,
}

impl PlacementAutomaton {
    pub fn new() -> Self {
        Self::default()
    }

    /// What the rest of the model needs to know before it lays anything out: a
    /// dragged window is the user's, a floating one is nobody's to place.
    pub fn state(&self, id: WindowId) -> Option<WindowState> {
        self.windows.get(&id).map(|w| w.state)
    }

    /// The state and the target last asked for: what the shell's stray tripwire compares
    /// reality against.
    pub fn expectation(&self, id: WindowId) -> Option<(WindowState, Target)> {
        self.windows.get(&id).map(|w| (w.state, w.target))
    }

    /// The model gives one window a target. First assign is also the adoption.
    pub fn assign(&mut self, id: WindowId, target: Target, at_ms: u64) -> Vec<PlacementIntent> {
        self.assign_all([(id, target)], at_ms)
    }

    /// The model gives a group of windows their targets: **one** batch per episode
    /// group, which is the unit the deferred-positioning call is made in.
    ///
    /// Windows inside an open drag frame keep their new target but are not written -
    /// the latch closing applies it. Floating windows are skipped entirely; only
    /// [`Self::restore_from_floating`] brings one back.
    pub fn assign_all(
        &mut self,
        targets: impl IntoIterator<Item = (WindowId, Target)>,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        let generation = self.generation + 1;
        let mut entries = Vec::new();
        for (id, target) in targets {
            let w = self
                .windows
                .entry(id)
                .or_insert_with(|| Window::adopted(target, at_ms));
            w.target = target;
            w.last_activity_ms = at_ms;
            match w.state {
                WindowState::Dragging | WindowState::Floating => {}
                _ => {
                    w.origin_frame = w.resting_frame();
                    w.state = WindowState::Placing;
                    w.episode = Some(Episode::new(generation, 0, w.grace_until_ms));
                    w.resisted_frame = None;
                    w.patient_since_ms = at_ms;
                    entries.push(BatchEntry { id, target });
                }
            }
        }
        self.emit_batch(generation, entries)
    }

    /// **Write these once and expect nothing back.** The floating layer's parking and
    /// unparking (ticket 32): its geometry is the user's, so there is no episode to
    /// open, no expectation to hold and no resistance to count - the model is a
    /// courier there, not an author (CONTEXT.md). No window is registered, which is
    /// exactly why a float can never be struck out for being moved by its owner.
    pub fn courier(
        &mut self,
        targets: impl IntoIterator<Item = (WindowId, Target)>,
    ) -> Vec<PlacementIntent> {
        let generation = self.generation + 1;
        let entries: Vec<BatchEntry> = targets
            .into_iter()
            .map(|(id, target)| BatchEntry { id, target })
            .collect();
        self.emit_batch(generation, entries)
    }

    /// **The window left for the floating layer.** The other three doors into
    /// [`WindowState::Floating`] - the manual toggle and the predicate's verdict
    /// changing, both of which the layout funnels through `Layout::float_window` -
    /// arrive here; the fourth, running out of strikes, is [`Self::strike`] itself and
    /// sets the same three fields.
    ///
    /// Without it the window stays `Settled` at the target of the column it just left,
    /// and its owner's very next move reads as foreign - so an episode opens and the
    /// model writes the dead column's rectangle to a window it has itself declared not
    /// its own. `Floating` is the state that already means exactly this: never written
    /// by [`Self::assign_all`], never argued with by an observed frame, and lifted only
    /// by [`Self::restore_from_floating`], which is the same one funnel back.
    pub fn send_to_floating(&mut self, id: WindowId) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.state = WindowState::Floating;
            // The episode dies with the column, and its strikes with it: what the window
            // does with its own geometry from here is nobody's to count.
            w.episode = None;
            w.resisted_frame = None;
        }
    }

    /// `Floating --explicit user command--> Placing (S=0)`. The only way back, and it
    /// only lifts the state: the [`Self::assign_all`] the caller was going to make
    /// anyway then opens the episode at zero strikes, so a window returning to the
    /// strip travels in the same batch as the neighbours that moved to make room.
    pub fn restore_from_floating(&mut self, id: WindowId) {
        if let Some(w) = self.windows.get_mut(&id) {
            if w.state == WindowState::Floating {
                w.state = WindowState::Settled;
            }
        }
    }

    /// **A window that belongs in its column whatever it does with itself**: one that covers,
    /// or opened covering, its monitor (snapping back is the application's habit), or one a
    /// rule tiles by name. It is sent back to its target, never struck for moving. A write
    /// that *fails* still counts: re-applying that at once would never end.
    pub fn set_unstruck(&mut self, id: WindowId, on: bool) {
        match on {
            true => self.unstruck.insert(id),
            false => self.unstruck.remove(&id),
        };
    }

    /// The window is gone, or was released by the predicate: out of the model.
    pub fn forget(&mut self, id: WindowId) {
        self.windows.remove(&id);
        self.unstruck.remove(&id);
    }

    /// Events in, intents out. Everything else in this module is reached from here.
    pub fn handle(&mut self, event: &DomainEvent) -> Vec<PlacementIntent> {
        match event {
            DomainEvent::WindowObserved {
                attrs,
                frame,
                minimized,
                at_ms,
                ..
            } => {
                if let Some(w) = self.windows.get_mut(&attrs.id) {
                    w.minimized = *minimized;
                }
                // The 1 s rescan is the other way a lost event surfaces, so a rescan
                // frame is read exactly like a move.
                self.observed_frame(attrs.id, *frame, *at_ms)
            }
            DomainEvent::WindowMoved { id, frame, at_ms } => {
                self.observed_frame(*id, *frame, *at_ms)
            }
            DomainEvent::WindowHung { id, at_ms } => {
                self.hung(*id, *at_ms);
                Vec::new()
            }
            DomainEvent::WindowVanished { id, .. } => {
                self.forget(*id);
                Vec::new()
            }
            DomainEvent::MinimizedChanged {
                id,
                minimized,
                at_ms,
            } => self.minimized_changed(*id, *minimized, *at_ms),
            DomainEvent::DragStarted { id, at_ms } => {
                if let Some(w) = self.windows.get_mut(id) {
                    // Floating windows have no geometry to take back, so there is
                    // nothing for a frame to suspend.
                    if w.state != WindowState::Floating {
                        w.state = WindowState::Dragging;
                        // The episode is abandoned: neither a success nor a failure,
                        // and its strikes go with it.
                        w.episode = None;
                        w.resisted_frame = None;
                        w.drag_since_ms = *at_ms;
                        w.last_activity_ms = *at_ms;
                    }
                }
                Vec::new()
            }
            DomainEvent::DragEnded {
                id, cause, at_ms, ..
            } => {
                if self.state(*id) != Some(WindowState::Dragging) {
                    return Vec::new();
                }
                if *cause == DragEndCause::WindowGone {
                    // `MOVESIZEEND` provably never arrives on death, which is exactly
                    // why this closing condition exists.
                    self.forget(*id);
                    return Vec::new();
                }
                self.open_and_apply(*id, 0, *at_ms)
            }
            DomainEvent::Tick { at_ms } => self.tick(*at_ms),
            DomainEvent::Ack {
                id,
                generation,
                at_ms,
            } => self.ack(*id, *generation, *at_ms),
            DomainEvent::BatchOutcome {
                generation,
                failed,
                at_ms,
            } => self.batch_outcome(*generation, failed, *at_ms),
            _ => Vec::new(),
        }
    }

    /// A frame arrived - by event, by rescan, or as the answer to a check. This is
    /// the whole own-versus-foreign decision, and it is made against the expectation
    /// map, never guessed by the shell.
    fn observed_frame(&mut self, id: WindowId, frame: Rect, at_ms: u64) -> Vec<PlacementIntent> {
        let (state, ours, in_grace, lagging) = {
            let Some(w) = self.windows.get_mut(&id) else {
                return Vec::new();
            };
            // Our own whole rectangle is ours whatever came before it: a slow window takes
            // the move and the size in two frames, and the second is not it resizing itself.
            let exact = matches!(w.target, Target::MoveAndSize(r) if settled_matches(&r, &frame));
            w.last_activity_ms = at_ms;
            w.last_frame = Some(frame);
            if w.minimized {
                // ponytail: a `LOCATIONCHANGE` that overtakes the minimize notice
                // costs one strike, and one strike never floats anything - the
                // restore re-applies anyway. Ordering the two events is the shell's
                // to tighten if it ever matters.
                return Vec::new();
            }
            let ours = match w.state {
                // A settled window is compared against the rectangle it settled at,
                // size included: a window that keeps resizing itself after the
                // episode closed is resistance like any other.
                WindowState::Settled if exact => {
                    w.settled_frame = Some(frame);
                    true
                }
                WindowState::Settled => w
                    .settled_frame
                    .is_some_and(|settled| settled_matches(&settled, &frame)),
                _ if exact => true,
                // Inside an episode only the position is compared - a size that came
                // back short is reality's fact, not a fight (issue 17) - unless this
                // is the very rectangle we just struck the window for.
                _ => {
                    target_matches(&w.target, &frame)
                        && !w
                            .resisted_frame
                            .is_some_and(|resisted| settled_matches(&resisted, &frame))
                }
            };
            if !ours {
                w.resisted_frame = Some(frame);
            }
            // Still exactly where it stood when asked to move: it has not answered yet.
            let lagging = w.origin_frame.is_some_and(|o| settled_matches(&o, &frame))
                && at_ms < w.patient_since_ms.saturating_add(LAG_PATIENCE_MS);
            (w.state, ours, w.episode.is_some_and(|e| e.in_grace(at_ms)), lagging)
        };
        match state {
            // Inside the drag frame the movement is the user's, not the application's,
            // and the model does not argue with it.
            WindowState::Dragging => Vec::new(),
            WindowState::Floating => Vec::new(),
            WindowState::Settled if ours => Vec::new(),
            WindowState::Placing if ours => {
                if let Some(w) = self.windows.get_mut(&id) {
                    w.state = WindowState::Settled;
                    w.settled_frame = Some(frame);
                    w.resisted_frame = None;
                    w.episode = None;
                }
                Vec::new()
            }
            // `Settled --foreign move, outside frame--> Placing (episode: S=1)`. The
            // new episode opens already carrying the strike it opened for.
            WindowState::Settled => self.open_and_apply(id, u32::from(!self.unstruck.contains(&id)), at_ms),
            // `Placing --same, within grace--> Placing (re-apply, S unchanged)`.
            WindowState::Placing if in_grace => self.reapply(id, at_ms),
            // A slow window is asked again and never struck while the patience lasts.
            WindowState::Placing if lagging => self.reapply(id, at_ms),
            WindowState::Placing if self.unstruck.contains(&id) => self.reapply(id, at_ms),
            WindowState::Placing => self.strike(id, at_ms),
        }
    }

    fn minimized_changed(
        &mut self,
        id: WindowId,
        minimized: bool,
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        let Some(w) = self.windows.get_mut(&id) else {
            return Vec::new();
        };
        w.minimized = minimized;
        w.last_activity_ms = at_ms;
        if minimized || w.state == WindowState::Dragging || w.state == WindowState::Floating {
            return Vec::new();
        }
        // Coming back is reality's doing, but where it comes back to is the model's:
        // the restored rectangle is whatever the application remembered.
        self.open_and_apply(id, 0, at_ms)
    }

    fn tick(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let mut due = Vec::new();
        for (id, w) in &self.windows {
            match w.state {
                WindowState::Placing
                    if at_ms.saturating_sub(w.last_activity_ms) >= EPISODE_CHECK_MS =>
                {
                    due.push((*id, false))
                }
                WindowState::Dragging
                    if at_ms.saturating_sub(w.drag_since_ms.max(w.last_activity_ms)) >= DRAG_TIMEOUT_MS =>
                {
                    due.push((*id, true))
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for (id, drag_timed_out) in due {
            if drag_timed_out {
                // The latch's fourth closing condition, and the only one that can fire
                // while the program is deaf.
                out.extend(self.open_and_apply(id, 0, at_ms));
            } else {
                out.extend(self.verify(id, at_ms));
            }
        }
        out
    }

    /// An ack is an **accelerator**: it buys the one-shot frame-bounds read the 400 ms
    /// check would have asked for later, and nothing else. It cannot close an episode
    /// on its own - it carries no rectangle, and a window that quietly refused the
    /// position would then be left wrong forever.
    fn ack(&mut self, id: WindowId, generation: u64, at_ms: u64) -> Vec<PlacementIntent> {
        let fresh = self.windows.get(&id).is_some_and(|w| {
            w.state == WindowState::Placing
                && w.episode
                    .is_some_and(|e| e.generation == generation && !e.verify_requested)
        });
        if fresh {
            self.verify(id, at_ms)
        } else {
            // Duplicates are known and expected: the contract is arrival, not count.
            Vec::new()
        }
    }

    /// One dead handle or one out-of-range coordinate kills a whole batch silently, so
    /// the shell reports what it managed to write. A window that failed even the
    /// per-window fallback path gets a strike on the common scale plus a line.
    fn batch_outcome(
        &mut self,
        generation: u64,
        failed: &[WindowId],
        at_ms: u64,
    ) -> Vec<PlacementIntent> {
        let mut out = Vec::new();
        for id in failed {
            let current = self.windows.get(id).is_some_and(|w| {
                w.state == WindowState::Placing
                    && w.episode.is_some_and(|e| e.generation == generation)
            });
            if !current {
                continue;
            }
            out.push(PlacementIntent::Diagnostic(Diagnostic::BatchFailed {
                generation,
                id: Some(*id),
            }));
            out.extend(self.strike(*id, at_ms));
        }
        out
    }

    /// The 400 ms check, made explicit at the seam: the model asks, the shell reads,
    /// the answer comes back as a frame and goes through the same door every other
    /// frame does. Correctness never depends on an event arriving.
    fn verify(&mut self, id: WindowId, at_ms: u64) -> Vec<PlacementIntent> {
        let Some(w) = self.windows.get_mut(&id) else {
            return Vec::new();
        };
        w.last_activity_ms = at_ms;
        if let Some(e) = w.episode.as_mut() {
            e.verify_requested = true;
        }
        vec![PlacementIntent::VerifyFrame { id }]
    }

    /// The one strike scale. Foreign movement away from the target and a write that
    /// failed even its fallback both arrive here; three of either, or of both mixed,
    /// float the window.
    fn strike(&mut self, id: WindowId, at_ms: u64) -> Vec<PlacementIntent> {
        let struck_out = {
            let Some(w) = self.windows.get_mut(&id) else {
                return Vec::new();
            };
            match w.episode.as_mut() {
                Some(e) => e.strike(),
                None => return Vec::new(),
            }
        };
        if !struck_out {
            return self.reapply(id, at_ms);
        }
        let Some(w) = self.windows.get_mut(&id) else {
            return Vec::new();
        };
        w.state = WindowState::Floating;
        w.episode = None;
        let rect = w
            .last_frame
            .or(match w.target {
                Target::MoveAndSize(r) => Some(r),
                Target::MoveOnly { .. } => None,
            })
            .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        vec![PlacementIntent::Diagnostic(Diagnostic::StruckOut {
            id,
            rect,
        })]
    }

    /// Open a fresh episode at a given strike count and write the current target.
    fn open_and_apply(&mut self, id: WindowId, strikes: u32, at_ms: u64) -> Vec<PlacementIntent> {
        let generation = self.generation + 1;
        {
            let Some(w) = self.windows.get_mut(&id) else {
                return Vec::new();
            };
            w.origin_frame = w.resting_frame();
            w.state = WindowState::Placing;
            w.episode = Some(Episode::new(generation, strikes, w.grace_until_ms));
            w.patient_since_ms = at_ms;
        }
        self.reapply(id, at_ms)
    }

    /// The shell found the window hung where a frame was asked for. Nothing is struck
    /// and nothing more written - the moves already posted land when it wakes - and its
    /// patience starts again, so a window just back is still read as slow. The next
    /// 400 ms check asks again.
    fn hung(&mut self, id: WindowId, at_ms: u64) {
        if let Some(w) = self.windows.get_mut(&id) {
            w.last_activity_ms = at_ms;
            w.patient_since_ms = at_ms;
            if let Some(e) = w.episode.as_mut() {
                e.verify_requested = false;
            }
        }
    }

    /// Ask for the same target again, under a new generation.
    fn reapply(&mut self, id: WindowId, at_ms: u64) -> Vec<PlacementIntent> {
        let generation = self.generation + 1;
        let Some(w) = self.windows.get_mut(&id) else {
            return Vec::new();
        };
        w.last_activity_ms = at_ms;
        if let Some(e) = w.episode.as_mut() {
            e.generation = generation;
            e.verify_requested = false;
        }
        let target = w.target;
        self.emit_batch(generation, vec![BatchEntry { id, target }])
    }

    fn emit_batch(&mut self, generation: u64, entries: Vec<BatchEntry>) -> Vec<PlacementIntent> {
        if entries.is_empty() {
            return Vec::new();
        }
        self.generation = generation;
        vec![PlacementIntent::Batch(PlacementBatch::new(
            generation, entries,
        ))]
    }
}

impl Window {
    /// The frame a new episode can call the window's starting point: only one where it
    /// rests settled where we put it. A window caught mid-fight, just dropped by a drag
    /// or back from the floating layer has no such place, and staying put is then
    /// resistance at the usual pace.
    fn resting_frame(&self) -> Option<Rect> {
        match (self.state, self.settled_frame, self.last_frame) {
            (WindowState::Settled, Some(settled), Some(last)) if settled_matches(&settled, &last) => {
                Some(last)
            }
            _ => None,
        }
    }

    fn adopted(target: Target, at_ms: u64) -> Self {
        Window {
            state: WindowState::Settled,
            target,
            episode: None,
            settled_frame: None,
            resisted_frame: None,
            // Grace is anchored at the first placement: what it pays for is the
            // application settling its own geometry while we place it.
            grace_until_ms: at_ms + NEW_WINDOW_GRACE_MS,
            last_activity_ms: at_ms,
            drag_since_ms: 0,
            minimized: false,
            last_frame: None,
            origin_frame: None,
            patient_since_ms: at_ms,
        }
    }
}
