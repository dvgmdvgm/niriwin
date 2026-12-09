//! Each tab strip rides its own column's stand-in and catches only while it stands still.
use niriwin::shell::curtain::strip_ride;

#[test]
fn a_strip_rides_its_own_column_and_catches_only_while_it_stands_still() {
    let work = (0, 40, 1600, 1160);
    let rest = (100, 60, 400, 24);
    assert_eq!(strip_ride(rest, None, work), ((100, 60, 400), (0, 400), true), "no stand-in in flight: at rest, catching");
    assert_eq!(strip_ride(rest, Some((250, 84, 400, 900)), work), ((250, 60, 400), (0, 400), false), "in flight: above its stand-in, passing the mouse");
    // The window stays as wide as the column and a region cuts it, so the picture keeps its place.
    assert_eq!(strip_ride(rest, Some((-150, 84, 400, 900)), work), ((-150, 60, 400), (150, 400), false), "cut on the left where the column is cut");
    assert_eq!(strip_ride(rest, Some((1500, 84, 400, 900)), work), ((1500, 60, 400), (0, 100), false), "cut on the right");
}
