//! Episodes: per-episode strike accounting, the expectation map's tolerance for
//! duplicates, the drag latch, the one strike scale shared by resistance and write
//! failure, the ack as an accelerator only - and the four indistinguishable cases,
//! pinned as the behaviour that was accepted rather than left to drift.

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

fn written(intents: &[PlacementIntent]) -> Vec<(WindowId, Target)> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::Batch(b) => b.entries().iter().map(|e| (e.id, e.target)).collect(),
            _ => Vec::new(),
        })
        .collect()
}

/// The generation the batch was written under - the other half of the expectation
/// map, and what an ack or a batch outcome has to quote to be believed.
fn generation(intents: &[PlacementIntent]) -> u64 {
    intents
        .iter()
        .find_map(|i| match i {
            PlacementIntent::Batch(b) => Some(b.generation),
            _ => None,
        })
        .expect("a batch was emitted")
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

fn observed(frame: Rect, at_ms: u64) -> DomainEvent {
    DomainEvent::WindowObserved {
        attrs: WindowAttrs {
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
        },
        frame,
        minimized: false,
        monitor: MonitorId(1),
        at_ms,
    }
}

// -------------------------------------------------------- the expectation map ----

#[test]
fn four_duplicate_events_for_one_move_extinguish_nothing() {
    // Up to four identical LOCATIONCHANGE events per move are known. An expectation
    // extinguished by the first match would read the other three as foreign movement
    // and strike the window for our own placement.
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    for t in [LATER, LATER + 1, LATER + 2, LATER + 3] {
        assert!(a.handle(&moved(HOME, t)).is_empty(), "duplicate at {t} ms");
    }
    assert!(
        a.handle(&tick(LATER + 500)).is_empty(),
        "episode closed once"
    );
}

#[test]
fn an_expectation_dies_with_its_episode() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    assert!(a.handle(&moved(HOME, LATER)).is_empty());

    // The target changes. The old rectangle is no longer anything we asked for.
    a.assign(W, other(), LATER + 1);
    let stale = a.handle(&moved(HOME, LATER + 2));
    assert_eq!(
        written(&stale),
        vec![(W, other())],
        "a frame at the old target is now foreign, and the new target is re-applied"
    );
}

#[test]
fn a_window_that_keeps_resizing_itself_after_it_settled_is_resisting() {
    // A size that came back short inside our own call is reality's fact, not a fight.
    // A window that goes on changing its size afterwards is resistance like any other.
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    // It landed at its own floor: right position, narrower than we asked.
    let floor = Rect::new(0.0, 0.0, 400.0, 1040.0);
    assert!(
        a.handle(&moved(floor, LATER)).is_empty(),
        "a partly honoured size is never a strike"
    );

    for t in [LATER + 1, LATER + 2] {
        assert!(!struck_out(
            &a.handle(&moved(Rect::new(0.0, 0.0, 500.0, 1040.0), t))
        ));
    }
    assert!(struck_out(
        &a.handle(&moved(Rect::new(0.0, 0.0, 500.0, 1040.0), LATER + 3))
    ));
}

// ------------------------------------------------------------- the drag latch ----

#[test]
fn a_move_inside_the_frame_is_ignored_and_the_same_move_outside_it_is_resistance() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    assert!(a.handle(&moved(HOME, LATER)).is_empty());

    a.handle(&DomainEvent::DragStarted {
        id: W,
        at_ms: LATER + 1,
    });
    assert!(
        a.handle(&moved(ELSEWHERE, LATER + 2)).is_empty(),
        "inside the frame this is the user, and the model does not argue"
    );
    a.handle(&DomainEvent::DragEnded {
        id: W,
        cause: DragEndCause::ButtonUp,
        drop_point: (300.0, 200.0),
        at_ms: LATER + 3,
    });
    // Settle where the drop put the model's target, then make the very same move.
    assert!(a.handle(&moved(HOME, LATER + 4)).is_empty());

    let outside = a.handle(&moved(ELSEWHERE, LATER + 5));
    assert_eq!(
        written(&outside),
        vec![(W, home())],
        "the identical move outside the frame is resistance"
    );
}

#[test]
fn a_move_made_in_response_to_ours_is_resistance_too() {
    // The measured Notepad case: formally a foreign move, in meaning a consequence of
    // ours. Outside the drag frame there is no third reading.
    let mut a = PlacementAutomaton::new();
    let first = a.assign(W, home(), 0);
    let g = generation(&first);
    assert_eq!(
        verified(&a.handle(&DomainEvent::Ack {
            id: W,
            generation: g,
            at_ms: 2
        })),
        vec![W]
    );

    // Our write landed, the application shoved itself back, past grace.
    for t in [LATER, LATER + 1] {
        assert!(!struck_out(&a.handle(&moved(ELSEWHERE, t))));
    }
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 2))));
}

