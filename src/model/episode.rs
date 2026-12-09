//! The **placement episode**: the span from the moment the model gives a window a new
//! target geometry to the moment that target is confirmed reached, abandoned, or
//! replaced.
//!
//! It is the unit resistance is counted in - a strike belongs to an episode, never to
//! a window and never to a wall-clock window (CONTEXT.md, issue 10 / Q9). Scrolling
//! the strip issues a burst of new targets and therefore a burst of short episodes; a
//! counter living on the window would have floated every window on the first flick.
//!
//! `Grace` is a **field of the episode**, not a fifth state of the automaton.

use crate::model::geom::Rect;
use crate::model::intents::Target;

/// Three strikes in one episode send the window to the floating layer.
pub const STRIKES_TO_FLOAT: u32 = 3;

/// Frame bounds are matched at ±2 px. Only extended frame bounds are ever compared -
/// a plain window rect is 7 px wider on three sides and would never match.
pub const MATCH_EPS: f64 = 2.0;

/// A new window's grace, measured from its first placement. Inside it a foreign move
/// is re-applied but costs no strike: the measured Notepad case is a fight in the
/// first few hundred milliseconds of a window's life (issue 10 / Q11).
pub const NEW_WINDOW_GRACE_MS: u64 = 500;

/// How long a window may stay exactly where it stood before the episode opened and
/// still be read as slow rather than resisting. Longer than the 5 s after which Windows
/// itself calls a window hung, so a hang is always recognised before this runs out.
pub const LAG_PATIENCE_MS: u64 = 6_000;

/// Silence this long inside an open episode buys one frame-bounds read. This check,
/// not the event, is what makes the automaton work with zero acks.
pub const EPISODE_CHECK_MS: u64 = 400;

/// The last of the drag latch's four closing conditions, and the only one left while
/// the program is deaf (elevated foreground, UAC, lock screen).
pub const DRAG_TIMEOUT_MS: u64 = 10_000;

/// The strike ledger of one open episode.
///
/// The expectation itself - the target rectangle - lives on the window rather than
/// here, because a *closed* episode still has to recognise its own duplicates: up to
/// four `LOCATIONCHANGE` events per move are known, and the last of them can easily
/// land after the first one already closed the episode. What dies with the episode is
/// the ledger below plus the generation the expectation was written under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Episode {
    /// The generation of the last placement written for this episode. Acks and batch
    /// outcomes from an older generation are stale and say nothing.
    pub generation: u64,
    /// `S`. Reset to zero by a new episode, carried across re-applies inside one.
    pub strikes: u32,
    /// Absolute time, from event payloads only. Past means "no grace".
    pub grace_until_ms: u64,
    /// One ack per generation buys the one-shot read; the duplicates are noise.
    pub verify_requested: bool,
}

impl Episode {
    pub fn new(generation: u64, strikes: u32, grace_until_ms: u64) -> Self {
        Episode {
            generation,
            strikes,
            grace_until_ms,
            verify_requested: false,
        }
    }

    pub fn in_grace(&self, now_ms: u64) -> bool {
        now_ms < self.grace_until_ms
    }

    /// One counted instance of resistance. `true` means this was the third and the
    /// window is out.
    pub fn strike(&mut self) -> bool {
        self.strikes += 1;
        self.strikes >= STRIKES_TO_FLOAT
    }
}

/// Did the window land where we put it? **Position only**, at ±2 px on frame bounds.
///
/// Size is deliberately not compared while an episode is open. A `MoveOnly` target
/// carries no size at all (the DPI order rule of issue 13), and a `MoveAndSize` one
/// that came back short is reality's fact rather than a fight: the window hit its own
/// floor inside the very call that placed it and did not move afterwards (issue 17 -
/// a refused *position* is a strike, a partly honoured *size* never is).
pub fn target_matches(target: &Target, frame: &Rect) -> bool {
    let (x, y) = target.position();
    (frame.x - x).abs() <= MATCH_EPS && (frame.y - y).abs() <= MATCH_EPS
}

/// Is this frame the same one the window settled at?
///
/// The whole rectangle, because once an episode is closed a window that keeps
/// changing its own size is resistance like any other (CONTEXT.md, issue 17). This is
/// also what makes duplicate events free: up to four identical `LOCATIONCHANGE`
/// events per move are known, and every one of them matches.
pub fn settled_matches(settled: &Rect, frame: &Rect) -> bool {
    settled.approx_eq(frame, MATCH_EPS)
}
