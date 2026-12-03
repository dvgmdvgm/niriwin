//! The normative transition table of the spec, one test per row, driven entirely by
//! domain events and asserted entirely on emitted intents.
//!
//! Nothing here reads a model field, sleeps, or touches Win32. Where a transition has
//! no intent of its own (`Settled --MOVESIZESTART--> Dragging`), it is pinned by what
//! the automaton does *next*: a state is only real if it changes an answer.

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::automaton::PlacementAutomaton;
use niriwin::model::events::{DomainEvent, DragEndCause};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};

const W: WindowId = WindowId(1);
const HOME: Rect = Rect::new(0.0, 0.0, 640.0, 1040.0);
const ELSEWHERE: Rect = Rect::new(300.0, 200.0, 640.0, 1040.0);
const OTHER: Rect = Rect::new(1280.0, 0.0, 640.0, 1040.0);
/// Past the 500 ms grace of a window adopted at 0.
const LATER: u64 = 1_000;

fn home() -> Target {
    Target::MoveAndSize(HOME)
}

fn other() -> Target {
    Target::MoveAndSize(OTHER)
}

fn moved(frame: Rect, at_ms: u64) -> DomainEvent {
    DomainEvent::WindowMoved {
        id: W,
        frame,
        at_ms,
    }
}

fn tick(at_ms: u64) -> DomainEvent {
    DomainEvent::Tick { at_ms }
}

/// Every window the emitted batches asked to move, with what they asked for.
fn written(intents: &[PlacementIntent]) -> Vec<(WindowId, Target)> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::Batch(b) => b.entries().iter().map(|e| (e.id, e.target)).collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn verified(intents: &[PlacementIntent]) -> Vec<WindowId> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::VerifyFrame { id } => Some(*id),
            _ => None,
        })
        .collect()
}

fn struck_out(intents: &[PlacementIntent]) -> bool {
    intents
        .iter()
        .any(|i| matches!(i, PlacementIntent::Diagnostic(Diagnostic::StruckOut { .. })))
}

/// The common opening: one target written, one frame back that matches it. The
/// episode is closed and the window is `Settled`.
fn settled_at(at_ms: u64) -> PlacementAutomaton {
    let mut a = PlacementAutomaton::new();
    assert_eq!(written(&a.assign(W, home(), 0)), vec![(W, home())]);
    assert!(
        a.handle(&moved(HOME, at_ms)).is_empty(),
        "landing is silent"
    );
    a
}

// ---------------------------------------------------------------- Settled --------

#[test]
fn settled_model_assigns_target_writes_one_batch() {
    let mut a = PlacementAutomaton::new();
    let out = a.assign(W, home(), 0);
    assert_eq!(written(&out), vec![(W, home())]);
}

#[test]
fn settled_foreign_move_outside_the_frame_re_applies_and_opens_the_episode_at_one_strike() {
    let mut a = settled_at(LATER);

    // Three foreign moves float the window, not four: the episode a settled window
    // opens already carries the strike it opened for.
    let first = a.handle(&moved(ELSEWHERE, LATER + 1));
    assert_eq!(written(&first), vec![(W, home())], "S=1, re-apply");
    assert!(!struck_out(&first));

    let second = a.handle(&moved(ELSEWHERE, LATER + 2));
    assert_eq!(written(&second), vec![(W, home())], "S=2, re-apply");
    assert!(!struck_out(&second));

    let third = a.handle(&moved(ELSEWHERE, LATER + 3));
    assert!(struck_out(&third), "S=3");
    assert!(
        written(&third).is_empty(),
        "a floated window is not written"
    );
}

#[test]
fn settled_movesizestart_opens_the_latch() {
    let mut a = settled_at(LATER);
    assert!(a
        .handle(&DomainEvent::DragStarted {
            id: W,
            at_ms: LATER + 1
        })
        .is_empty());

    // Inside the frame the movement is the user's: no strike, no correction.
    assert!(a.handle(&moved(ELSEWHERE, LATER + 2)).is_empty());
    assert!(a.handle(&moved(ELSEWHERE, LATER + 3)).is_empty());
    assert!(a.handle(&moved(ELSEWHERE, LATER + 4)).is_empty());
    assert!(
        a.handle(&tick(LATER + 500)).is_empty(),
        "no episode is open"
    );
}

#[test]
fn settled_window_gone_leaves_the_model() {
    let mut a = settled_at(LATER);
    assert!(a
        .handle(&DomainEvent::WindowVanished {
            id: W,
            at_ms: LATER + 1
        })
        .is_empty());

    // Nothing the shell says about it afterwards produces an intent.
    assert!(a.handle(&moved(ELSEWHERE, LATER + 2)).is_empty());
    assert!(a.handle(&tick(LATER + 5_000)).is_empty());
}

// ---------------------------------------------------------------- Placing --------

#[test]
fn placing_a_frame_matching_the_target_closes_the_episode() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    assert!(a.handle(&moved(HOME, 10)).is_empty());
    // Closed: the 400 ms check has nothing left to ask about.
    assert!(a.handle(&tick(1_000)).is_empty());
}

