//! Table tests for height distribution inside a column and the derived vertical
//! offset, including over-tall columns and top alignment.

use niriwin::model::height::{distribute, vertical_offset, AssignedHeight, HeightInput};

const VH: f64 = 1000.0;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

fn assert_heights(plan_heights: &[f64], want: &[f64], label: &str) {
    assert_eq!(plan_heights.len(), want.len(), "{label}: window count");
    for (got, expect) in plan_heights.iter().zip(want) {
        assert!(close(*got, *expect), "{label}: {plan_heights:?} != {want:?}");
    }
}

#[test]
fn auto_windows_split_what_the_fixed_shares_left_over() {
    let third = VH / 3.0;
    let table: [(&str, &[HeightInput], &[f64], f64); 7] = [
        (
            "a one-window column is not a special case",
            &[HeightInput::auto(0.0)],
            &[1000.0],
            1000.0,
        ),
        (
            "three autos split equally",
            &[
                HeightInput::auto(0.0),
                HeightInput::auto(0.0),
                HeightInput::auto(0.0),
            ],
            &[third, third, third],
            1000.0,
        ),
        (
            "a fixed half, two autos on the remainder",
            &[
                HeightInput::share(0.5, 0.0),
                HeightInput::auto(0.0),
                HeightInput::auto(0.0),
            ],
            &[500.0, 250.0, 250.0],
            1000.0,
        ),
        (
            "only fixed shares: they take theirs and the column overflows",
            &[HeightInput::share(0.7, 0.0), HeightInput::share(0.7, 0.0)],
            &[700.0, 700.0],
            1400.0,
        ),
        (
            "a fixed share below its own floor lands on the floor",
            &[HeightInput::share(0.2, 300.0), HeightInput::auto(0.0)],
            &[300.0, 800.0],
            1100.0,
        ),
        (
            "an auto window below its floor lands on it - legal overflow, not an error",
            &[
                HeightInput::auto(0.0),
                HeightInput::auto(0.0),
                HeightInput::auto(500.0),
            ],
            &[third, third, 500.0],
            third * 2.0 + 500.0,
        ),
        (
            "the fixed shares ate everything: the auto gets its floor and nothing else",
            &[HeightInput::share(1.0, 0.0), HeightInput::auto(120.0)],
            &[1000.0, 120.0],
            1120.0,
        ),
    ];

    for (label, windows, want, total) in table {
        let plan = distribute(VH, windows);
        assert_heights(&plan.heights, want, label);
        assert!(close(plan.total, total), "{label}: total {}", plan.total);
    }
}

#[test]
fn a_column_gaining_a_window_disturbs_only_the_auto_ones() {
    let before = distribute(
        VH,
        &[HeightInput::share(0.5, 0.0), HeightInput::auto(0.0)],
    );
    assert_heights(&before.heights, &[500.0, 500.0], "before");

    let after = distribute(
        VH,
        &[
            HeightInput::share(0.5, 0.0),
            HeightInput::auto(0.0),
            HeightInput::auto(0.0),
        ],
    );
    assert_heights(&after.heights, &[500.0, 250.0, 250.0], "after");
}

#[test]
fn a_fixed_share_dies_with_column_membership() {
    assert_eq!(AssignedHeight::on_leaving_column(), AssignedHeight::Auto);
}

#[test]
fn the_share_is_a_fraction_so_another_monitor_costs_nothing_to_recompute() {
    let windows = [HeightInput::share(0.25, 0.0), HeightInput::auto(0.0)];
    for viewport_h in [1000.0, 1440.0, 2160.0] {
        let plan = distribute(viewport_h, &windows);
        assert!(close(plan.heights[0], viewport_h * 0.25));
        assert!(close(plan.total, viewport_h));
    }
}

#[test]
fn the_vertical_offset_is_the_minimal_shift_bringing_the_focused_window_fully_in() {
    // (window top in column space, window height, expected offset, why)
    let table = [
        (0.0, 400.0, 0.0, "already fully in: no shift at all"),
        (300.0, 400.0, 0.0, "still fully in"),
        (600.0, 400.0, 0.0, "flush with the bottom edge, still no shift"),
        (800.0, 400.0, 200.0, "the smallest shift that brings the bottom in"),
        (1500.0, 200.0, 700.0, "far down an over-tall column"),
        (0.0, 1200.0, 0.0, "taller than the viewport: aligns to the top"),
        (500.0, 1200.0, 500.0, "taller than the viewport, further down"),
        (
            1500.0,
            2000.0,
            1500.0,
            "taller than the viewport wins over the bottom rule",
        ),
    ];

    for (top, h, expected, why) in table {
        let got = vertical_offset(top, h, VH);
        assert!(close(got, expected), "{why}: {got} != {expected}");

        // And the shift really does what it claims: the window's top never leaves the
        // viewport, and its bottom is inside unless the window is taller than the
        // viewport altogether.
        let on_screen_top = top - got;
        assert!(on_screen_top >= -1e-9, "{why}: pushed the top out");
        if h <= VH {
            assert!(on_screen_top + h <= VH + 1e-9, "{why}: bottom still out");
        } else {
            assert!(close(on_screen_top, 0.0), "{why}: not top-aligned");
        }
    }
}

#[test]
fn the_offset_is_computed_from_the_columns_own_windows() {
    // Three windows, the third one focused, in a column taller than the viewport.
    let plan = distribute(
        VH,
        &[
            HeightInput::auto(500.0),
            HeightInput::auto(500.0),
            HeightInput::auto(500.0),
        ],
    );
    assert!(close(plan.total, 1500.0));
    assert!(close(plan.top_of(0), 0.0));
    assert!(close(plan.top_of(2), 1000.0));

    assert!(close(vertical_offset(plan.top_of(0), 500.0, VH), 0.0));
    assert!(close(vertical_offset(plan.top_of(1), 500.0, VH), 0.0));
    assert!(close(vertical_offset(plan.top_of(2), 500.0, VH), 500.0));
}
