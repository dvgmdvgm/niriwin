//! Table tests for column width: the preset cycle, the ladder, the gap share, the
//! full-width toggle, and assigned versus actual with its single equalizing pass.
//!
//! Every case drives public functions only. Nothing here reads a private field,
//! sleeps, or touches Win32.

use niriwin::model::width::{
    plan_column_widths, AssignedWidth, ColumnWidth, WidthPreset, CYCLE, DEFAULT_WIDTH,
};

const W: f64 = 1920.0;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6
}

// --- the formula -----------------------------------------------------------

#[test]
fn preset_widths_at_gap_zero_are_the_plain_fractions() {
    let table = [
        (WidthPreset::OneThird, 640.0),
        (WidthPreset::Half, 960.0),
        (WidthPreset::TwoThirds, 1280.0),
        (WidthPreset::Full, 1920.0),
    ];
    for (preset, expected) in table {
        assert!(
            close(preset.width(W, 0.0), expected),
            "{preset:?}: {} != {expected}",
            preset.width(W, 0.0)
        );
    }
}

#[test]
fn the_gap_share_term_does_not_redefine_one_third() {
    // n columns of fraction 1/n tile the work area edge to edge at any gap. That is
    // the whole point of carrying the gap share from day one: turning the gap on
    // later must not change what "one third" means.
    for gap in [0.0, 1.0, 4.0, 10.0, 37.5] {
        let third = WidthPreset::OneThird.width(W, gap);
        assert!(
            close(3.0 * third + 2.0 * gap, W),
            "gap {gap}: three thirds ({third}) plus two gaps != {W}"
        );

        let half = WidthPreset::Half.width(W, gap);
        assert!(close(2.0 * half + gap, W), "gap {gap}: two halves != {W}");

        // Full width is the whole work area at every gap - it has no neighbour to
        // share a gap with.
        assert!(close(WidthPreset::Full.width(W, gap), W), "gap {gap}: full");

        // Two thirds plus one third still tile.
        let two_thirds = WidthPreset::TwoThirds.width(W, gap);
        assert!(close(two_thirds + gap + third, W), "gap {gap}: 2/3 + 1/3");
    }
}

// --- the cycle -------------------------------------------------------------

#[test]
fn the_cycle_is_one_third_half_two_thirds_full_and_wraps() {
    let table = [
        (WidthPreset::OneThird, WidthPreset::Half),
        (WidthPreset::Half, WidthPreset::TwoThirds),
        (WidthPreset::TwoThirds, WidthPreset::Full),
        (WidthPreset::Full, WidthPreset::OneThird), // wrap
    ];
    for (from, to) in table {
        let mut c = ColumnWidth::preset(from);
        c.wider(&CYCLE, from.width(W, 0.0), W, 0.0);
        assert_eq!(c.assigned, AssignedWidth::Preset(to), "wider from {from:?}");

        // And the narrow action is the same ladder walked the other way.
        let mut back = ColumnWidth::preset(to);
        back.narrower(&CYCLE, to.width(W, 0.0), W, 0.0);
        assert_eq!(
            back.assigned,
            AssignedWidth::Preset(from),
            "narrower from {to:?}"
        );
    }
}

#[test]
fn the_cycle_is_a_parameter_and_config_orders_and_subsets_it() {
    // Two rungs: one step is full width and the next wraps to the bottom.
    let two = [WidthPreset::OneThird, WidthPreset::Full];
    let mut c = ColumnWidth::preset(WidthPreset::OneThird);
    c.wider(&two, 640.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Full));
    c.wider(&two, 1920.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::OneThird));
    c.narrower(&two, 640.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Full));

    // The order the file wrote is the order the cycle walks, not the order of the
    // widths: config orders as well as subsets.
    let backwards = [WidthPreset::TwoThirds, WidthPreset::Half, WidthPreset::Full];
    let mut c = ColumnWidth::preset(WidthPreset::TwoThirds);
    c.wider(&backwards, 1280.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Half));

    // A preset the file **subset away** is not on the cycle at all, so stepping from it
    // is the ladder rather than a position - the same answer a custom width gets.
    let mut c = ColumnWidth::preset(WidthPreset::Half);
    c.wider(&two, 960.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Full));
    let mut c = ColumnWidth::preset(WidthPreset::Half);
    c.narrower(&two, 960.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::OneThird));
}

