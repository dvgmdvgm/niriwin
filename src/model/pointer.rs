//! The mouse layer: **the swallow verdict the low-level hook needs synchronously**,
//! and what a swallowed pointer event means.
//!
//! Settled by issue `12-pointer-input-model.md`. Four things here are load-bearing and
//! none of them may be simplified away:
//!
//! * **One swallow rule, one exception.** Mod held means the event is ours and the
//!   application never sees it; Mod released means the application gets it untouched.
//!   No states, no zones, no screen edges, no window types. The exception is the left
//!   button going *down*, and it is Windows' own price for the native move loop: that
//!   loop tracks a physically held button, and a swallowed press never reaches the
//!   system's button state at all, so the move it starts ends on the same instant. The
//!   application sees one click, which is what issue 12 named as the price of the day
//!   this was measured. The horizontal wheel
//!   without Mod is deliberately **not** taken, although it is niri's own strip
//!   gesture: taking it would silently and permanently rob the browser, Excel and
//!   every code editor of two-finger horizontal scrolling.
//! * **`Mod` survives only here.** The keyboard has no modifier concept at all
//!   ([`crate::model::input`]); the mouse keeps `Mod` as a configurable *role* with
//!   one value, defaulting to Win. `Ctrl`+wheel is zoom everywhere, `Shift`+wheel is
//!   horizontal scrolling everywhere, `Alt`+wheel and `Alt`+drag belong to editors and
//!   graphics packages, `Ctrl`+`Alt`+wheel is Magnifier. Win+wheel and Win+drag are
//!   taken by nothing.
//! * **A precision touchpad is told from a notched wheel by delta magnitude alone**
//!   (issue 03: PTP sends 1 per frame, a mouse sends 120 per notch). One is a
//!   continuous scroll, the other a discrete step, and there is no other signal.
//! * **The cursor picks the monitor, and for a resize it picks what is being resized.**
//!   Scrolling the strip is about a viewport, a viewport belongs to a monitor, and the
//!   cursor is the only honest answer to which monitor the user is looking at. The
//!   resize gesture goes one step further because it is a *grab*: a column's whole
//!   handle on screen is the body of its windows, and grabbing one is pointing at it -
//!   as it is on every window edge in every other window manager. A **float** is the
//!   same thing said of one window, and the press reaches it first because its layer
//!   is above the strip. Read **once, at the press**, and held for the drag: the edge
//!   being pulled runs away under the hand, so a target re-read every frame would hand
//!   the gesture to a neighbour halfway through. A press that hit neither a float nor a
//!   column falls back to focus, which is where the keyboard's verbs are addressed and
//!   remains the answer for everything typed.
//!
//! Like the keyboard's [`crate::model::input::Verdict`], [`verdict`] is a value the
//! hook callback answers with rather than a round trip to the model: the callback has
//! a ~300 ms budget before Windows removes the hook without saying so.

use crate::model::actions::Action;
use crate::model::events::{MonitorDesc, MouseButton, PointerInput};
use crate::model::ids::MonitorId;
use crate::model::input::WIN;

/// The mouse `Mod` role. One modifier, configurable, hardcoded until ticket 33 - and
/// configurable is what makes "we took Win+wheel and Win+drag from you" acceptable:
/// nothing in the system claims them, but a third-party utility might.
pub const DEFAULT_MOD: u32 = WIN;

/// What one notch of a wheel reports. A precision touchpad reports 1 per frame.
pub const NOTCH: i32 = 120;

/// At or above half a notch the event is a discrete step; below it, a continuous
/// scroll.
///
/// ponytail: a hi-resolution wheel reporting 8 or 16 per detent would read as
/// continuous here. That is a defensible reading (such a wheel *is* a fine-grained
/// input) and nothing in the model breaks; the threshold becomes config the day one
/// is actually met.
pub const DISCRETE_MIN: i32 = NOTCH / 2;