#[test]
fn the_latch_has_four_closing_conditions_and_every_one_of_them_closes_it() {
    // Three come in as events; the fourth is time, and the model owns it.
    for cause in [
        DragEndCause::MoveSizeEnd,
        DragEndCause::ButtonUp,
        DragEndCause::WindowGone,
    ] {
        let mut a = PlacementAutomaton::new();
        a.assign(W, home(), 0);
        a.handle(&moved(HOME, LATER));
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
        if cause == DragEndCause::WindowGone {
            assert!(out.is_empty(), "a dead window is out of the model");
        } else {
            assert_eq!(written(&out), vec![(W, home())], "{cause:?}");
        }
    }

    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    a.handle(&moved(HOME, LATER));
    a.handle(&DomainEvent::DragStarted {
        id: W,
        at_ms: LATER,
    });
    assert!(a.handle(&tick(LATER + 9_999)).is_empty());
    assert_eq!(written(&a.handle(&tick(LATER + 10_000))), vec![(W, home())]);
}

// --------------------------------------------------------- one strike scale ----

#[test]
fn a_window_that_failed_even_the_per_window_fallback_gets_a_strike_and_a_line() {
    let mut a = PlacementAutomaton::new();
    let first = a.assign(W, home(), 0);
    let g = generation(&first);

    let out = a.handle(&DomainEvent::BatchOutcome {
        generation: g,
        failed: vec![W],
        at_ms: LATER,
    });
    assert_eq!(
        out[0],
        PlacementIntent::Diagnostic(Diagnostic::BatchFailed {
            generation: g,
            id: Some(W)
        })
    );
    assert_eq!(written(&out), vec![(W, home())], "and it is tried again");
}

#[test]
fn write_failures_and_resistance_share_one_strike_scale() {
    let mut a = PlacementAutomaton::new();
    let first = a.assign(W, home(), 0);

    // Two silent write failures, then one shove by the application: three strikes.
    let g1 = generation(&first);
    let after1 = a.handle(&DomainEvent::BatchOutcome {
        generation: g1,
        failed: vec![W],
        at_ms: LATER,
    });
    assert!(!struck_out(&after1));

    let g2 = generation(&after1);
    let after2 = a.handle(&DomainEvent::BatchOutcome {
        generation: g2,
        failed: vec![W],
        at_ms: LATER + 1,
    });
    assert!(!struck_out(&after2));

    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 2))));
}

#[test]
fn a_batch_outcome_quoting_an_older_generation_says_nothing() {
    let mut a = PlacementAutomaton::new();
    let stale = generation(&a.assign(W, home(), 0));
    a.assign(W, other(), LATER);

    assert!(a
        .handle(&DomainEvent::BatchOutcome {
            generation: stale,
            failed: vec![W],
            at_ms: LATER + 1,
        })
        .is_empty());
}

// ------------------------------------------------------ the ack accelerates ----

#[test]
fn an_ack_only_brings_the_check_forward() {
    let mut a = PlacementAutomaton::new();
    let g = generation(&a.assign(W, home(), 0));

    // Without it the read would have waited 400 ms.
    assert_eq!(
        verified(&a.handle(&DomainEvent::Ack {
            id: W,
            generation: g,
            at_ms: 3
        })),
        vec![W]
    );
    // Duplicates are known and expected: the contract is arrival, not count.
    for t in [4, 5, 6] {
        assert!(a
            .handle(&DomainEvent::Ack {
                id: W,
                generation: g,
                at_ms: t
            })
            .is_empty());
    }
    // And an ack alone never closes an episode: it carries no rectangle.
    assert_eq!(verified(&a.handle(&tick(500))), vec![W]);
}

#[test]
fn an_ack_quoting_an_older_generation_says_nothing() {
    let mut a = PlacementAutomaton::new();
    let stale = generation(&a.assign(W, home(), 0));
    a.assign(W, other(), 10);

    assert!(a
        .handle(&DomainEvent::Ack {
            id: W,
            generation: stale,
            at_ms: 11
        })
        .is_empty());
}