#[test]
fn four_steps_of_the_cycle_return_where_they_started() {
    let mut c = ColumnWidth::new();
    assert_eq!(c.assigned, DEFAULT_WIDTH);
    for _ in 0..CYCLE.len() {
        let actual = c.resolve(W, 0.0);
        c.wider(&CYCLE, actual, W, 0.0);
    }
    assert_eq!(c.assigned, DEFAULT_WIDTH);
}

// --- the ladder ------------------------------------------------------------

#[test]
fn a_custom_width_resumes_at_the_nearest_strictly_wider_preset() {
    // (actual width, wider -> , narrower -> ). Presets at W=1920, gap 0:
    // 640 / 960 / 1280 / 1920.
    let table = [
        (100.0, WidthPreset::OneThird, WidthPreset::Full), // below the bottom rung; narrow wraps
        (639.0, WidthPreset::OneThird, WidthPreset::Full),
        (640.0, WidthPreset::Half, WidthPreset::Full), // exactly a rung: strictly, both ways
        (902.4, WidthPreset::Half, WidthPreset::OneThird), // 47 % -> 1/2, never a remembered index
        (960.0, WidthPreset::TwoThirds, WidthPreset::OneThird),
        (1279.0, WidthPreset::TwoThirds, WidthPreset::Half),
        (1919.0, WidthPreset::Full, WidthPreset::TwoThirds),
        (1920.0, WidthPreset::OneThird, WidthPreset::TwoThirds), // top rung: wide wraps
        (2400.0, WidthPreset::OneThird, WidthPreset::Full), // wider than the viewport is legal
    ];

    for (actual, up, down) in table {
        let mut c = ColumnWidth::custom(actual);
        c.wider(&CYCLE, actual, W, 0.0);
        assert_eq!(c.assigned, AssignedWidth::Preset(up), "wider from {actual}");

        let mut c = ColumnWidth::custom(actual);
        c.narrower(&CYCLE, actual, W, 0.0);
        assert_eq!(
            c.assigned,
            AssignedWidth::Preset(down),
            "narrower from {actual}"
        );
    }
}

#[test]
fn the_ladder_reads_the_actual_width_not_the_custom_number() {
    // The column asked for 700 px and its widest window would not go below 1300.
    // "Wider" climbs from what the column really is, not from what it wanted.
    let mut c = ColumnWidth::custom(700.0);
    c.wider(&CYCLE, 1300.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Full));
}

// --- the full-width toggle -------------------------------------------------

#[test]
fn full_width_toggles_against_the_previous_width() {
    let table: [AssignedWidth; 3] = [
        AssignedWidth::Preset(WidthPreset::OneThird),
        AssignedWidth::Preset(WidthPreset::TwoThirds),
        AssignedWidth::Custom(731.5),
    ];
    for before in table {
        let mut c = match before {
            AssignedWidth::Preset(p) => ColumnWidth::preset(p),
            AssignedWidth::Custom(px) => ColumnWidth::custom(px),
        };
        c.toggle_full();
        assert_eq!(
            c.assigned,
            AssignedWidth::Preset(WidthPreset::Full),
            "toggling {before:?} up"
        );
        c.toggle_full();
        assert_eq!(c.assigned, before, "toggling {before:?} back");
    }
}

#[test]
fn a_full_column_with_nothing_to_restore_falls_back_to_the_default() {
    // Full was reached by the cycle, so the toggle has no previous width to put back.
    let mut c = ColumnWidth::preset(WidthPreset::TwoThirds);
    c.wider(&CYCLE, 1280.0, W, 0.0);
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Full));
    c.toggle_full();
    assert_eq!(c.assigned, DEFAULT_WIDTH);
}