/// Logical pixels of strip per continuous wheel unit.
///
/// The calibration knob of this module: the dev machine has no precision touchpad, so
/// the number below is the one thing here that was never measured. It rides into
/// config with ticket 33.
pub const PX_PER_UNIT: f64 = 1.0;

/// A wheel event is a discrete step, not a continuous scroll.
pub fn is_discrete(delta: i32) -> bool {
    delta.abs() >= DISCRETE_MIN
}

/// How many notches a discrete wheel event is worth. A fast wheel sends whole
/// multiples of a notch in one event and must not lose the extra ones.
pub fn steps(delta: i32) -> i32 {
    let n = (delta.abs() + NOTCH / 2) / NOTCH;
    if delta < 0 {
        -n
    } else {
        n
    }
}

/// What the low-level mouse hook does with one event, decided synchronously in the
/// callback from this table alone - no lock, no allocation, no question asked of the
/// model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Ours: the event never reaches the application.
    pub swallow: bool,
    /// Tell the model, which is a different question from swallowing it - a left
    /// button coming up is the drag latch's fourth closing condition and is passed
    /// through *and* reported.
    pub report: bool,
    /// Synthesize the native title-bar drag: post the non-client button-down with a
    /// caption hit-test and let the OS run its own move loop. **One move path, not
    /// two** - everything after this point is the plain native drag of issue 10.
    pub caption_drag: bool,
    /// The right button's down was swallowed, so its up must be swallowed too. The
    /// one bit of state the rule needs: an application that never saw the press must
    /// not see the release, and this is also what keeps the context menu from
    /// appearing under `Mod`.
    pub rmb_taken: bool,
    /// The same bit for the middle button, taken while a drag frame is open (it aims the carry at sticky).
    pub mmb_taken: bool,
}

/// The whole table. `rmb_taken` is carried by the caller between calls.
///
/// Read the `Pass` rows as the promise they are: with `mod_held` false the only
/// non-default answers in the table are the left button going down or up, which are
/// *reported and not swallowed*. The application's stream is untouched either way.
pub fn verdict(mod_held: bool, rmb_taken: bool, input: PointerInput) -> Verdict {
    verdict_held(mod_held, rmb_taken, false, input)
}

/// [`verdict`] with the left button's state: a move is **reported, never swallowed,
/// while the button is held** - the trail a content drag is followed by once the load
/// has left the bar. Every other row is the table's.
pub fn verdict_held(mod_held: bool, rmb_taken: bool, lmb_held: bool, input: PointerInput) -> Verdict {
    verdict_buttons(mod_held, rmb_taken, false, lmb_held, false, input)
}

/// [`verdict_held`] with a drag frame open - the right button's press is then ours with or without
/// `Mod` (it flips the drag's target and never reaches the application) - and the middle button's
/// taken bit: with a drag frame open a middle press is ours (swallowed and reported) and so is its
/// release; with none, the middle button passes as ever.
pub fn verdict_buttons(mod_held: bool, rmb_taken: bool, mmb_taken: bool, lmb_held: bool, frame_open: bool, input: PointerInput) -> Verdict {
    let v = button_rows(mod_held, rmb_taken, lmb_held, frame_open, input);
    match input {
        PointerInput::Button { button: MouseButton::Middle, down: true } if frame_open => Verdict { swallow: true, report: true, mmb_taken: true, ..v },
        PointerInput::Button { button: MouseButton::Middle, down: false } => Verdict { swallow: mmb_taken, report: mmb_taken, mmb_taken: false, ..v },
        _ => Verdict { mmb_taken, ..v },
    }
}

