//! One motion model: the bar's tweens ride `ease` curves and `anim-scale = 0` snaps them.
use niriwin::model::ease::Tween;
use niriwin::model::intents::Motion;
use niriwin::shell::motion::{self, Rider};

#[test]
fn anim_scale_zero_snaps_and_nonzero_glides() {
    let _one = crate::PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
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
    let _one = crate::PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
    // The process is shared: bring to rest what earlier tests set moving (a bar's springs,
    // a hosted Frame's drawers), as a process of its own starts.
    for _ in 0..10_000 {
        if !niriwin::shell::widgets::preset::step(0.1) {
            break;
        }
    }
    let hosting = niriwin::shell::frame::hosting();
    niriwin::shell::frame::set_hosting(false);
    let moving = niriwin::shell::moving();
    niriwin::shell::frame::set_hosting(hosting);
    assert!(!moving);
}
