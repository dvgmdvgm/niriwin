//! A task group's live face: the most urgent window's progress, any flash (pure).

use niriwin::model::tasks::{urgent, Live, Prog};

fn live(progress: Option<(Prog, f32)>, flash: bool) -> Live {
    Live { progress, flash }
}

#[test]
fn a_group_shows_its_most_urgent_progress_and_flashes_if_any_window_does() {
    let all = [
        live(Some((Prog::Indeterminate, 0.0)), false),
        live(Some((Prog::Normal, 0.3)), false),
        live(Some((Prog::Paused, 0.5)), true),
        live(Some((Prog::Error, 0.9)), false),
        live(Some((Prog::Error, 0.1)), false),
    ];
    // error > paused > normal > indeterminate; among equals the last-active window's.
    assert_eq!(urgent(&all).progress, Some((Prog::Error, 0.9)));
    assert_eq!(urgent(&all[..3]).progress, Some((Prog::Paused, 0.5)));
    assert_eq!(urgent(&all[..2]).progress, Some((Prog::Normal, 0.3)));
    assert_eq!(urgent(&all[..1]).progress, Some((Prog::Indeterminate, 0.0)));
    assert!(urgent(&all).flash && !urgent(&all[..2]).flash);
    assert_eq!(urgent(&[]), Live::default());
}