fn button_rows(mod_held: bool, rmb_taken: bool, lmb_held: bool, frame_open: bool, input: PointerInput) -> Verdict {
    let keep = Verdict {
        rmb_taken,
        ..Verdict::default()
    };
    match input {
        // Both axes, one rule. Without `Mod` this is the browser's, and the
        // horizontal axis above all (issue 12).
        // `Ctrl`+wheel stays the application's zoom; with `Mod` beside it, it is ours.
        PointerInput::Wheel { .. } | PointerInput::Zoom { .. } if mod_held => Verdict {
            swallow: true,
            report: true,
            ..keep
        },
        PointerInput::Wheel { .. } | PointerInput::Zoom { .. } => keep,
        // Not a mouse event: the keyboard hook queues it past this table.
        PointerInput::ModUp => keep,

        // The middle button is not taken here; with a drag frame open [`verdict_buttons`] takes it.
        PointerInput::Button {
            button: MouseButton::Middle,
            ..
        } => keep,

        // **Passed through and turned into a synthesized caption drag.** Passed
        // through because the OS move loop this starts reads a physically held
        // button, and a press this hook swallows never reaches the state it reads -
        // the loop then opens and closes on the same instant, which is the gesture
        // doing nothing at all. The model hears nothing either way: `MOVESIZESTART`
        // is about to arrive through the ordinary door.
        PointerInput::Button {
            button: MouseButton::Left,
            down: true,
        } if mod_held => Verdict {
            caption_drag: true,
            ..keep
        },
        // Reported, not swallowed: edge-dwell's guess starts at a press the model would
        // otherwise never hear of.
        PointerInput::Button {
            button: MouseButton::Left,
            down: true,
        } => Verdict {
            report: true,
            ..keep
        },

        // Never swallowed, always reported. Never swallowed because the OS's own move
        // loop - the one we just synthesized - ends on this very event, and a
        // swallowed up would freeze a window in the user's hand forever. Always
        // reported because it is the drag latch's fourth closing condition, and a
        // plain native title-bar drag has no `Mod` held at all.
        PointerInput::Button {
            button: MouseButton::Left,
            down: false,
        } => Verdict {
            report: true,
            ..keep
        },

        PointerInput::Button {
            button: MouseButton::Right,
            down: true,
        } if mod_held || frame_open => Verdict {
            swallow: true,
            report: true,
            rmb_taken: true,
            ..Verdict::default()
        },
        PointerInput::Button {
            button: MouseButton::Right,
            down: true,
        } => keep,
        PointerInput::Button {
            button: MouseButton::Right,
            down: false,
        } => Verdict {
            swallow: rmb_taken,
            report: rmb_taken,
            rmb_taken: false,
            ..Verdict::default()
        },

        // The cursor is always the user's: a swallowed move would freeze the pointer
        // on screen. It is reported only while the resize gesture is live or the left
        // button is held (a content drag's trail).
        PointerInput::Moved { .. } => Verdict {
            report: rmb_taken || lmb_held,
            ..keep
        },
    }
}

/// One thing the mouse asked the layout for. Everything the *pointer* decides is
/// here; what only the layout knows - which column is focused, where its viewport
/// sits, who is being dragged - it performs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    /// A verb the strip already knows. Discrete wheel steps land here rather than
    /// growing a second vocabulary.
    Verb(Action),
    /// Continuous scroll of the strip, in logical pixels, on the monitor under `at`.
    Scroll { at: (f64, f64), by: f64 },
    /// **The reserved vertical axis.** Wheel axes map as in niri - vertical means
    /// workspaces - and workspaces land in ticket 32, which gives this variant its
    /// meaning. Reserving it here is what keeps the vertical wheel from being
    /// quietly repurposed in the meantime.
    Workspace { up: bool, steps: i32 },
    /// `Mod`+RMB, horizontal axis: widen whatever was grabbed at `at` by this many
    /// logical pixels. A column's only handle on screen is the body of its windows, and
    /// a float's is its own body - and `at` is where the button went down, not where the
    /// cursor is now: the layout reads the thing in hand and the half of it the press
    /// landed on once, from this point, and holds both until the button comes up. The
    /// half is the edge in hand, so which way this widens it is the layout's to say.
    Width { at: (f64, f64), by: f64 },
    /// `Mod`+RMB, vertical axis: the other axis of the same grab, by the same anchor.
    /// What it moves is the layout's to say - a column's **fixed height share** at the
    /// seam the press named, or a float's own height.
    Height { at: (f64, f64), by: f64 },
    /// The left button came up. Closes an open drag frame at this drop point - the
    /// latch's fourth condition, and the only one that fires when `MOVESIZEEND`
    /// never arrives.
    ButtonUp { at: (f64, f64) },
}

