//! Dragging a task (or a panel thumbnail) onto a Workspaces pill: what the release asks (pure, no Win32).

use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::tasks::{draggable, release, Released, Request, DRAG_PX};

const W: WindowId = WindowId(7);
const M1: MonitorId = MonitorId(1);
const M2: MonitorId = MonitorId(2);

#[test]
fn only_a_managed_window_can_be_carried() {
    assert_eq!(draggable(Request::Land(W)), Some(W));
    assert_eq!(draggable(Request::Restore(W)), Some(W));
    assert_eq!(draggable(Request::Minimize(W)), Some(W));
    assert_eq!(draggable(Request::Front(W)), None);
    assert_eq!(draggable(Request::Launch("a.exe")), None);
}

#[test]
fn a_drop_on_a_pill_moves_to_that_workspace_of_that_monitor() {
    let from = (10.0, 10.0);
    assert_eq!(release(W, from, (200.0, 12.0), Some((M1, 3))), Released::Move { window: W, monitor: M1, workspace: 3 });
    assert_eq!(release(W, from, (2000.0, 12.0), Some((M2, 0))), Released::Move { window: W, monitor: M2, workspace: 0 });
}

#[test]
fn a_press_that_did_not_travel_is_a_click() {
    let from = (10.0, 10.0);
    assert_eq!(release(W, from, (10.0 + DRAG_PX, 10.0), Some((M1, 1))), Released::Click);
    assert_eq!(release(W, from, (10.0, 10.0), None), Released::Click);
}

#[test]
fn a_drop_away_from_every_pill_does_nothing() {
    assert_eq!(release(W, (10.0, 10.0), (400.0, 300.0), None), Released::Nothing);
}
