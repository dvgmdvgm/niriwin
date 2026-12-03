//! The panel's one horizontal rule: centre on the anchor, clamp into the work area, left wins.

use niriwin::model::bar::panel_left;

#[test]
fn centred_on_the_anchor() {
    assert_eq!(panel_left(500, 200, 0, 1000), 400);
}

#[test]
fn pushed_in_from_the_right_edge() {
    assert_eq!(panel_left(950, 200, 0, 1000), 800);
}

#[test]
fn pushed_in_from_the_left_edge() {
    assert_eq!(panel_left(30, 200, 100, 1100), 100);
}

#[test]
fn wider_than_the_monitor_the_left_edge_wins() {
    assert_eq!(panel_left(500, 1400, 100, 1100), 100);
}