/// The mouse's own state, which is exactly two things: where the cursor is, and
/// whether the right button is down inside a gesture we took - plus the one number
/// here that was never measured, carried per instance so config can move it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    cursor: (f64, f64),
    /// Where the right button went down, for as long as it is held. `Some` *is* the
    /// resize gesture being live, and the point in it is the gesture's anchor: the float
    /// or column it names is read once, at the press, and cannot change under the hand.
    resize_from: Option<(f64, f64)>,
    /// The cursor at the first wheel notch of a `Mod` hold; cleared by `ModUp`.
    wheel_at: Option<(f64, f64)>,
    px_per_unit: f64,
}

impl Default for Pointer {
    fn default() -> Self {
        Pointer {
            cursor: (0.0, 0.0),
            resize_from: None,
            wheel_at: None,
            px_per_unit: PX_PER_UNIT,
        }
    }
}

impl Pointer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Pixels one unit of a precision touchpad's wheel delta moves the picture by.
    pub fn px_per_unit(&self) -> f64 {
        self.px_per_unit
    }

    /// The calibration knob, from config (ticket 33). A precision touchpad reports one
    /// unit per frame and no hand has yet held one against this program.
    pub fn set_px_per_unit(&mut self, px: f64) {
        if px > 0.0 {
            self.px_per_unit = px;
        }
    }

    /// Where the cursor was last seen. The hook reports the position ahead of every
    /// event it reports, so this is current whenever it matters.
    pub fn cursor(&self) -> (f64, f64) {
        self.cursor
    }

    /// The right-button resize gesture is live.
    pub fn resizing(&self) -> bool {
        self.resize_from.is_some()
    }

    /// One swallowed pointer event, turned into what it means. Only events the hook
    /// decided were ours ever arrive.
    pub fn feed(&mut self, input: PointerInput) -> Vec<Act> {
        match input {
            PointerInput::Moved { x, y } => {
                let (dx, dy) = (x - self.cursor.0, y - self.cursor.1);
                self.cursor = (x, y);
                let Some(at) = self.resize_from else {
                    return Vec::new();
                };
                // Both axes at once, exactly as an interactive resize behaves: there
                // is no axis lock and nothing to choose between. An axis that did not
                // move is left alone, though - a purely horizontal drag must not pin
                // the window's height share, which would then survive the gesture and
                // squeeze the next window consumed into the column.
                let mut out = Vec::new();
                if dx != 0.0 {
                    out.push(Act::Width { at, by: dx });
                }
                if dy != 0.0 {
                    out.push(Act::Height { at, by: dy });
                }
                out
            }
            PointerInput::Button {
                button: MouseButton::Right,
                down,
            } => {
                // The hook reports the cursor ahead of every event it reports, so the
                // position this latches is the press point itself.
                self.resize_from = down.then_some(self.cursor);
                Vec::new()
            }
            PointerInput::Button {
                button: MouseButton::Left,
                down: false,
            } => vec![Act::ButtonUp { at: self.cursor }],
            PointerInput::Button { .. } => Vec::new(),
            PointerInput::Wheel { horizontal, delta, shift } => {
                // **The wheel gesture is read once**: the cursor at its first notch is
                // where every later notch of the hold lands, wherever an application
                // drags the cursor meanwhile.
                self.wheel_at.get_or_insert(self.cursor);
                self.wheel(horizontal, delta, shift)
            }
            PointerInput::ModUp => {
                self.wheel_at = None;
                Vec::new()
            }
            // The layout answers the zoom itself: it is about the canvas, not the cursor.
            PointerInput::Zoom { .. } => Vec::new(),
        }
    }

    /// Where the wheel is aimed: the first notch of the hold, else the cursor.
    pub fn aim(&self) -> (f64, f64) {
        self.wheel_at.unwrap_or(self.cursor)
    }

    /// The wheel, both axes and both kinds of device.
    ///
    /// Horizontal is the strip, as in niri. Vertical is workspaces, as in niri, and is
    /// reserved rather than invented here.
    fn wheel(&self, horizontal: bool, delta: i32, shift: bool) -> Vec<Act> {
        if !horizontal && shift {
            let verb = match delta > 0 {
                true => Action::MoveColumnToWorkspaceUp,
                false => Action::MoveColumnToWorkspaceDown,
            };
            // A continuous device's event is one step, as for the plain switch below.
            let n = if is_discrete(delta) { steps(delta).unsigned_abs() } else { 1 };
            return vec![Act::Verb(verb); n as usize];
        }
        if !horizontal {
            let up = delta > 0;
            return match is_discrete(delta) {
                true => vec![Act::Workspace {
                    up,
                    steps: steps(delta).abs(),
                }],
                // A continuous device reports many small events; each is one step's
                // worth of intent and ticket 32 decides what to do with a fraction.
                false => vec![Act::Workspace { up, steps: 0 }],
            };
        }
        if !is_discrete(delta) {
            return vec![Act::Scroll {
                at: self.aim(),
                by: delta as f64 * self.px_per_unit,
            }];
        }
        // A discrete step is focus, not scrolling: the viewport follows focus in the
        // same keystroke, so there is nothing else to do and no second mechanism.
        let n = steps(delta);
        let verb = if n > 0 {
            Action::FocusColumnRight
        } else {
            Action::FocusColumnLeft
        };
        vec![Act::Verb(verb); n.unsigned_abs() as usize]
    }
}