#[test]
fn placing_a_frame_within_two_pixels_of_the_target_still_closes_it() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    // Frame bounds come back rounded; ±2 px is the match, not equality.
    assert!(a.handle(&moved(HOME.translate(2.0, -2.0), 10)).is_empty());
    assert!(a.handle(&tick(1_000)).is_empty());
}

#[test]
fn placing_foreign_move_past_grace_strikes_and_re_applies() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    let out = a.handle(&moved(ELSEWHERE, LATER));
    assert_eq!(
        written(&out),
        vec![(W, home())],
        "the assigned target again"
    );
    assert!(!struck_out(&out));
}

#[test]
fn placing_third_strike_floats_the_window_with_a_diagnostic() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 1))));
    let third = a.handle(&moved(ELSEWHERE, LATER + 2));

    assert_eq!(
        third,
        vec![PlacementIntent::Diagnostic(Diagnostic::StruckOut {
            id: W,
            rect: ELSEWHERE
        })],
        "the diagnostic carries where the window actually is"
    );
    // Terminal for the strip: no automatic return, and no more writes.
    assert!(a.handle(&moved(ELSEWHERE, LATER + 3)).is_empty());
    assert!(a.handle(&tick(LATER + 1_000)).is_empty());
    assert!(a.assign(W, home(), LATER + 2_000).is_empty());
}

#[test]
fn placing_within_grace_re_applies_without_a_strike() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    // A new window fighting its own geometry in its first 500 ms costs nothing.
    for t in [100, 200, 300, 400, 499] {
        let out = a.handle(&moved(ELSEWHERE, t));
        assert_eq!(written(&out), vec![(W, home())], "re-applied at {t} ms");
        assert!(!struck_out(&out), "no strike at {t} ms");
    }

    // Grace over, and the counter is still at zero: three more to float.
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, 500))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, 501))));
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, 502))));
}

#[test]
fn placing_model_assigns_a_new_target_starts_a_new_episode_at_zero_strikes() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 1))));

    // S=2 and one strike from the floating layer - and then the target changes.
    let out = a.assign(W, other(), LATER + 2);
    assert_eq!(written(&out), vec![(W, other())]);

    // S is zero again: two strikes are absorbed, the third floats.
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 3))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 4))));
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 5))));
}

#[test]
fn placing_movesizestart_abandons_the_episode() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 1))));

    a.handle(&DomainEvent::DragStarted {
        id: W,
        at_ms: LATER + 2,
    });
    let closed = a.handle(&DomainEvent::DragEnded {
        id: W,
        cause: DragEndCause::MoveSizeEnd,
        drop_point: (300.0, 200.0),
        at_ms: LATER + 3,
    });
    assert_eq!(written(&closed), vec![(W, home())]);

    // The abandoned episode took its two strikes with it: neither a success nor a
    // failure, so nothing is carried.
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 4))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 5))));
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 6))));
}

#[test]
fn placing_four_hundred_milliseconds_of_silence_asks_for_a_frame_bounds_read() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    assert!(a.handle(&tick(399)).is_empty(), "not silent long enough");
    assert_eq!(verified(&a.handle(&tick(400))), vec![W]);
}

#[test]
fn the_check_settles_the_window_when_the_read_comes_back_matching() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    assert_eq!(verified(&a.handle(&tick(400))), vec![W]);

    // The shell's answer arrives as a frame, through the same door every frame uses.
    assert!(a.handle(&moved(HOME, 401)).is_empty());
    assert!(a.handle(&tick(2_000)).is_empty(), "episode closed");
}

#[test]
fn the_check_strikes_and_re_applies_when_the_read_comes_back_wrong() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    assert_eq!(verified(&a.handle(&tick(600))), vec![W]);

    let answer = a.handle(&moved(ELSEWHERE, 601));
    assert_eq!(written(&answer), vec![(W, home())], "S++ and re-apply");
    assert!(!struck_out(&answer));
}

#[test]
fn placing_window_gone_leaves_the_model() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    a.handle(&DomainEvent::WindowVanished { id: W, at_ms: 10 });

    assert!(
        a.handle(&tick(1_000)).is_empty(),
        "no check for a dead window"
    );
    assert!(a.handle(&moved(ELSEWHERE, 1_001)).is_empty());
}

// --------------------------------------------------------------- Dragging --------

#[test]
fn dragging_the_frame_closes_on_movesizeend_and_on_button_up() {
    for cause in [DragEndCause::MoveSizeEnd, DragEndCause::ButtonUp] {
        let mut a = settled_at(LATER);
        a.handle(&DomainEvent::DragStarted {
            id: W,
            at_ms: LATER + 1,
        });
        let out = a.handle(&DomainEvent::DragEnded {
            id: W,
            cause,
            drop_point: (300.0, 200.0),
            at_ms: LATER + 2,
        });
        assert_eq!(written(&out), vec![(W, home())], "{cause:?}");
    }
}