#[test]
fn cycling_after_a_toggle_forgets_the_remembered_width() {
    let mut c = ColumnWidth::custom(731.5);
    c.toggle_full();
    c.narrower(&CYCLE, 1920.0, W, 0.0); // a cycle step moved the width by other means
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::TwoThirds));
    c.toggle_full();
    c.toggle_full();
    assert_eq!(
        c.assigned,
        AssignedWidth::Preset(WidthPreset::TwoThirds),
        "the toggle restores the width it actually replaced, not the stale custom one"
    );
}

// --- assigned versus actual ------------------------------------------------

#[test]
#[allow(clippy::type_complexity)] // it is a table; the tuple *is* the header row
fn actual_width_is_the_widest_landed_and_one_pass_equalizes_the_rest() {
    // (assigned, per-window floors, expected actual, expected equalize, expected landed)
    let table: [(f64, &[f64], f64, &[usize], &[f64]); 6] = [
        // Nobody refuses: no pass at all.
        (640.0, &[0.0, 0.0, 0.0], 640.0, &[], &[640.0, 640.0, 640.0]),
        // A one-window column is not a special case.
        (640.0, &[0.0], 640.0, &[], &[640.0]),
        // A zero-window column is legal arithmetic too.
        (640.0, &[], 640.0, &[], &[]),
        // One window will not go below 700: it becomes the column's width and the
        // other is re-asked at it - one pass.
        (640.0, &[0.0, 700.0], 700.0, &[0], &[700.0, 700.0]),
        // Mixed floors: the widest wins, everything at or under the assigned width is
        // equalized, and the one floor in between is left ragged. Cosmetic, and the
        // only alternative is an iteration that chases a live foreign window.
        (
            640.0,
            &[0.0, 700.0, 660.0],
            700.0,
            &[0],
            &[700.0, 700.0, 660.0],
        ),
        // A floor under the assigned width is not a floor at all.
        (960.0, &[700.0, 300.0], 960.0, &[], &[960.0, 960.0]),
    ];

    for (assigned, floors, actual, equalize, landed) in table {
        let plan = plan_column_widths(assigned, floors);
        assert!(close(plan.actual, actual), "actual for {floors:?}");
        assert_eq!(plan.equalize, equalize, "equalize for {floors:?}");
        assert_eq!(plan.landed.len(), landed.len());
        for (got, want) in plan.landed.iter().zip(landed) {
            assert!(close(*got, *want), "landed for {floors:?}: {:?}", plan.landed);
        }
        // The request is the assigned width. Always, every episode, for every column.
        assert!(close(plan.request, assigned));
    }
}

#[test]
fn the_assigned_width_is_re_requested_and_never_replaced_by_the_actual_one() {
    let floors = [0.0, 700.0];
    let first = plan_column_widths(640.0, &floors);
    assert!(close(first.actual, 700.0));

    // Next episode. The stubborn window still refuses, and the plan is identical:
    // the request is still 640, not the 700 that was observed. Iterating - feeding
    // `actual` back in as the next assigned width - is precisely what does not happen.
    let second = plan_column_widths(640.0, &floors);
    assert_eq!(first, second);
    assert!(close(second.request, 640.0));
}

#[test]
fn a_dropped_floor_is_discovered_for_free() {
    // The terminal changed font, the Electron app dropped its minWidth. Because the
    // assigned width is asked for again every time, the column simply narrows.
    let wide = plan_column_widths(640.0, &[0.0, 700.0]);
    assert!(close(wide.actual, 700.0));
    let narrow = plan_column_widths(640.0, &[0.0, 0.0]);
    assert!(close(narrow.actual, 640.0));
    assert!(narrow.equalize.is_empty());
}