/// **Which monitor the cursor is on.** The cursor picks the monitor; nothing else in
/// the model asks this question.
///
/// A cursor between monitors is not a case that exists - the OS clips it - but a
/// position that matches nothing still has to answer something, and the first monitor
/// is a better answer than dropping the gesture on the floor.
pub fn monitor_at(monitors: &[MonitorDesc], p: (f64, f64)) -> Option<MonitorId> {
    monitors
        .iter()
        .find(|m| m.bounds.holds(p))
        .or_else(|| monitors.first())
        .map(|m| m.id)
}

/// **Drop point to strip position.** A screen coordinate plus wherever the viewport
/// currently sits on the strip.
pub fn strip_x(drop_x: f64, work_x: f64, offset: f64) -> f64 {
    drop_x - work_x + offset
}

/// **The column a point falls in**, as against the seam it falls *nearest*
/// ([`seam_index`]). `None` for a point in a gap, in a margin, or past the last
/// column: a gesture aimed at nothing is not aimed at the nearest thing, and the
/// caller falls back to focus - where every other verb is addressed.
///
/// A collapsed column is zero wide and can never be hit, which is the right answer:
/// there is nothing of it on screen to point at.
pub fn column_at(widths: &[f64], xs: &[f64], strip_x: f64) -> Option<usize> {
    xs.iter()
        .zip(widths)
        .position(|(x, w)| strip_x >= *x && strip_x < *x + *w)
}

/// **The drop rule, whole.** Which seam a drop at `strip_x` falls into: the index of
/// the column whose midpoint the drop has not yet passed, which is the same thing as
/// the *nearest* seam.
///
/// One function, so the seam the second overlay draws during the drag and the seam the
/// window actually lands in can never disagree.
pub fn seam_index(widths: &[f64], xs: &[f64], strip_x: f64) -> usize {
    xs.iter()
        .zip(widths)
        .take_while(|(x, w)| **x + **w / 2.0 < strip_x)
        .count()
}