#[test]
fn dragging_the_frame_closes_on_the_ten_second_timeout() {
    let mut a = settled_at(LATER);
    a.handle(&DomainEvent::DragStarted {
        id: W,
        at_ms: LATER,
    });

    assert!(a.handle(&tick(LATER + 9_999)).is_empty(), "still held");
    let out = a.handle(&tick(LATER + 10_000));
    assert_eq!(written(&out), vec![(W, home())], "the latch let go on time");
}

#[test]
fn dragging_window_gone_leaves_the_model() {
    let mut a = settled_at(LATER);
    a.handle(&DomainEvent::DragStarted {
        id: W,
        at_ms: LATER,
    });

    // MOVESIZEEND provably never arrives on death - this is the only way out.
    let out = a.handle(&DomainEvent::DragEnded {
        id: W,
        cause: DragEndCause::WindowGone,
        drop_point: (300.0, 200.0),
        at_ms: LATER + 1,
    });
    assert!(out.is_empty(), "a dead window is never written to");
    assert!(a.handle(&tick(LATER + 60_000)).is_empty());
}

#[test]
fn the_target_assigned_during_a_drag_is_the_one_written_when_the_frame_closes() {
    // The drop point resolves to a strip position in the layout, which assigns the
    // new target; inside the frame the model still writes nothing.
    let mut a = settled_at(LATER);
    a.handle(&DomainEvent::DragStarted {
        id: W,
        at_ms: LATER + 1,
    });
    assert!(
        a.assign(W, other(), LATER + 2).is_empty(),
        "the model forces no geometry inside the frame"
    );

    let out = a.handle(&DomainEvent::DragEnded {
        id: W,
        cause: DragEndCause::MoveSizeEnd,
        drop_point: (1_400.0, 200.0),
        at_ms: LATER + 3,
    });
    assert_eq!(written(&out), vec![(W, other())]);
}

// --------------------------------------------------------------- Floating --------

#[test]
fn floating_returns_only_on_an_explicit_user_command_and_at_zero_strikes() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    for t in [LATER, LATER + 1, LATER + 2] {
        a.handle(&moved(ELSEWHERE, t));
    }
    // Routine layout never pulls it back: automatic return is the same loop with a
    // longer period.
    assert!(a.assign(W, home(), LATER + 10).is_empty());

    // The command lifts the state; the assign the layout was going to make anyway is
    // what opens the episode - which is how the returning window shares one batch
    // with the neighbours that moved to make room for it.
    a.restore_from_floating(W);
    let out = a.assign(W, home(), LATER + 20);
    assert_eq!(written(&out), vec![(W, home())]);

    // S=0: it takes three fresh strikes to float it again.
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 21))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 22))));
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 23))));
}

// ------------------------------------------------------- group and rescan --------

#[test]
fn one_episode_group_is_one_batch() {
    // Scrolling the strip assigns a burst of targets; they must leave as a single
    // deferred-positioning batch, not as one call per window.
    let mut a = PlacementAutomaton::new();
    let out = a.assign_all(
        [
            (WindowId(1), Target::MoveAndSize(HOME)),
            (WindowId(2), Target::MoveOnly { x: 4_000.0, y: 0.0 }),
            (WindowId(3), Target::MoveAndSize(OTHER)),
        ],
        0,
    );
    assert_eq!(out.len(), 1, "one batch");
    assert_eq!(
        written(&out),
        vec![
            (WindowId(2), Target::MoveOnly { x: 4_000.0, y: 0.0 }),
            (WindowId(1), Target::MoveAndSize(HOME)),
            (WindowId(3), Target::MoveAndSize(OTHER)),
        ],
        "and it still parks before it enters"
    );
}

#[test]
fn a_rescan_reads_like_a_move() {
    // The 1 s rescan is the other way a lost event surfaces (indistinguishable case 2
    // is pinned separately; this pins the door it comes through).
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    let out = a.handle(&DomainEvent::WindowObserved {
        attrs: attrs(),
        frame: ELSEWHERE,
        minimized: false,
        monitor: MonitorId(1),
        at_ms: LATER,
    });
    assert_eq!(written(&out), vec![(W, home())]);
}

#[test]
fn a_minimized_window_is_never_fought_and_is_placed_again_when_it_comes_back() {
    let mut a = settled_at(LATER);

    a.handle(&DomainEvent::MinimizedChanged {
        id: W,
        minimized: true,
        at_ms: LATER + 1,
    });
    // Minimization is reality's authorship, and its coordinates are meaningless.
    for t in [LATER + 2, LATER + 3, LATER + 4, LATER + 5] {
        assert!(a
            .handle(&moved(Rect::new(-32_000.0, -32_000.0, 160.0, 24.0), t))
            .is_empty());
    }

    let back = a.handle(&DomainEvent::MinimizedChanged {
        id: W,
        minimized: false,
        at_ms: LATER + 6,
    });
    assert_eq!(written(&back), vec![(W, home())], "where it belongs");
}

fn attrs() -> WindowAttrs {
    WindowAttrs {
        id: W,
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}