#[test]
fn one_equalizing_pass_never_becomes_two() {
    // The ragged case: a floor strictly between the assigned and the actual width.
    // Applying the plan leaves that window at 660 while the column is 700 wide - and
    // the plan for the *same* inputs still names exactly one pass, never a second
    // one chasing the 40 px. A second pass could only end at the widest window,
    // which is where the loop would live.
    let plan = plan_column_widths(640.0, &[0.0, 700.0, 660.0]);
    assert_eq!(plan.equalize.len(), 1);

    // Feeding the plan's own outcome back in would be the iteration. It is not what
    // the model does - but even if a caller tried, the arithmetic is a fixed point
    // for everything except the ragged window, so there is no convergence to chase.
    let again = plan_column_widths(640.0, &plan.landed);
    assert!(close(again.actual, 700.0));
    assert_eq!(
        again.equalize,
        Vec::<usize>::new(),
        "no window is under the assigned width any more, so a second pass has no work"
    );
}

// --- the lone-column rule --------------------------------------------------

#[test]
fn the_lone_column_rule_gives_back_exactly_what_it_took() {
    let mut c = ColumnWidth::preset(WidthPreset::Half);
    c.fill_alone();
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Full));

    // Running again changes nothing: the rule runs on every relayout, not on a
    // transition somebody has to detect.
    c.fill_alone();
    c.release_alone();
    assert_eq!(c.assigned, AssignedWidth::Preset(WidthPreset::Half));

    // And the release of a column the rule never took is a no-op, not a reset.
    let mut untouched = ColumnWidth::preset(WidthPreset::TwoThirds);
    untouched.release_alone();
    assert_eq!(untouched.assigned, AssignedWidth::Preset(WidthPreset::TwoThirds));
}

#[test]
fn a_width_the_user_names_while_alone_survives_the_rule() {
    // Every width verb ends the hold - otherwise the next relayout would undo it.
    let mut stepped = ColumnWidth::preset(WidthPreset::OneThird);
    stepped.fill_alone();
    stepped.narrower(&CYCLE, W, W, 0.0);
    stepped.fill_alone();
    assert_eq!(
        stepped.assigned,
        AssignedWidth::Preset(WidthPreset::TwoThirds),
        "the rule does not take back a width the user named"
    );
    stepped.release_alone();
    assert_eq!(
        stepped.assigned,
        AssignedWidth::Preset(WidthPreset::TwoThirds),
        "and has nothing to give back either"
    );

    let mut dragged = ColumnWidth::preset(WidthPreset::OneThird);
    dragged.fill_alone();
    dragged.set_custom(700.0);
    dragged.fill_alone();
    assert_eq!(dragged.assigned, AssignedWidth::Custom(700.0));

    // The maximize button restores to what the rule took, not to the shipped default:
    // "restore" means the width the column had before anything made it full.
    let mut toggled = ColumnWidth::preset(WidthPreset::TwoThirds);
    toggled.fill_alone();
    toggled.toggle_full();
    assert_eq!(toggled.assigned, AssignedWidth::Preset(WidthPreset::TwoThirds));
    toggled.fill_alone();
    assert_eq!(toggled.assigned, AssignedWidth::Preset(WidthPreset::TwoThirds));
}

/// Audit 2026-11 (F-LAY-5): a fractional default width smaller than the gap's share
/// (f < g / (W + g)) came out negative: f * (W + g) - g. It is never below f * W.
#[test]
fn a_tiny_fractional_default_width_is_never_negative() {
    use niriwin::model::config::DefaultWidth;
    for (f, w, g) in [(0.006, 1192.0, 8.0), (0.15, 1192.0, 298.0), (0.01, 800.0, 64.0)] {
        let px = DefaultWidth::Fraction(f).column(w, g).resolve(w, g);
        assert!(px > 0.0, "fraction {f} of {w} at gap {g} resolved to {px}");
    }
    // The ordinary arithmetic is untouched: half of a 1192 area at gap 8 is 592.
    assert_eq!(DefaultWidth::Fraction(0.5).column(1192.0, 8.0).resolve(1192.0, 8.0), 592.0);
}
