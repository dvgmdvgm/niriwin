//! One motion model: the bar's tweens ride `ease` curves and `anim-scale = 0` snaps them.
use niriwin::model::ease::Tween;
use niriwin::model::intents::Motion;
use niriwin::shell::motion::{self, Rider};

#[test]
fn anim_scale_zero_snaps_and_nonzero_glides() {
    let rider = Rider::Mirror(Motion::Workspace { dy: 1.0 });
    motion::set_anim_scale(1.0);
    assert!(motion::curve(rider).ms > 0.0);
    motion::set_anim_scale(0.0);
    assert_eq!(motion::curve(rider).ms, 0.0);
    let mut t = Tween::new([0.0], [0.0], motion::curve(rider));
    motion::glide(&mut t, [50.0], rider);
    assert_eq!(t.pos(), [50.0]);
    assert!(t.settled());
    motion::set_anim_scale(1.0);
}

#[test]
fn at_rest_nothing_reports_moving() {
    assert!(!niriwin::shell::moving());
}
