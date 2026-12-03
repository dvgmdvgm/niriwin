//! Table tests for the strip: a continuous axis, a legal zero-column case, and a
//! one-window column that is not a special case anywhere.

use niriwin::model::geom::Rect;
use niriwin::model::strip::{column_rect, extent, positions, scroll_to_show, window_rect};

const VIEWPORT: Rect = Rect::new(0.0, 0.0, 1920.0, 1040.0);

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

#[test]
#[allow(clippy::type_complexity)] // it is a table; the tuple *is* the header row
fn columns_lay_out_left_to_right_by_their_actual_widths() {
    let table: [(&str, &[f64], f64, &[f64], f64); 5] = [
        ("a zero-column strip is still a strip", &[], 0.0, &[], 0.0),
        ("one column", &[640.0], 0.0, &[0.0], 640.0),
        (
            "three thirds tile the viewport",
            &[640.0, 640.0, 640.0],
            0.0,
            &[0.0, 640.0, 1280.0],
            1920.0,
        ),
        (
            "a column that refused to narrow pushes everything right of it",
            &[640.0, 900.0, 640.0],
            0.0,
            &[0.0, 640.0, 1540.0],
            2180.0,
        ),
        (
            "a nonzero gap goes between the columns, not inside them",
            &[640.0, 640.0],
            10.0,
            &[0.0, 650.0],
            1290.0,
        ),
    ];

    for (label, widths, gap, want_positions, want_extent) in table {
        let got = positions(widths, gap);
        assert_eq!(got.len(), want_positions.len(), "{label}");
        for (a, b) in got.iter().zip(want_positions) {
            assert!(close(*a, *b), "{label}: {got:?} != {want_positions:?}");
        }
        assert!(close(extent(widths, gap), want_extent), "{label}: extent");
    }
}

#[test]
fn scrolling_is_continuous_and_moves_as_little_as_it_must() {
    // (label, column x, column width, current offset, expected new offset)
    let table = [
        ("already fully in view", 0.0, 640.0, 0.0, 0.0),
        ("still fully in view", 640.0, 640.0, 0.0, 0.0),
        ("just off the right edge", 1600.0, 640.0, 0.0, 320.0),
        ("scrolled past on the left, comes back to its own edge", 0.0, 640.0, 900.0, 0.0),
        (
            "a fractional offset is a real position, not an error state",
            1600.0,
            640.0,
            123.456,
            320.0,
        ),
        (
            "a column wider than the viewport aligns to its left edge",
            640.0,
            2400.0,
            0.0,
            640.0,
        ),
    ];

    for (label, x, w, from, want) in table {
        let got = scroll_to_show(x, w, VIEWPORT.w, from);
        assert!(close(got, want), "{label}: {got} != {want}");
    }
}

#[test]
fn a_fractional_offset_lands_a_column_at_a_fractional_position() {
    let r = column_rect(1280.0, 640.0, 123.5, VIEWPORT);
    assert!(close(r.x, 1156.5));
    assert!(close(r.w, 640.0));
    assert!(close(r.h, VIEWPORT.h), "a column spans the viewport's height");
}

#[test]
fn a_window_rides_its_column_with_the_columns_vertical_offset() {
    let column = column_rect(0.0, 640.0, 0.0, VIEWPORT);

    // Second window of an over-tall column, with the column scrolled by 500.
    let r = window_rect(column, 1000.0, 500.0, 500.0);
    assert_eq!(r, Rect::new(0.0, 500.0, 640.0, 500.0));

    // The window shares the column's width - a column with a ragged right edge
    // inside it would make "a stack of windows sharing one width" untrue.
    assert!(close(r.w, column.w));
}

#[test]
fn the_focused_column_is_followed_by_niris_three_centering_modes() {
    use niriwin::model::config::CenterFocusedColumn::{self, Always, Never, OnOverflow};
    use niriwin::model::strip::follow_offset;
    let wide = [1200.0, 1200.0, 1200.0];
    let narrow = [640.0, 640.0, 640.0, 640.0];
    // (label, mode, widths, target, previous, current offset, expected offset) on a 1920 view
    let table: [(&str, CenterFocusedColumn, &[f64], usize, Option<usize>, f64, f64); 9] = [
        ("never: the minimal shift", Never, &wide, 1, Some(0), 0.0, 480.0),
        ("never: a column in view costs nothing", Never, &narrow, 1, Some(0), 0.0, 0.0),
        ("always: centred", Always, &wide, 1, Some(0), 0.0, 840.0),
        ("always: centred even when in view", Always, &narrow, 1, Some(0), 0.0, 0.0),
        ("always: wider than the view aligns left", Always, &[2500.0], 0, None, 100.0, 0.0),
        ("on-overflow: the pair does not fit, centred", OnOverflow, &wide, 1, Some(0), 0.0, 840.0),
        ("on-overflow: coming from the right, the right neighbour counts", OnOverflow, &wide, 1, Some(2), 2400.0 - 720.0, 840.0),
        ("on-overflow: the pair fits, the minimal shift", OnOverflow, &narrow, 3, Some(2), 0.0, 640.0),
        ("on-overflow: no previous column, the minimal shift", OnOverflow, &wide, 1, None, 0.0, 480.0),
    ];
    for (label, mode, widths, idx, prev, from, want) in table {
        let xs = positions(widths, 0.0);
        let got = follow_offset(mode, &xs, widths, idx, prev, 1920.0, from);
        assert!(close(got, want), "{label}: {got} != {want}");
    }
}
