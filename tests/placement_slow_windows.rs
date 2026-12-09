//! Slow windows are not resisting ones. A window whose own thread is busy does not move
//! when it is told to: it stays exactly where it was, or it takes our move and our
//! size in two separate frames. Neither is a fight, and neither may float it
//! (an Electron app, logs of 2026-12-05 to 2026-12-09: eight strike-outs, each one a
//! busy or hung window, never one that moved itself away).

use niriwin::model::automaton::PlacementAutomaton;
use niriwin::model::episode::LAG_PATIENCE_MS;
use niriwin::model::events::DomainEvent;
use niriwin::model::geom::Rect;
use niriwin::model::ids::WindowId;
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};

const W: WindowId = WindowId(1);
const HOME: Rect = Rect::new(0.0, 0.0, 640.0, 1040.0);
const ELSEWHERE: Rect = Rect::new(300.0, 200.0, 640.0, 1040.0);
const OTHER: Rect = Rect::new(1280.0, 0.0, 640.0, 1040.0);
/// Past the 500 ms grace of a window adopted at 0.
const LATER: u64 = 1_000;

fn other() -> Target {
    Target::MoveAndSize(OTHER)
}

fn moved(frame: Rect, at_ms: u64) -> DomainEvent {
    DomainEvent::WindowMoved { id: W, frame, at_ms }
}

fn hung(at_ms: u64) -> DomainEvent {
    DomainEvent::WindowHung { id: W, at_ms }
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

fn struck_out(intents: &[PlacementIntent]) -> bool {
    intents
        .iter()
        .any(|i| matches!(i, PlacementIntent::Diagnostic(Diagnostic::StruckOut { .. })))
}

/// Settled at `HOME`, past its grace, then told to go to `OTHER` at `LATER`.
fn sent_away() -> PlacementAutomaton {
    let mut a = PlacementAutomaton::new();
    a.assign(W, Target::MoveAndSize(HOME), 0);
    assert!(a.handle(&moved(HOME, 10)).is_empty());
    assert_eq!(written(&a.assign(W, other(), LATER)), vec![(W, other())]);
    a
}

#[test]
fn a_window_still_where_it_was_is_slow_and_costs_no_strike() {
    let mut a = sent_away();
    // Four 400 ms checks, each read finding it exactly where it stood: re-applied every
    // time, never struck - the 12:09 case, three of these floated it in 850 ms.
    for t in [LATER + 400, LATER + 800, LATER + 1_200, LATER + 1_600] {
        let out = a.handle(&moved(HOME, t));
        assert_eq!(written(&out), vec![(W, other())], "re-applied at {t} ms");
        assert!(!struck_out(&out), "no strike at {t} ms");
    }
    // It wakes and takes the move: settled, nothing left to check.
    assert!(a.handle(&moved(OTHER, LATER + 2_000)).is_empty());
    assert!(a.handle(&tick(LATER + 3_000)).is_empty());
}

#[test]
fn a_window_still_where_it_was_past_the_patience_is_struck_as_before() {
    let mut a = sent_away();
    let past = LATER + LAG_PATIENCE_MS;
    assert!(!struck_out(&a.handle(&moved(HOME, past))));
    assert!(!struck_out(&a.handle(&moved(HOME, past + 1))));
    assert!(struck_out(&a.handle(&moved(HOME, past + 2))));
}

#[test]
fn a_window_that_moves_somewhere_new_is_resisting_at_the_usual_pace() {
    let mut a = sent_away();
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 1))));
    assert!(!struck_out(&a.handle(&moved(ELSEWHERE, LATER + 2))));
    assert!(struck_out(&a.handle(&moved(ELSEWHERE, LATER + 3))));
}

#[test]
fn a_hung_window_is_waited_for_and_never_struck() {
    let mut a = sent_away();
    // Hung for twelve seconds - twice the patience. Nothing is struck and nothing more
    // is written: the moves already posted land when it wakes.
    let mut t = LATER + 400;
    while t <= LATER + 2 * LAG_PATIENCE_MS {
        let out = a.handle(&hung(t));
        assert!(out.is_empty(), "nothing at {t} ms");
        t += 400;
    }
    // Awake, still where it was for a moment: slow, and the patience starts again from
    // the last time it was seen hung.
    let out = a.handle(&moved(HOME, t));
    assert_eq!(written(&out), vec![(W, other())]);
    assert!(!struck_out(&out));
    assert!(!struck_out(&a.handle(&moved(HOME, t + 1))));
    assert!(!struck_out(&a.handle(&moved(HOME, t + 2))));
    assert!(a.handle(&moved(OTHER, t + 400)).is_empty(), "and then it arrives");
}

#[test]
fn a_hung_window_is_checked_again_after_the_usual_silence() {
    let mut a = sent_away();
    assert!(a.handle(&hung(LATER + 400)).is_empty());
    assert!(a.handle(&tick(LATER + 799)).is_empty(), "399 ms of silence is not 400");
    let out = a.handle(&tick(LATER + 800));
    assert!(
        out.iter().any(|i| matches!(i, PlacementIntent::VerifyFrame { id } if *id == W)),
        "asked again"
    );
}

#[test]
fn our_size_arriving_after_our_position_is_ours() {
    // The 01:54 case: the move lands first at the old width, the episode closes on the
    // position, then the width we asked for arrives - and was read as the window
    // resizing itself. Our own whole rectangle is never resistance.
    let mut a = sent_away();
    let moved_not_yet_sized = Rect::new(1280.0, 0.0, 400.0, 1040.0);
    assert!(a.handle(&moved(moved_not_yet_sized, LATER + 10)).is_empty());
    for t in [LATER + 20, LATER + 21, LATER + 22, LATER + 23] {
        assert!(a.handle(&moved(OTHER, t)).is_empty(), "ours at {t} ms");
    }
    // And it is now settled at that size: changing it afterwards is resistance again.
    let resized = Rect::new(1280.0, 0.0, 500.0, 1040.0);
    assert!(!struck_out(&a.handle(&moved(resized, LATER + 30))));
    assert!(!struck_out(&a.handle(&moved(resized, LATER + 31))));
    assert!(struck_out(&a.handle(&moved(resized, LATER + 32))));
}