#[test]
fn with_acks_withheld_entirely_a_placement_still_settles() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    // Nothing arrives at all. The check, not the event, carries correctness.
    assert!(a.handle(&tick(200)).is_empty());
    assert_eq!(verified(&a.handle(&tick(400))), vec![W]);
    assert!(
        a.handle(&moved(HOME, 402)).is_empty(),
        "the read came back right"
    );
    assert!(a.handle(&tick(2_000)).is_empty(), "and it stays closed");
}

#[test]
fn with_acks_withheld_entirely_a_resisting_window_still_reaches_the_floating_layer() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    // The first read lands inside the 500 ms grace, so it only re-applies.
    assert_eq!(verified(&a.handle(&tick(400))), vec![W]);
    let graced = a.handle(&moved(ELSEWHERE, 401));
    assert_eq!(written(&graced), vec![(W, home())]);
    assert!(!struck_out(&graced));

    // Then three checks, three reads, three strikes - the 400 ms constant, and a
    // window off to the floating layer about 1.2 s after grace ran out.
    assert_eq!(verified(&a.handle(&tick(801))), vec![W]);
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, 802))));

    assert_eq!(verified(&a.handle(&tick(1_202))), vec![W]);
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, 1_203))));

    assert_eq!(verified(&a.handle(&tick(1_603))), vec![W]);
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, 1_604))));
}

#[test]
fn with_acks_withheld_entirely_a_drag_still_ends_and_the_window_is_placed() {
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    a.handle(&DomainEvent::DragStarted { id: W, at_ms: 100 });

    assert_eq!(
        written(&a.handle(&tick(10_100))),
        vec![(W, home())],
        "the latch closes on time with no event of any kind"
    );
}

// --------------------------------- the four indistinguishable cases, pinned ----

#[test]
fn case_one_a_self_move_exactly_onto_our_target_reads_as_ours() {
    // Accepted: the damage is zero - the window is where the model wants it. A
    // WinEvent carries nothing but a handle, so the generation cannot travel in it.
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    a.handle(&moved(HOME, LATER));

    let self_move = a.handle(&moved(HOME.translate(1.0, 0.0), LATER + 1));
    assert!(
        self_move.is_empty(),
        "no strike, no correction, no diagnostic"
    );
}

#[test]
fn case_two_a_lost_event_surfaces_at_the_next_check_or_the_next_rescan() {
    // The move away was never reported. Both slower channels still find it.
    let mut by_check = PlacementAutomaton::new();
    by_check.assign(W, home(), 0);
    assert_eq!(verified(&by_check.handle(&tick(400))), vec![W]);
    assert_eq!(
        written(&by_check.handle(&moved(ELSEWHERE, 401))),
        vec![(W, home())]
    );

    let mut by_rescan = PlacementAutomaton::new();
    by_rescan.assign(W, home(), 0);
    by_rescan.handle(&moved(HOME, 10));
    assert_eq!(
        written(&by_rescan.handle(&observed(ELSEWHERE, 1_010))),
        vec![(W, home())],
        "the 1 s rescan is the other net"
    );
}

#[test]
fn case_three_a_silent_write_failure_during_a_self_move_reads_as_resistance() {
    // Our write vanished and the application moved itself in the same instant. One
    // foreign move is all we see - and resistance is the right answer under both
    // readings, so nothing has to tell them apart.
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);

    let out = a.handle(&moved(ELSEWHERE, LATER));
    assert_eq!(written(&out), vec![(W, home())]);
    assert!(!struck_out(&out));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 1))));
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 2))));
}

#[test]
fn case_four_a_drop_we_never_heard_leaves_the_window_uncorrected_until_the_timeout() {
    // MOVESIZEEND lost *and* the mouse hook deaf - real while a UAC prompt or the
    // lock screen is up. Accepted: the frame closes on time, and only on time - 10 s
    // after the window's last move, so a hand still carrying it is never overruled.
    let mut a = PlacementAutomaton::new();
    a.assign(W, home(), 0);
    a.handle(&moved(HOME, 100));
    a.handle(&DomainEvent::DragStarted { id: W, at_ms: 200 });

    for t in [1_000, 3_000, 6_000, 10_100] {
        assert!(
            a.handle(&moved(ELSEWHERE, t)).is_empty(),
            "uncorrected at {t} ms"
        );
    }
    assert!(a.handle(&tick(10_200)).is_empty(), "moving at 10.1 s: still in hand");
    assert!(a.handle(&tick(20_099)).is_empty(), "9.999 s of stillness is not 10 s");
    assert_eq!(written(&a.handle(&tick(20_100))), vec![(W, home())]);
}
