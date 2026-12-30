//! Several windows in one column, at the seam: **chords in, placement intents out**.
//!
//! Note: `examples/` are built only by the full suite, not by `--test it column::` (widget-looks ticket 16).
//!
//! Consume and expel, focus walking the column, heights splitting themselves, a fixed
//! share that dies with column membership, and an over-tall column that stays legal.
//! No Win32, no sleeping, no private field: the tests know the model only through the
//! two enums that cross the seam, plus the one public call ticket 28's mouse gesture
//! will make.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::height::{distribute, AssignedHeight, HeightInput};
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{
    chord, Bindings, Gate, Verdict, SHIFT, VK_LEFT, VK_NEXT, VK_OEM_COMMA, VK_OEM_PERIOD, VK_PRIOR, VK_RIGHT, WIN,
};
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};
use niriwin::model::layout::Layout;
/// The lift in screen px, at every overview zoom.
const LIFT_PX: f64 = niriwin::model::layout::LIFT_PX;
use niriwin::model::overview;

const MON: MonitorId = MonitorId(1);
/// 1200x940 with a 40 px taskbar. Every third, half and quarter of both axes lands on
/// a whole number, so every assertion below can be exact.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const THIRD: f64 = 400.0;
/// The viewport's height, which is what a column has to divide between its windows.
const VH: f64 = 900.0;

const CONSUME: Chord = Chord {
    vk: VK_OEM_PERIOD,
    modifiers: WIN,
};
const EXPEL: Chord = Chord {
    vk: VK_OEM_PERIOD,
    modifiers: WIN | SHIFT,
};
/// `Win+,` / `Win+.`: niri's `consume-or-expel-window-left/right`. `CONSUME` above is the
/// right-hand one under its old name, for the chord-table and no-op tests.
const SEND_LEFT: Chord = Chord {
    vk: VK_OEM_COMMA,
    modifiers: WIN,
};
const SEND_RIGHT: Chord = CONSUME;
/// A spare chord the pull verb is bound to: `consume-window-from-right` ships unbound.
const PULL: Chord = Chord {
    vk: 0x7C, // F13
    modifiers: WIN,
};
const UP: Chord = Chord {
    vk: VK_PRIOR,
    modifiers: WIN,
};
const DOWN: Chord = Chord {
    vk: VK_NEXT,
    modifiers: WIN,
};
const LEFT: Chord = Chord {
    vk: VK_LEFT,
    modifiers: WIN,
};
const RIGHT: Chord = Chord {
    vk: VK_RIGHT,
    modifiers: WIN,
};
const MOVE_RIGHT: Chord = Chord {
    vk: VK_RIGHT,
    modifiers: WIN | SHIFT,
};

fn attrs(id: u64) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    clock: u64,
}

impl Bench {
    /// `n` plain windows, born left to right, so the strip's order is 1..=n and the
    /// user is looking at the first one.
    fn with(n: u64) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            clock: 1_000,
        };
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: DESKTOP,
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: DESKTOP,
            at_ms: 0,
        });
        for i in 1..=n {
            b.feed(DomainEvent::WindowObserved {
                attrs: attrs(i),
                frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0),
                minimized: false,
                monitor: MON,
                at_ms: i,
            });
        }
        b.feed(DomainEvent::FocusObserved {
            id: WindowId(1),
            monitor: MON,
            has_owner: false,
            at_ms: 100,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
        // Overview's thumbnail flight lands at once here (the shell's `DragFlightSettled`), so the
        // picture a test reads is the settled one; its answer is not part of `out`.
        if self.layout.overview_open() {
            for i in &out {
                if let PlacementIntent::Overlay { hints, .. } = i {
                    for h in hints {
                        if let niriwin::model::intents::OverlayHint::DragFlight { id, .. } = h {
                            self.layout.handle(&DomainEvent::DragFlightSettled { id: *id, at_ms: 0 });
                        }
                    }
                }
            }
        }
        out
    }

    fn press(&mut self, c: Chord) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Key { chord: c, at_ms })
    }

    /// The window landed where it was put but **would not go that short**: reality's
    /// own fact, like its title, and never a strike (issue 17, one axis down).
    fn refuse_height(&mut self, id: u64, floor: f64) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        let Some(Target::MoveAndSize(r)) = self.placed.get(&WindowId(id)).copied() else {
            panic!("window {id} is parked and cannot report a frame");
        };
        self.feed(DomainEvent::WindowMoved {
            id: WindowId(id),
            frame: Rect::new(r.x, r.y, r.w, floor),
            at_ms,
        })
    }

    /// Where the window was last asked to be - `None` for a parked one, which by the
    /// DPI order rule is never given a size at all.
    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    fn parked(&self, id: u64) -> bool {
        self.rect(id).is_none()
    }

    /// The strip as the user sees it: every window on screen, with its rectangle.
    fn on_screen(&self) -> Vec<(u64, Rect)> {
        self.placed
            .iter()
            .filter_map(|(id, t)| match t {
                Target::MoveAndSize(r) => Some((id.0, *r)),
                Target::MoveOnly { .. } => None,
            })
            .collect()
    }

    /// Three windows in one column, focused on the last of them.
    fn one_column_of_three(&mut self) {
        self.consume();
        self.consume();
    }

    /// **The right-hand neighbour joins the focused column, focused** - the arrangement
    /// every bench below builds columns with: one step right, then `Win+,` sends that
    /// window into the column it came from, at the bottom.
    fn consume(&mut self) -> Vec<PlacementIntent> {
        self.press(RIGHT);
        self.press(SEND_LEFT)
    }

    /// The pull verb, `consume-window-from-right` (niri's `consume-window-into-column`):
    /// unbound by default, so bound here to a spare chord first - with the bench's own
    /// airless layout, which a configure would otherwise reset to the shipped gaps.
    fn pull(&mut self) -> Vec<PlacementIntent> {
        let cfg = niriwin::model::config::Config::parse(
            "[layout]\ngap = 0\nmargin = 0\n[bindings]\nconsume-window-from-right = \"Win+F13\"\n",
        );
        assert!(self.layout.configure(&cfg, &[]).is_empty());
        self.press(PULL)
    }
}

fn rects(intents: &[PlacementIntent]) -> Vec<WindowId> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::Batch(b) => b.entries().iter().map(|e| e.id).collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn lost(intents: &[PlacementIntent]) -> Vec<WindowId> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Release { id } => Some(*id),
            PlacementIntent::Diagnostic(Diagnostic::StruckOut { id, .. }) => Some(*id),
            _ => None,
        })
        .collect()
}

fn focused(out: &[PlacementIntent]) -> Vec<u64> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::Focus { id } => Some(id.0),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------- the chord table

#[test]
fn the_column_membership_verbs_have_their_own_rows_in_the_flat_table() {
    let b = Bindings::new();
    for (c, action) in [
        (CONSUME, Action::ConsumeOrExpelWindowRight),
        (EXPEL, Action::ExpelWindowToRight),
        (UP, Action::FocusWindowUp),
        (DOWN, Action::FocusWindowDown),
    ] {
        assert_eq!(b.action(c), Some(action), "{c:?}");
        // Not Snap chords, so they are ours whatever holds the foreground - the column
        // they address exists either way. Win-based, so masked.
        assert_eq!(
            b.lookup(c, Gate::default()),
            Verdict {
                swallow: true,
                queue: true,
                mask: true,
                record: false,
                ends_keytips: false
            },
            "{c:?}"
        );
    }
    // The membership pair sits on the period, and the column walk on the page keys -
    // the vertical arrows belong to the workspace axis, the program's other vertical thing.
    assert_eq!(b.action(chord(WIN, 0x26)), Some(Action::WorkspaceUp));
}

// ---------------------------------------------------------------- consume and expel

#[test]
fn consume_merges_the_neighbour_into_the_column_and_expel_splits_it_back_out() {
    let mut b = Bench::with(2);
    let apart = vec![
        (1, Rect::new(0.0, 0.0, THIRD, VH)),
        (2, Rect::new(THIRD, 0.0, THIRD, VH)),
    ];
    assert_eq!(b.on_screen(), apart, "two columns of one, as they were born");

    // The neighbour joins the column and shares its width; the focus stays on the window
    // the user was on (niri's `consume-window-into-column`, the owner's call 2026-12-08).
    let out = b.pull();
    assert!(focused(&out).is_empty(), "{out:?}");
    assert_eq!(
        b.on_screen(),
        vec![
            (1, Rect::new(0.0, 0.0, THIRD, VH / 2.0)),
            (2, Rect::new(0.0, VH / 2.0, THIRD, VH / 2.0)),
        ],
        "one column, one width, the viewport height split equally"
    );

    // And back out into its own column, at the default width, in the same place on the
    // strip it came from - expelled from the window that came over.
    b.press(DOWN);
    b.press(EXPEL);
    assert_eq!(b.on_screen(), apart);
}

/// **niri's `consume-or-expel-window-left`** (`Win+,`): the window the user is on goes into
/// the column on its left, at the bottom, and keeps the focus; pressed again in a column
/// of two it is expelled to its own column on the left, still focused.
#[test]
fn consume_or_expel_sends_the_users_window_into_the_neighbour_and_focus_follows_it() {
    let mut b = Bench::with(2);
    b.press(RIGHT);
    let out = b.press(SEND_LEFT);
    assert_eq!(focused(&out), Vec::<u64>::new(), "focus never left window 2: {out:?}");
    assert_eq!(
        b.on_screen(),
        vec![
            (1, Rect::new(0.0, 0.0, THIRD, VH / 2.0)),
            (2, Rect::new(0.0, VH / 2.0, THIRD, VH / 2.0)),
        ],
        "window 2 joined column 1 at the bottom"
    );
    assert_eq!(focused(&b.press(UP)), vec![1], "and it is the column's focused window");
    b.press(DOWN);

    let out = b.press(SEND_LEFT);
    assert!(focused(&out).is_empty(), "{out:?}");
    assert_eq!(
        b.on_screen(),
        vec![(1, Rect::new(THIRD, 0.0, THIRD, VH)), (2, Rect::new(0.0, 0.0, THIRD, VH))],
        "in a column of two it is expelled to the left instead"
    );

    // The right hand is the mirror.
    let out = b.press(SEND_RIGHT);
    assert!(focused(&out).is_empty(), "{out:?}");
    assert_eq!(b.on_screen()[1].1, Rect::new(0.0, VH / 2.0, THIRD, VH / 2.0), "window 2 under window 1");
}

/// **Consuming leaves the focus where the user is** (niri's `consume-window-into-column`):
/// the neighbour's window comes over, the user's own window keeps the focus.
#[test]
fn consume_leaves_the_focus_on_the_users_window() {
    let mut b = Bench::with(2);
    let out = b.pull();
    assert!(focused(&out).is_empty(), "focus stays on window 1: {out:?}");
    assert_eq!(focused(&b.press(DOWN)), vec![2], "the pulled window sits below it");
}

#[test]
fn a_minimized_window_gives_its_band_of_the_column_to_the_ones_still_on_the_desktop() {
    let mut b = Bench::with(2);
    b.consume();
    let split = vec![
        (1, Rect::new(0.0, 0.0, THIRD, VH / 2.0)),
        (2, Rect::new(0.0, VH / 2.0, THIRD, VH / 2.0)),
    ];
    assert_eq!(b.on_screen(), split);

    // A band is not held open for a window in the taskbar. The column keeps its width
    // - one of its windows is still on the desktop - and that window takes the whole
    // of its height instead of staring at an empty half.
    b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(2),
        minimized: true,
        at_ms: 5_000,
    });
    assert_eq!(
        b.placed[&WindowId(1)],
        Target::MoveAndSize(Rect::new(0.0, 0.0, THIRD, VH)),
        "the one window left takes the whole column"
    );

    b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(2),
        minimized: false,
        at_ms: 5_001,
    });
    assert_eq!(b.on_screen(), split, "and the band comes back where it was");
}

#[test]
fn the_horizontal_axis_steps_over_a_collapsed_column_in_one_press() {
    let mut b = Bench::with(4);
    b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(2),
        minimized: true,
        at_ms: 5_000,
    });

    // One press, not two. A column of no width is a hole nobody can see, and stopping
    // in it reads as a keystroke that did nothing at all.
    assert_eq!(focused(&b.press(RIGHT)), vec![3]);
    assert_eq!(focused(&b.press(LEFT)), vec![1]);

    // Carrying a column across the hole is one press too: swapping with a column of no
    // width moves the picture not at all, so the column is lifted past it instead.
    b.press(MOVE_RIGHT);
    for (id, x) in [(3, 0.0), (1, THIRD), (4, THIRD * 2.0)] {
        assert_eq!(
            b.placed[&WindowId(id)],
            Target::MoveAndSize(Rect::new(x, 0.0, THIRD, VH)),
            "window {id} after the column was carried past the collapsed one"
        );
    }
}

#[test]
fn the_round_trip_repeats_without_drifting() {
    let mut b = Bench::with(2);
    let apart = b.on_screen();

    for _ in 0..3 {
        b.pull();
        b.press(DOWN);
        b.press(EXPEL);
        // Expel left the focus on the window it pushed out, which is the right-hand
        // column; consuming again is counted from wherever the user is.
        b.press(LEFT);
    }
    assert_eq!(b.on_screen(), apart);
}

#[test]
fn a_one_window_column_is_not_a_special_case() {
    let mut b = Bench::with(1);
    let alone = vec![(1, Rect::new(0.0, 0.0, THIRD, VH))];
    assert_eq!(b.on_screen(), alone, "a lone window is a column like any other");

    // Nothing to consume, nothing to expel, nowhere to walk - and every one of them is
    // an ordinary no-op rather than a branch with a different outcome.
    for c in [CONSUME, EXPEL, UP, DOWN] {
        assert!(b.press(c).is_empty(), "{c:?} moved something");
        assert_eq!(b.on_screen(), alone);
    }
}

#[test]
fn consume_takes_the_neighbours_focused_window_not_whatever_is_at_its_top() {
    let mut b = Bench::with(3);
    // Build [1] [2,3] with the neighbour focused on window 3, then pull from it.
    b.press(RIGHT);
    b.consume();
    b.press(LEFT);
    let out = b.pull();

    assert!(focused(&out).is_empty(), "the focus stays on window 1: {out:?}");
    assert_eq!(focused(&b.press(DOWN)), vec![3], "the window the user could see came over");
    assert_eq!(
        b.on_screen(),
        vec![
            (1, Rect::new(0.0, 0.0, THIRD, VH / 2.0)),
            (2, Rect::new(THIRD, 0.0, THIRD, VH)),
            (3, Rect::new(0.0, VH / 2.0, THIRD, VH / 2.0)),
        ]
    );
}

// ---------------------------------------------------------------- heights

#[test]
fn auto_heights_split_equally_and_a_fixed_share_takes_its_own_first() {
    let mut b = Bench::with(3);
    b.one_column_of_three();
    assert_eq!(
        b.on_screen(),
        vec![
            (1, Rect::new(0.0, 0.0, THIRD, 300.0)),
            (2, Rect::new(0.0, 300.0, THIRD, 300.0)),
            (3, Rect::new(0.0, 600.0, THIRD, 300.0)),
        ],
        "three autos, three equal thirds of the viewport"
    );

    // The mouse (ticket 28) pins the first window at half the viewport's height. The
    // remainder redistributes between the autos and nothing else moves.
    b.clock += 1;
    let at = b.clock;
    let out = b
        .layout
        .set_window_height(WindowId(1), AssignedHeight::Share(0.5), at);
    for i in &out {
        if let PlacementIntent::Batch(batch) = i {
            for e in batch.entries() {
                b.placed.insert(e.id, e.target);
            }
        }
    }
    assert_eq!(
        b.on_screen(),
        vec![
            (1, Rect::new(0.0, 0.0, THIRD, 450.0)),
            (2, Rect::new(0.0, 450.0, THIRD, 225.0)),
            (3, Rect::new(0.0, 675.0, THIRD, 225.0)),
        ]
    );
}

#[test]
fn a_column_gaining_a_window_disturbs_only_the_auto_ones() {
    let mut b = Bench::with(3);
    b.consume(); // [1,2] [3]
    b.clock += 1;
    let at = b.clock;
    b.layout
        .set_window_height(WindowId(1), AssignedHeight::Share(0.5), at);

    // A third window arrives in the column. The fixed share holds its own; only the
    // autos give way.
    b.press(LEFT);
    b.consume();
    assert_eq!(
        b.on_screen(),
        vec![
            (1, Rect::new(0.0, 0.0, THIRD, 450.0)),
            (2, Rect::new(0.0, 450.0, THIRD, 225.0)),
            (3, Rect::new(0.0, 675.0, THIRD, 225.0)),
        ]
    );
}

#[test]
fn a_fixed_share_dies_with_the_windows_membership_of_the_column() {
    let mut b = Bench::with(3);
    b.one_column_of_three();
    b.clock += 1;
    let at = b.clock;
    b.layout
        .set_window_height(WindowId(1), AssignedHeight::Share(0.25), at);

    // Walk up to the window holding the share and push it out of the column.
    b.press(UP);
    b.press(UP);
    b.press(EXPEL);

    assert_eq!(
        b.on_screen(),
        vec![
            // Auto again the moment it left, so alone in its column it takes the whole
            // viewport height - not a quarter of it.
            (1, Rect::new(THIRD, 0.0, THIRD, VH)),
            (2, Rect::new(0.0, 0.0, THIRD, VH / 2.0)),
            (3, Rect::new(0.0, VH / 2.0, THIRD, VH / 2.0)),
        ]
    );
}

#[test]
fn the_request_is_the_share_and_the_floor_is_only_ever_reality_s() {
    // The model asks for the share on every placement and never for the floor - the
    // same rule the widths follow one axis over, and the reason a window whose minimum
    // dropped is discovered for free instead of being asked for its old floor forever.
    let plan = distribute(
        VH,
        &[
            HeightInput::share(0.5, 700.0),
            HeightInput::auto(800.0),
            HeightInput::auto(0.0),
        ],
    );
    assert_eq!(plan.requests, vec![450.0, 225.0, 225.0]);
    assert_eq!(plan.heights, vec![700.0, 800.0, 225.0]);
    assert_eq!(plan.total, 1725.0, "the column's height is the sum");
}

#[test]
fn mixed_height_floors_get_exactly_one_pass_and_never_a_second() {
    /// One case: a label, the column's windows, what the one pass gives them, and what
    /// a second pass would have given the window at index 1 - `None` where the two
    /// answers coincide.
    type Case<'a> = (&'a str, &'a [HeightInput], &'a [f64], Option<f64>);

    let table: [Case; 4] = [
        (
            "one auto on its floor: the others keep the share they were given",
            &[
                HeightInput::auto(0.0),
                HeightInput::auto(0.0),
                HeightInput::auto(800.0),
            ],
            &[300.0, 300.0, 800.0],
            // Re-dividing what is left of the viewport would have given 50 each.
            Some(50.0),
        ),
        (
            "a fixed share on a floor of its own does not move the autos either",
            &[
                HeightInput::share(0.5, 700.0),
                HeightInput::auto(0.0),
                HeightInput::auto(0.0),
            ],
            &[700.0, 225.0, 225.0],
            Some(100.0),
        ),
        (
            "a floor under the share is not a floor at all",
            &[HeightInput::auto(400.0), HeightInput::auto(400.0)],
            &[450.0, 450.0],
            None,
        ),
        (
            "two windows, one immovable: the other keeps half the viewport",
            &[HeightInput::auto(600.0), HeightInput::auto(0.0)],
            &[600.0, 450.0],
            Some(300.0),
        ),
    ];

    for (label, windows, want, iterated) in table {
        let plan = distribute(VH, windows);
        assert_eq!(plan.heights, want, "{label}");
        assert_eq!(
            plan.total,
            want.iter().sum::<f64>(),
            "{label}: the column's height is the sum of its windows'"
        );
        // The point of the row: an iterated pass would be a different, and wrong,
        // answer, and the model must not produce it.
        if let Some(second_pass) = iterated {
            assert_ne!(plan.heights[1], second_pass, "{label}: a second pass sneaked in");
        }
    }
}

// ---------------------------------------------------------- the over-tall column

/// Three windows that will not go below 500 px in a 900 px viewport: 1500 px of column
/// in a viewport that can show 900 of it.
fn over_tall() -> Bench {
    let mut b = Bench::with(3);
    b.one_column_of_three();
    for id in [1, 2, 3] {
        b.refuse_height(id, 500.0);
    }
    b
}

#[test]
fn focus_walks_the_column_and_it_shifts_minimally_to_show_the_window() {
    let mut b = over_tall();

    // Focus is on the last window, so the column is shifted up by exactly enough to
    // bring it in: 1000 + 500 - 900 = 600, and not one pixel more.
    assert_eq!(b.rect(3), Some(Rect::new(0.0, 400.0, THIRD, 300.0)));
    assert_eq!(b.rect(2), Some(Rect::new(0.0, -100.0, THIRD, 300.0)));
    assert!(b.parked(1), "the top window is off the viewport, not gone");

    // One window up: the shift is the smallest that shows window 2 whole, so window 1
    // comes back peeking rather than jumping to the top of the column.
    let out = b.press(UP);
    assert_eq!(focused(&out), vec![2]);
    assert_eq!(b.rect(2), Some(Rect::new(0.0, 400.0, THIRD, 300.0)));
    assert_eq!(b.rect(1), Some(Rect::new(0.0, -100.0, THIRD, 300.0)));
    assert!(b.parked(3));

    // And at the top of the column the shift is zero: a window already fully in view
    // costs no movement at all.
    let out = b.press(UP);
    assert_eq!(focused(&out), vec![1]);
    assert_eq!(b.rect(1), Some(Rect::new(0.0, 0.0, THIRD, 300.0)));
    assert_eq!(b.rect(2), Some(Rect::new(0.0, 500.0, THIRD, 300.0)));
    assert!(b.parked(3));

    // The ends of the column are the ends of the column.
    let out = b.press(UP);
    assert!(focused(&out).is_empty() && rects(&out).is_empty());

    for _ in 0..2 {
        b.press(DOWN);
    }
    assert_eq!(b.rect(3), Some(Rect::new(0.0, 400.0, THIRD, 300.0)));
    let out = b.press(DOWN);
    assert!(focused(&out).is_empty() && rects(&out).is_empty());
}

#[test]
fn an_over_tall_column_keeps_every_window_and_flips_no_mode() {
    let mut b = over_tall();

    // Walking the whole column, twice, in both directions: nothing is released, nothing
    // is struck out, and no window is ever asked for a sliver of a height. Switching
    // the column to tabbed would be the user's remedy and is never the program's
    // answer - there is no code path here that could take it.
    for c in [UP, UP, DOWN, DOWN, UP, DOWN] {
        let out = b.press(c);
        assert!(lost(&out).is_empty(), "a window left the column");
        for id in [1, 2, 3] {
            if let Some(r) = b.rect(id) {
                assert_eq!(r.x, 0.0, "window {id} left the column");
                assert_eq!(r.w, THIRD, "window {id} stopped sharing the column's width");
                assert_eq!(
                    r.h, 300.0,
                    "window {id} was asked for something other than its share"
                );
            }
        }
    }

    // Every one of the three is still there and reachable: the two that are parked at
    // any moment are parked because their own rectangle is off the viewport, which is
    // parking reason one and not a fourth reason invented for the Y axis.
    b.press(UP);
    b.press(UP);
    assert!(!b.parked(1) && !b.parked(2) && b.parked(3));
    b.press(DOWN);
    b.press(DOWN);
    assert!(b.parked(1) && !b.parked(2) && !b.parked(3));
}

#[test]
fn a_window_sitting_on_its_own_floor_does_not_make_the_strip_write_forever() {
    let mut b = over_tall();

    // The window reports its refused height again, exactly as the 1 s rescan will. The
    // model asked for the share, not for the floor, so "it came back bigger" still
    // reads as reality's fact - and the arithmetic it feeds has not changed, so there
    // is nothing to write.
    for _ in 0..3 {
        for id in [2, 3] {
            let out = b.refuse_height(id, 500.0);
            assert!(rects(&out).is_empty(), "window {id} re-opened an episode");
        }
    }
}

#[test]
fn a_window_taller_than_the_viewport_aligns_with_its_top_edge() {
    let mut b = Bench::with(2);
    b.consume();
    // A window that will not go below 1200 px in a 900 px viewport. "Fully in" is
    // unreachable, so the only thing it can mean is the top edge.
    b.refuse_height(2, 1200.0);

    // Its top is at 450 in the column and the column shifted by exactly 450: flush with
    // the viewport's top edge, and no attempt at the impossible "bottom in too".
    assert_eq!(b.rect(2), Some(Rect::new(0.0, 0.0, THIRD, VH / 2.0)));
    assert!(b.parked(1), "the window above it went off the top, not away");
}

#[test]
fn a_column_over_a_monitor_seam_keeps_its_rectangle_and_is_named_in_a_seam_cut() {
    use niriwin::model::events::PointerInput;
    use niriwin::model::intents::OverlayHint;
    // The same monitor with a neighbour on its right: the strip's fourth third hangs
    // over the seam once the wheel has moved it.
    let mut b = Bench::with(4);
    let own = MonitorDesc {
        id: MON,
        bounds: DESKTOP,
        work_area: WORK,
        scale: 1.0,
        primary: true,
        key: None,
    };
    let neighbour = MonitorDesc {
        id: MonitorId(2),
        bounds: Rect::new(1200.0, 0.0, 1200.0, 940.0),
        work_area: Rect::new(1200.0, 0.0, 1200.0, 900.0),
        scale: 1.0,
        primary: false,
        key: None,
    };
    b.feed(DomainEvent::Topology {
        monitors: vec![own, neighbour],
        desktop: Rect::new(0.0, 0.0, 2400.0, 940.0),
        at_ms: 200,
    });
    let mut cut = None;
    for (i, at_ms) in (300..).step_by(10).take(6).enumerate() {
        let input = if i == 0 {
            PointerInput::Moved { x: 600.0, y: 400.0 }
        } else {
            PointerInput::Wheel { shift: false, horizontal: true, delta: 50 }
        };
        for intent in b.feed(DomainEvent::Pointer { input, at_ms }) {
            if let PlacementIntent::Overlay { monitor, hints } = intent {
                for h in hints {
                    if let OverlayHint::SeamCut { id, whole, visible, .. } = h {
                        cut = Some((monitor, id, whole, visible));
                    }
                }
            }
        }
    }
    let (monitor, id, whole, visible) = cut.expect("a column hangs over the seam");
    assert_eq!(monitor, MON);
    assert!(whole.right() > DESKTOP.right() && visible.right() == DESKTOP.right());
    assert_eq!(b.rect(id.0), Some(whole), "it is sent to its whole rectangle");
}

#[test]
fn a_curtain_episode_that_ends_over_the_seam_publishes_the_cut_from_its_first_intents() {
    use niriwin::model::intents::OverlayHint;
    let mut b = Bench::with(4);
    let neighbour = MonitorDesc {
        id: MonitorId(2),
        bounds: Rect::new(1200.0, 0.0, 1200.0, 940.0),
        work_area: Rect::new(1200.0, 0.0, 1200.0, 900.0),
        scale: 1.0,
        primary: false,
        key: None,
    };
    b.feed(DomainEvent::Topology {
        monitors: vec![
            MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None },
            neighbour,
        ],
        desktop: Rect::new(0.0, 0.0, 2400.0, 940.0),
        at_ms: 200,
    });
    // Everything lands where it was asked, so the next scroll opens an episode.
    let placed: Vec<(WindowId, Target)> = b.placed.iter().map(|(i, t)| (*i, *t)).collect();
    for (id, t) in placed {
        if let Target::MoveAndSize(frame) = t {
            b.feed(DomainEvent::WindowMoved { id, frame, at_ms: 500 });
        }
    }
    // Widening the first column pushes the third over the seam: the episode's final
    // layout has a crossing column that the starting one did not.
    let out = b.press(Chord { vk: 0x54, modifiers: WIN });
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::RaiseCurtain { .. })), "{out:?}");
    let cut = out.iter().any(|i| {
        matches!(i, PlacementIntent::Overlay { hints, .. }
            if hints.iter().any(|h| matches!(h, OverlayHint::SeamCut { .. })))
    });
    assert!(cut, "the cut for the episode's final layout is in its first intents: {out:?}");

    // Overview needs no special case: the windows have not moved, so the cut is not
    // withdrawn while it is up (a withdrawn cut would uncut the window under it).
    let out = b.press(Chord { vk: 0x41, modifiers: WIN });
    let withdrawn = out.iter().any(|i| {
        matches!(i, PlacementIntent::Overlay { hints, .. }
            if !hints.iter().any(|h| matches!(h, OverlayHint::SeamCut { .. })))
    });
    assert!(!withdrawn, "overview withdrew the seam cut: {out:?}");
}

// ---- the veil and the region of a window crossing a seam (seam-edge/02) ----

use niriwin::model::seam_veil::{cover_first, crop, region, veils, visible, SHADOW_MARGIN};

const BOTH: [bool; 2] = [true, true];

const OWN: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);

#[test]
fn veil_is_the_overhang_of_the_real_frame_plus_the_shadow_margin() {
    // A frame that refused its width: 2000..3100 on a monitor ending at 2560.
    let frame = Rect::new(2000.0, 100.0, 1100.0, 800.0);
    let [left, right] = veils(frame, OWN, BOTH);
    assert_eq!(left, None);
    let m = SHADOW_MARGIN;
    assert_eq!(right, Some(Rect::from_edges(2560.0, 100.0 - m, 3100.0 + m, 900.0 + m)));
    // Wholly inside: no veil. A column wider than the monitor: one per side.
    assert_eq!(veils(Rect::new(10.0, 0.0, 500.0, 500.0), OWN, BOTH), [None, None]);
    let wide = veils(Rect::new(-100.0, 0.0, 2800.0, 500.0), OWN, BOTH);
    assert_eq!(wide[0].map(|r| r.right()), Some(0.0));
    assert_eq!(wide[1].map(|r| r.x), Some(2560.0));
}

#[test]
fn region_keeps_the_visible_part_in_window_coordinates() {
    let window = Rect::new(2000.0, 100.0, 1100.0, 800.0);
    assert_eq!(region(window, OWN, BOTH), Rect::new(0.0, 0.0, 560.0, 800.0));
    let wide = Rect::new(-100.0, 100.0, 2800.0, 800.0);
    assert_eq!(region(wide, OWN, BOTH), Rect::new(100.0, 0.0, 2560.0, 800.0));
}

#[test]
fn only_a_side_that_is_a_seam_is_veiled_cut_or_trimmed() {
    // Hangs over the outer left edge (not a seam) and over the right seam.
    let wide = Rect::new(-100.0, 0.0, 2800.0, 500.0);
    let seams = [false, true];
    assert_eq!(visible(wide, OWN, seams), Rect::new(-100.0, 0.0, 2660.0, 500.0));
    assert_eq!(veils(wide, OWN, seams)[0], None);
    assert!(veils(wide, OWN, seams)[1].is_some());
    assert_eq!(region(wide, OWN, seams), Rect::new(0.0, 0.0, 2660.0, 500.0));
    // Both sides are seams: trimmed at both monitor edges.
    assert_eq!(visible(wide, OWN, BOTH), Rect::new(0.0, 0.0, 2560.0, 500.0));
    // A vertical-only overhang changes nothing, so there is nothing to cut.
    let tall = Rect::new(100.0, 0.0, 500.0, 2000.0);
    assert_eq!(visible(tall, OWN, BOTH), tall);
}

#[test]
fn each_source_is_cropped_to_the_veil_in_its_own_coordinates() {
    let veil = Rect::new(2560.0, 60.0, 600.0, 900.0);
    // A neighbour window starting 100 px inside the veil, taller than it.
    let src = Rect::new(2660.0, 0.0, 800.0, 2000.0);
    let (dest, from) = crop(veil, src).unwrap();
    assert_eq!(dest, Rect::new(100.0, 0.0, 500.0, 900.0));
    assert_eq!(from, Rect::new(0.0, 60.0, 500.0, 900.0));
    assert_eq!(crop(veil, Rect::new(0.0, 0.0, 2560.0, 1440.0)), None, "touching only");
}

#[test]
fn cover_goes_up_widened_and_comes_down_narrowed() {
    let old = [None, Some(Rect::new(2560.0, 0.0, 100.0, 500.0))];
    let new = [None, Some(Rect::new(2560.0, 0.0, 300.0, 500.0))];
    assert_eq!(cover_first(old, new), new, "widening is covered before the move");
    assert_eq!(cover_first(new, old), new, "narrowing keeps the wide cover through the move");
    assert_eq!(cover_first([None, None], new), new, "starting");
    assert_eq!(cover_first(new, [None, None]), new, "ending keeps it until the window has moved");
}
#[test]
fn seam_cut_record_names_only_the_windows_that_still_exist() {
    use niriwin::model::rescue::{render_cut_record, uncut_plan};
    let record = render_cut_record(&[(WindowId(3), 10), (WindowId(4), 11)]);
    assert_eq!(uncut_plan(&record, |id, _| id == WindowId(4)), vec![WindowId(4)]);
}

// ---- keeping the veil true (seam-edge/03) ----

#[test]
fn veil_sources_are_the_shown_windows_under_it_bottom_first_without_the_crossing() {
    use niriwin::model::seam_veil::sources;
    let veil = Rect::new(2560.0, 0.0, 600.0, 900.0);
    let a = Rect::new(2600.0, 100.0, 300.0, 300.0);
    let b = Rect::new(2500.0, 0.0, 400.0, 400.0);
    let c = Rect::new(0.0, 0.0, 2560.0, 1440.0);
    let d = Rect::new(2700.0, 0.0, 100.0, 100.0);
    let e = Rect::new(2560.0, 0.0, 800.0, 800.0);
    // Top-down z-order: a dialog, the crossing window (7), a hidden one, one off the veil, a plain neighbour.
    let snapshot = [(1, a, a, true), (7, b, b, true), (2, d, d, false), (3, c, c, true), (4, e, e, true)];
    assert_eq!(sources(&snapshot, veil, 7, &[]), vec![(4, e), (1, a)], "bottom first; unmanaged dialog included");
    // A neighbour that moved off the veil changes the list.
    let gone = Rect::new(5000.0, 100.0, 300.0, 300.0);
    let moved = [(1, gone, gone, true), (4, e, e, true)];
    assert_eq!(sources(&moved, veil, 7, &[]), vec![(4, e)]);
    // A reorder changes the order, which is what makes a stale picture detectable.
    let reordered = [(4, e, e, true), (1, a, a, true)];
    assert_eq!(sources(&reordered, veil, 7, &[]), vec![(1, a), (4, e)]);
}

#[test]
fn a_veil_never_draws_another_crossing_windows_overhang() {
    use niriwin::model::seam_veil::sources;
    let left = Rect::new(0.0, 0.0, 2560.0, 1440.0);
    let right = Rect::new(2560.0, 0.0, 2560.0, 1440.0);
    let veil = Rect::new(2560.0, -3.0, 886.0, 1412.0);
    // Steam (5) still hangs 845 px over the seam while Zen (7) slides in under a new veil
    // (recording 2026-11-14 23:35): its overhang is not what is really on the right monitor.
    let steam = Rect::new(1715.0, 37.0, 1690.0, 1332.0);
    // A window of the right monitor crossing onto the left one is really there.
    let native = Rect::new(2400.0, 37.0, 1000.0, 1332.0);
    let snapshot = [(5, steam, steam, true), (7, steam, steam, true), (9, native, native, true)];
    assert_eq!(
        sources(&snapshot, veil, 7, &[(5, left), (7, left), (9, right)]),
        vec![(9, native)]
    );
}

#[test]
fn a_veil_is_not_moved_for_a_fraction_of_a_pixel() {
    use niriwin::model::seam_veil::stays;
    // Opened on the model's rectangle, then asked for on the measured frame (log 2026-11-15 00:09).
    let opened = Rect::from_edges(2560.0, -3.0, 3445.333, 1409.0);
    let measured = Rect::from_edges(2560.0, -3.0, 3446.0, 1409.0);
    assert!(stays(opened, measured));
    // A real move still moves it.
    assert!(!stays(opened, Rect::from_edges(2560.0, -3.0, 3019.0, 1409.0)));
}

#[test]
fn a_window_whose_frame_stops_at_the_seam_is_not_under_the_veil() {
    use niriwin::model::seam_veil::sources;
    let veil = Rect::new(2560.0, -3.0, 886.0, 1412.0);
    // Stepped aside flush with the seam: the frame ends at 2560, the invisible resize border
    // reaches 7 px past it. Drawn into the veil, the next crossing window showed through it
    // until the stepped-aside ones parked (recording 2026-11-15 00:04:13).
    let frame = Rect::new(869.0, 37.0, 1691.0, 1332.0);
    let window = Rect::new(862.0, 37.0, 1705.0, 1339.0);
    assert_eq!(sources(&[(4, window, frame, true)], veil, 7, &[]), vec![]);
}

#[test]
fn the_lowest_overview_zoom_fits_ten_rows_in_the_height() {
    use niriwin::model::overview::{zoom_min, PLATE_H, WORKSPACE_GAP};
    for h in [1200.0, 700.0] {
        let used = 10.0 * (h * zoom_min(h) + PLATE_H) + 9.0 * h * WORKSPACE_GAP * zoom_min(h);
        assert!((used - h).abs() < 1e-6, "h={h}: {used}");
    }
}


// Ticket overview-niri-motion/01, here because the passport's `test_one` runs this module only.
#[test]
fn a_repicture_touches_only_the_windows_that_came_or_went() {
    let ids = |v: &[u64]| v.iter().map(|&i| WindowId(i)).collect::<Vec<_>>();
    let gone = niriwin::shell::overview_ui::thumbs_gone(&ids(&[1, 2, 3]), &ids(&[2, 3, 4]));
    assert_eq!(gone, ids(&[1]));
    assert!(niriwin::shell::overview_ui::thumbs_gone(&ids(&[1, 2]), &ids(&[2, 1])).is_empty());
}

// Ticket one-scene/05, here because the passport's `test_one` runs this module only.
#[test]
fn an_over_tall_column_stands_in_overview_as_the_strip_lays_it() {
    let b = over_tall();
    let z = overview::ZOOM;
    let rows = b.layout.overview_rows();
    let tiles: Vec<_> = rows[0].columns[0].tiles.iter().map(|t| t.rect).collect();
    // The strip asks each window for 300 and spaces them 500 apart (see above).
    assert!((tiles[2].h - 300.0 * z).abs() < 1e-6, "asked height, not the 500 floor: {tiles:?}");
    assert!((tiles[2].y - tiles[1].y - 500.0 * z).abs() < 1e-6, "tops are the strip's: {tiles:?}");
}

// Ticket one-scene-2/09, here for the same reason: a middle press in overview aims the carry at sticky;
// nothing is pinned at the drop, one pin is requested when overview closes.
#[test]
fn a_middle_press_in_overview_owes_one_pin_sent_at_the_close() {
    use niriwin::model::events::{MouseButton, OverlayEvent, OverlaySurface, PointerPhase};
    let pins = |out: &[PlacementIntent]| out.iter().filter(|i| matches!(i, PlacementIntent::PinWindow { id, pinned: true } if *id == WindowId(3))).count();
    let mut b = Bench::with(3);
    let mut a = attrs(3);
    a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX;
    b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(30.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 500 });
    b.layout.toggle_overview(1_000);
    let mut overlay = |b: &mut Bench, phase, at, at_ms| b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms });
    let t = b.layout.overview_rows()[0].columns.iter().flat_map(|c| c.tiles.iter()).find(|t| t.id == WindowId(3)).expect("a tile").rect;
    let at = (t.x + t.w / 2.0, t.y + t.h / 2.0);
    overlay(&mut b, PointerPhase::Down, at, 1_010);
    overlay(&mut b, PointerPhase::Moved, (at.0, at.1 + 200.0), 1_020);
    b.feed(DomainEvent::OverviewPan { button: MouseButton::Middle, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_030 });
    let view = b.layout.overview_rows()[0].view;
    let drop = (view.x + view.w * 0.25, view.y + view.h * 0.25);
    overlay(&mut b, PointerPhase::Moved, drop, 1_040);
    let dropped = overlay(&mut b, PointerPhase::Up, drop, 1_050);
    assert_eq!(pins(&dropped), 0, "nothing real changes while overview is up");
    let closed = b.layout.toggle_overview(2_000);
    assert_eq!(pins(&closed), 1, "{closed:?}");
}

// Ticket one-scene-2/06, here because the passport's `test_one` runs this module only
// (the full set is in `tests/overview_carry.rs`): a float dropped in overview lands at the drop, not centred.
#[test]
fn a_float_dropped_in_overview_lands_at_the_drop_point_not_centred() {
    use niriwin::model::events::{MouseButton, OverlayEvent, OverlaySurface, PointerPhase};
    let mut b = Bench::with(3);
    let mut a = attrs(3);
    a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX; // resizable: it has a floating size to take
    b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(30.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 500 });
    b.layout.toggle_overview(1_000);
    let mut overlay = |b: &mut Bench, phase, at, at_ms| {
        b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms });
    };
    let t = b.layout.overview_rows()[0].columns.iter().flat_map(|c| c.tiles.iter()).find(|t| t.id == WindowId(3)).expect("a tile").rect;
    let at = (t.x + t.w / 2.0, t.y + t.h / 2.0);
    overlay(&mut b, PointerPhase::Down, at, 1_010);
    overlay(&mut b, PointerPhase::Moved, (at.0, at.1 + 200.0), 1_020);
    assert!(b.layout.overview_carrying(), "lifted: {at:?} {t:?}");
    b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase: PointerPhase::Down, at: (500.0, 500.0), at_ms: 1_030 });
    let view = b.layout.overview_rows()[0].view;
    let drop = (view.x + view.w * 0.25, view.y + view.h * 0.25);
    overlay(&mut b, PointerPhase::Moved, drop, 1_040);
    overlay(&mut b, PointerPhase::Up, drop, 1_050);
    let out = b.layout.toggle_overview(2_000);
    for i in &out {
        if let PlacementIntent::Batch(batch) = i {
            batch.entries().iter().for_each(|e| { b.placed.insert(e.id, e.target); });
        }
    }
    b.feed(DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_000 });
    let Target::MoveAndSize(r) = b.placed[&WindowId(3)] else { panic!("not placed with a size: {:?}", b.placed[&WindowId(3)]) };
    assert!(r.x + r.w / 2.0 < WORK.x + WORK.w / 2.0 - 100.0, "left of the centre: {r:?}");
    assert!(r.y + r.h / 2.0 < WORK.y + WORK.h / 2.0 - 100.0, "above the centre: {r:?}");
}

// Ticket overview-niri-motion/02: scroll and zoom move the camera, not the picture.
#[test]
fn scroll_and_zoom_publish_a_camera_a_layout_change_a_picture() {
    use niriwin::model::events::PointerInput;
    let mut b = Bench::with(3);
    b.layout.toggle_overview(1_000);
    let pointer = |b: &mut Bench, input, at_ms| b.feed(DomainEvent::Pointer { input, at_ms });
    pointer(&mut b, PointerInput::Moved { x: 600.0, y: 450.0 }, 1_090);
    let camera = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::OverviewCamera { .. }));
    let picture = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::Overview { up: true, .. }));
    let out = pointer(&mut b, PointerInput::Wheel { horizontal: false, delta: -120, shift: false }, 1_100);
    assert!(camera(&out) && !picture(&out), "wheel: {out:?}");
    let out = pointer(&mut b, PointerInput::Zoom { delta: -120 }, 1_200);
    assert!(camera(&out) && !picture(&out), "zoom: {out:?}");
    let out = b.feed(DomainEvent::WindowVanished { id: WindowId(3), at_ms: 1_300 });
    assert!(picture(&out), "a window leaving: {out:?}");
}

// Ticket overview-niri-motion/03: a flicked canvas rests on a whole workspace / a column edge.
mod flick {
    use super::*;
    use niriwin::model::events::{OverlayEvent, OverlaySurface, PointerPhase};

    fn bench() -> Bench {
        let mut b = Bench::with(10);
        b.layout.toggle_overview(1_000);
        b
    }

    fn pointer(b: &mut Bench, phase: PointerPhase, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        let event = OverlayEvent { surface: OverlaySurface::Overview, phase, at };
        b.feed(DomainEvent::Overlay { event, at_ms })
    }

    fn selected(b: &Bench) -> usize {
        b.layout.overview_rows().iter().find(|r| r.selected).expect("a selected row").workspace
    }

    fn pitch(b: &Bench) -> f64 {
        let rows = b.layout.overview_rows();
        rows[1].view.y - rows[0].view.y
    }

    /// Grab bare space at the left edge, drag up by `px` in `ms`, and let go `after` ms later.
    fn vertical(px: f64, ms: u64, after: u64) -> (Bench, Vec<PlacementIntent>) {
        let mut b = bench();
        let x = 5.0;
        pointer(&mut b, PointerPhase::Down, (x, 800.0), 2_000);
        pointer(&mut b, PointerPhase::Moved, (x, 800.0 - 20.0), 2_001);
        pointer(&mut b, PointerPhase::Moved, (x, 800.0 - px), 2_000 + ms);
        let out = pointer(&mut b, PointerPhase::Up, (x, 800.0 - px), 2_000 + ms + after);
        (b, out)
    }

    #[test]
    fn no_speed_rests_on_the_nearest_workspace() {
        let (probe, _) = vertical(0.0, 10, 10);
        let p = pitch(&probe);
        let (b, out) = vertical(0.6 * p, 600, 500);
        assert_eq!(selected(&b), 1);
        let cam = out.iter().find_map(|i| match i {
            PlacementIntent::OverviewCamera { camera, .. } => Some(camera.clone()),
            _ => None,
        });
        let cam = cam.expect("the release publishes the rest position at once");
        assert_eq!((cam.shown, cam.shift), (1, 0.0), "instant rest, nothing left to glide in the model");
    }

    #[test]
    fn a_fast_flick_goes_farther_than_a_slow_drag_and_still_rests_on_a_workspace() {
        let (probe, _) = vertical(0.0, 10, 10);
        let p = pitch(&probe);
        let (slow, _) = vertical(0.4 * p, 600, 10);
        let (fast, _) = vertical(0.4 * p, 30, 10);
        assert!(selected(&fast) > selected(&slow), "{} vs {}", selected(&fast), selected(&slow));
        let rows = fast.layout.overview_rows();
        let at = rows.iter().find(|r| r.selected).unwrap();
        assert!((at.view.y - rows[selected(&fast)].view.y).abs() < 1e-6);
        assert!(selected(&fast) <= 9, "clamped to the canvas");
    }

    fn thrown(out: &[PlacementIntent]) -> (niriwin::model::overview::Camera, niriwin::model::overview::Throw) {
        let rest = out.iter().find_map(|i| match i {
            PlacementIntent::OverviewCamera { camera, .. } => Some(camera.clone()),
            _ => None,
        });
        let throw = out.iter().find_map(|i| match i {
            PlacementIntent::OverviewThrow { throw, .. } => Some(*throw),
            _ => None,
        });
        (rest.expect("the rest camera"), throw.expect("a flick publishes its throw"))
    }

    #[test]
    fn a_flick_glides_the_camera_from_where_it_was_with_the_release_speed_and_instantly_when_motion_is_off() {
        use niriwin::model::overview::Glide;
        use niriwin::model::spring::tuning;
        let (probe, _) = vertical(0.0, 10, 10);
        let p = pitch(&probe);
        let (_, out) = vertical(0.4 * p, 30, 10);
        let (rest, throw) = thrown(&out);
        assert!(Glide::start(throw, None).is_none(), "overview motion off: the rest is the whole move");
        let mut g = Glide::start(throw, Some(tuning(1.0, 0.0))).expect("motion on");
        let total = |c: &niriwin::model::overview::Camera| c.shown as f64 + c.shift;
        assert!((total(&g.camera(&rest)) - 0.4).abs() < 1e-6, "frame zero is where the pointer let go");
        let mut last = 0.4;
        while !g.settled() {
            g.step(1.0 / 120.0);
            let now = total(&g.camera(&rest));
            assert!(now >= last - 1e-9 && now <= total(&rest) + 1e-9, "forward only, no overshoot: {now}");
            last = now;
        }
        assert_eq!(g.camera(&rest).shift.round(), rest.shift);
        assert!(last > 0.4 + 1.0, "the flick carried it past the drag: {last}");
    }

    #[test]
    fn a_press_mid_glide_takes_over_at_the_cameras_current_value() {
        use niriwin::model::overview::Glide;
        use niriwin::model::spring::tuning;
        let (probe, _) = vertical(0.0, 10, 10);
        let (mut b, out) = vertical(0.4 * pitch(&probe), 30, 10);
        let (rest, throw) = thrown(&out);
        let mut g = Glide::start(throw, Some(tuning(1.0, 0.0))).unwrap();
        for _ in 0..6 {
            g.step(1.0 / 120.0);
        }
        let live = g.camera(&rest);
        let out = b.feed(DomainEvent::OverviewCaught { monitor: MON, camera: live.clone(), at_ms: 3_000 });
        let (cam, _) = (out.iter().find_map(|i| match i {
            PlacementIntent::OverviewCamera { camera, .. } => Some(camera.clone()),
            _ => None,
        }).expect("the caught camera is republished"), ());
        assert_eq!((cam.shown, cam.shift), (live.shown, live.shift), "no jump");
        // A press that goes nowhere stops it on the nearest workspace, and is not a click.
        pointer(&mut b, PointerPhase::Down, (5.0, 800.0), 3_001);
        pointer(&mut b, PointerPhase::Up, (5.0, 800.0), 3_002);
        assert!(b.layout.overview_open());
        assert_eq!(selected(&b), (live.shown as f64 + live.shift).round() as usize);
    }

    /// Grab the bare space left of the row, pull it left by `px` in `ms`, let go `after` later.
    fn sideways(px: f64, ms: u64, after: u64) -> Bench {
        let mut b = bench();
        let y = 450.0;
        pointer(&mut b, PointerPhase::Down, (100.0, y), 2_000);
        pointer(&mut b, PointerPhase::Moved, (100.0 - 20.0, y), 2_001);
        pointer(&mut b, PointerPhase::Moved, (100.0 - px, y), 2_000 + ms);
        pointer(&mut b, PointerPhase::Up, (100.0 - px, y), 2_000 + ms + after);
        b
    }

    fn first_x(b: &Bench) -> f64 {
        let r = b.layout.overview_rows().into_iter().find(|r| r.workspace == 0).unwrap();
        r.columns[0].rect.x - r.rect.x
    }

    #[test]
    fn sideways_rests_on_a_column_edge_and_a_flick_goes_farther() {
        let slow = sideways(70.0, 600, 500);
        let r = slow.layout.overview_rows().into_iter().find(|r| r.workspace == 0).unwrap();
        let home = first_x(&bench());
        let on_edge = r.columns.iter().any(|c| (c.rect.x - r.rect.x).abs() < 1e-6)
            || (first_x(&slow) - home).abs() < 1e-6
            || overview::pan_room(&r) < 1e-6;
        assert!(on_edge, "rests on a column edge: {:?}", r.columns.iter().map(|c| c.rect.x - r.rect.x).collect::<Vec<_>>());
        let fast = sideways(70.0, 30, 10);
        assert!(first_x(&fast) < first_x(&slow), "{} vs {}", first_x(&fast), first_x(&slow));
    }
}

#[test]
fn wheel_messages_of_a_frame_are_coalesced() {
    use niriwin::model::events::PointerInput::{Wheel, Zoom};
    let w = |delta| (Wheel { horizontal: false, delta, shift: false }, 1.0, 2.0);
    let out = niriwin::shell::overview_ui::coalesce_wheels(vec![w(-120), w(-120), w(120), (Zoom { delta: 120 }, 0.0, 0.0), (Zoom { delta: 120 }, 5.0, 5.0)]);
    assert_eq!(out, vec![w(-120), (Zoom { delta: 240 }, 5.0, 5.0)]);
    // Touchpad units stay separate once their sum would read as a notch.
    let out = niriwin::shell::overview_ui::coalesce_wheels(vec![w(-30), w(-20), w(-20)]);
    assert_eq!(out, vec![w(-50), w(-20)]);
}

// Ticket overview-niri-motion/08: going in is one camera move.
#[test]
fn going_in_ends_on_a_camera_whose_tiles_are_the_placed_rectangles() {
    let mut b = Bench::with(4);
    for _ in 0..3 {
        b.press(RIGHT);
    }
    b.layout.toggle_overview(2_000);
    let out = b.layout.toggle_overview(2_100);
    let camera = out
        .iter()
        .find_map(|i| match i {
            PlacementIntent::OverviewClose { monitor, camera } if *monitor == MON => Some(camera.clone()),
            _ => None,
        })
        .expect("closing publishes the camera it ends on");
    assert_eq!(camera.zoom, 1.0);
    // What the windows stand at once the pass is in: the earlier placements, then this pass's.
    let mut placed = b.placed.clone();
    for i in &out {
        if let PlacementIntent::Batch(batch) = i {
            placed.extend(batch.entries().iter().map(|e| (e.id, e.target)));
        }
    }
    let placed: Vec<(WindowId, Rect)> =
        placed.into_iter().filter_map(|(id, t)| if let Target::MoveAndSize(r) = t { Some((id, r)) } else { None }).collect();
    assert!(placed.len() >= 2);
    let (standing, _) = b.layout.overview_standing_pictures().remove(0);
    let rows = standing.rows(&camera);
    let row = rows.iter().find(|r| r.workspace == camera.shown).unwrap();
    let mut met = 0;
    for t in row.columns.iter().flat_map(|c| c.tiles.iter()) {
        // A column off the screen is parked, not placed: it has no rectangle to coincide with.
        let Some((_, r)) = placed.iter().find(|(id, _)| *id == t.id) else { continue };
        met += 1;
        assert_eq!((t.rect.x, t.rect.y, t.rect.w, t.rect.h), (r.x, r.y, r.w, r.h), "window {:?}", t.id);
    }
    assert!(met >= 1, "no tile met a placed window");
}

#[test]
fn the_surface_hides_only_after_the_camera_and_the_placement_arrived() {
    let mut b = Bench::with(3);
    b.layout.toggle_overview(2_000);
    let down = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::Overview { up: false, .. }));
    let out = b.layout.toggle_overview(2_100);
    assert!(!down(&out), "the surface stays while the camera travels: {out:?}");
    let out = b.feed(DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_400 });
    assert!(down(&out), "hides on arrival, nothing is in flight: {out:?}");
}

// Ticket overview-niri-motion/10: a window drag lifts out of its column as niri's does.
mod niri_drag {
    use super::*;
    use niriwin::model::events::{OverlayEvent, OverlaySurface, PointerPhase};
    use super::LIFT_PX;
    use niriwin::model::overview::Row;

    pub(super) fn ov(b: &mut Bench, phase: PointerPhase, at: (f64, f64)) -> Vec<PlacementIntent> {
        b.clock += 10;
        let at_ms = b.clock;
        b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms })
    }
    fn tiles(b: &Bench) -> Vec<(u64, Rect)> {
        let rows: Vec<Row> = b.layout.overview_rows();
        rows.iter().flat_map(|r| r.columns.iter().flat_map(|c| c.tiles.iter().map(|t| (t.id.0, t.rect)))).collect()
    }
    pub(super) fn sizes(b: &Bench) -> Vec<usize> {
        b.layout.overview_rows().iter().flat_map(|r| r.columns.iter().map(|c| c.tiles.len())).collect()
    }
    /// Windows 1 and 2 share a column, 3 stands alone; a press is down on 2's tile.
    fn pressed() -> (Bench, (f64, f64)) {
        let mut b = Bench::with(3);
        b.consume();
        b.layout.toggle_overview(2_000);
        let r = tiles(&b).into_iter().find(|t| t.0 == 2).unwrap().1;
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        ov(&mut b, PointerPhase::Down, at);
        (b, at)
    }

    #[test]
    fn under_256_px_the_window_is_in_its_column_and_past_it_the_column_has_closed_up() {
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX - 20.0, at.1));
        assert!(tiles(&b).iter().any(|t| t.0 == 2) && sizes(&b)[..2] == [2, 1], "{:?}", sizes(&b));
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX + 20.0, at.1));
        assert!(tiles(&b).iter().all(|t| t.0 != 2) && sizes(&b)[..2] == [1, 1], "{:?}", sizes(&b));
    }

    #[test]
    fn neighbours_do_not_move_as_the_pointer_crosses_targets() {
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX + 20.0, at.1));
        let before = tiles(&b);
        for dx in [330.0, 450.0, 600.0, 800.0] {
            ov(&mut b, PointerPhase::Moved, (at.0 + dx, at.1 + 5.0));
            assert_eq!(tiles(&b), before, "at dx {dx}");
        }
    }

    #[test]
    fn esc_puts_it_back_and_a_drop_lands_it_and_overview_stays_up() {
        let (mut b, at) = pressed();
        let before = tiles(&b);
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX + 20.0, at.1));
        b.press(Chord { vk: niriwin::model::input::VK_ESCAPE, modifiers: 0 });
        assert!(b.layout.overview_open());
        assert_eq!(sizes(&b)[..2], [2, 1]);
        assert!(tiles(&b).iter().any(|t| t.0 == 2) && before.len() == tiles(&b).len());

        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX + 20.0, at.1));
        ov(&mut b, PointerPhase::Up, (at.0 + LIFT_PX + 20.0, at.1));
        assert!(b.layout.overview_open());
        assert!(tiles(&b).iter().any(|t| t.0 == 2));
    }
}

// Ticket overview-niri-motion/10, shell side: the pure parts of the dragged tile.
mod niri_drag_tile {
    use niriwin::model::geom::Rect;
    use niriwin::model::layout::LIFT_PX;
    use niriwin::model::overview::{drag_tile, rubber_band};

    #[test]
    fn the_rubber_band_starts_at_zero_grows_and_never_reaches_its_limit() {
        assert_eq!(rubber_band(0.0), 0.0);
        // niri: (1 - 1 / (x * stiffness / limit + 1)) * limit, stiffness 1, limit 0.5.
        assert!((rubber_band(0.5) - 0.25).abs() < 1e-12);
        assert!(rubber_band(1.0) > rubber_band(0.5) && rubber_band(1e6) < 0.5);
    }

    #[test]
    fn under_the_lift_the_tile_follows_on_the_band_and_past_it_the_grab_point_stays_under_the_pointer() {
        let tile = Rect::new(100.0, 200.0, 300.0, 150.0);
        let press = (150.0, 260.0);
        let (r, lifted) = drag_tile(tile, press, (150.0 + 10.0, 260.0), false);
        assert!(!lifted && r.w == 300.0 && r.y == 200.0 && r.x > 100.0 && r.x < 200.0, "{r:?}");
        let at = (150.0 + LIFT_PX, 260.0 + 40.0);
        let (r, lifted) = drag_tile(tile, press, at, false);
        assert!(lifted);
        // The grab point's offset inside the tile is unchanged and sits under the pointer.
        assert_eq!((at.0 - r.x, at.1 - r.y), (press.0 - tile.x, press.1 - tile.y));
        // Latched: coming back under the lift does not drop the tile back into its slot.
        let (r2, lifted) = drag_tile(tile, press, (160.0, 260.0), true);
        assert!(lifted && (160.0 - r2.x, 260.0 - r2.y) == (press.0 - tile.x, press.1 - tile.y));
    }
}

// Ticket overview-niri-motion/06: zoom keeps the point under the pointer still, and glides.
mod zoom_glide {
    use super::*;
    use niriwin::model::events::PointerInput;
    use niriwin::model::overview::{zoom_min, PLATE_H, WORKSPACE_GAP};

    fn open() -> Bench {
        let mut b = Bench::with(3);
        b.layout.toggle_overview(1_000);
        b
    }

    fn feed(b: &mut Bench, input: PointerInput, at_ms: u64) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::Pointer { input, at_ms })
    }

    /// The fraction of tile `id` that the point `at` falls on.
    fn fraction(b: &Bench, id: WindowId, at: (f64, f64)) -> (f64, f64) {
        let rows = b.layout.overview_rows();
        let t = rows.iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).find(|t| t.id == id).expect("tile");
        ((at.0 - t.rect.x) / t.rect.w, (at.1 - t.rect.y) / t.rect.h)
    }

    #[test]
    fn the_point_under_the_pointer_stays_put_through_every_zoom_route() {
        for notches in [-120, -360, 120] {
            let mut b = open();
            let t = b.layout.overview_rows().iter().flat_map(|r| r.columns.clone()).flat_map(|c| c.tiles).next().unwrap();
            let at = (t.rect.x + 0.3 * t.rect.w, t.rect.y + 0.4 * t.rect.h);
            feed(&mut b, PointerInput::Moved { x: at.0, y: at.1 }, 1_100);
            let out = feed(&mut b, PointerInput::Zoom { delta: notches }, 1_200);
            assert!(out.iter().any(|i| matches!(i, PlacementIntent::OverviewCamera { anchor: Some(_), .. })), "{out:?}");
            let (fx, fy) = fraction(&b, t.id, at);
            // Zooming in at the first (only) workspace would pull the canvas past its end: clamped.
            // The strip's own scroll is untouched: x is held by the camera-only pan.
            assert!(notches > 0 || (fy - 0.4).abs() < 1e-6, "{notches}: {fx} {fy}");
            // ... within the strip's room: a pan at either end of it is as far as the camera goes.
            let row = b.layout.overview_rows().remove(0);
            let (lo, hi) = overview::pan_span(&row);
            assert!((fx - 0.3).abs() < 1e-6 || row.pan <= lo + 1e-6 || row.pan >= hi - 1e-6, "x is held by the row's camera pan: {fx}");
        }
    }

    #[test]
    fn zooming_out_stops_at_the_lowest_zoom_and_in_past_the_close_point_closes() {
        let mut b = open();
        feed(&mut b, PointerInput::Moved { x: 600.0, y: 450.0 }, 1_100);
        let zoom = |b: &mut Bench, delta, at_ms| {
            let out = feed(b, PointerInput::Zoom { delta }, at_ms);
            out.iter().find_map(|i| match i {
                PlacementIntent::OverviewCamera { camera, .. } => Some(camera.zoom),
                _ => None,
            })
        };
        let mut low = 0.0;
        for i in 0..40 {
            low = zoom(&mut b, -120, 1_200 + i).expect("a camera");
        }
        assert_eq!(zoom(&mut b, -120, 1_300), Some(low), "the lowest zoom is a floor");
        let rows = b.layout.overview_rows();
        let step = rows[1].view.y - rows[0].view.y;
        let h = (step - PLATE_H) / (low * (1.0 + WORKSPACE_GAP));
        assert!((low - zoom_min(h)).abs() < 1e-9, "{low} vs {} at h={h}", zoom_min(h));
        for i in 0..40 {
            zoom(&mut b, 120, 2_000 + i);
        }
        assert!(!b.layout.overview_open());
    }
}

// Ticket overview-niri-motion/09: opening is the closing move backwards; a reversal turns around.
fn camera_of(out: &[PlacementIntent], open: bool) -> overview::Camera {
    out.iter()
        .find_map(|i| match i {
            PlacementIntent::OverviewOpen { monitor, camera } if open && *monitor == MON => Some(camera.clone()),
            PlacementIntent::OverviewClose { monitor, camera } if !open && *monitor == MON => Some(camera.clone()),
            _ => None,
        })
        .expect("the move's end camera is published")
}

#[test]
fn opening_runs_from_the_camera_closing_ends_on_and_is_no_curtain_episode() {
    let mut b = Bench::with(4);
    for _ in 0..2 {
        b.press(RIGHT);
    }
    let opened = b.layout.toggle_overview(2_000);
    assert!(!opened.iter().any(|i| matches!(i, PlacementIntent::RaiseCurtain { .. })), "{opened:?}");
    let from = camera_of(&opened, true);
    let closed = b.layout.toggle_overview(2_100);
    let to = camera_of(&closed, false);
    assert_eq!(from.zoom, 1.0);
    assert_eq!(from, to, "opening starts exactly where closing ends");
}

#[test]
fn a_reversal_mid_move_continues_from_the_current_camera_and_fade() {
    use niriwin::model::spring::tuning;
    use niriwin::model::overview::CameraMove;
    let cam = |zoom: f64| overview::Camera {
        zoom,
        shown: 2,
        shift: 0.0,
        offsets: vec![300.0, 0.0, 0.0],
        pan: None,
        selected: None,
    };
    let t = Some(tuning(1.0, 0.0));
    let mut open = CameraMove::new(cam(1.0), cam(0.3), 0.0, 1.0, t);
    // Two thirds of the way: a launched move is all but there, and slow, soon after.
    for _ in 0..3 {
        open.step(0.016);
    }
    let (before, fade) = (open.camera(), open.fade());
    assert!(before.zoom < 1.0 && before.zoom > 0.3 && fade > 0.0 && fade < 1.0, "mid-move");
    let mut back = open.reverse(cam(1.0), 0.0, t);
    assert_eq!((back.camera(), back.fade()), (before.clone(), fade), "no jump at the turn");
    back.step(0.004);
    assert!(back.camera().zoom < before.zoom, "momentum carries on a frame before turning");
    for _ in 0..600 {
        back.step(0.016);
    }
    assert_eq!((back.camera().zoom, back.fade()), (1.0, 0.0), "and it arrives at the new end");
}

// Ticket overview-niri-motion/04: wheel notches retarget the glide, a touchpad follows and coasts.
mod wheel {
    use super::*;
    use niriwin::model::events::PointerInput::{Moved, Wheel};
    use niriwin::model::overview::Glide;
    use niriwin::model::spring::tuning;

    fn bench() -> Bench {
        let mut b = Bench::with(10);
        b.layout.toggle_overview(1_000);
        b.feed(DomainEvent::Pointer { input: Moved { x: 600.0, y: 450.0 }, at_ms: 1_050 });
        b
    }

    fn wheel(b: &mut Bench, delta: i32, at_ms: u64) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::Pointer { input: Wheel { horizontal: false, delta, shift: false }, at_ms })
    }

    fn selected(b: &Bench) -> usize {
        b.layout.overview_rows().iter().find(|r| r.selected).expect("a selected row").workspace
    }

    fn throws(out: &[PlacementIntent]) -> Vec<niriwin::model::overview::Throw> {
        out.iter().filter_map(|i| if let PlacementIntent::OverviewThrow { throw, .. } = i { Some(*throw) } else { None }).collect()
    }

    #[test]
    fn each_notch_advances_one_workspace_and_throws_the_move_so_fast_notches_sum() {
        let mut b = bench();
        let mut total = 0.0;
        let mut first = None;
        for i in 0..3 {
            let t = throws(&wheel(&mut b, -120, 1_100 + i * 5));
            assert_eq!(t.len(), 1, "one throw per notch");
            assert!(t[0].vertical && t[0].velocity == 0.0 && t[0].residual < 0.0, "{:?}", t[0]);
            total += t[0].residual;
            first.get_or_insert(t[0]);
        }
        assert_eq!(selected(&b), 3);
        let rows = b.layout.overview_rows();
        let pitch = rows[1].view.y - rows[0].view.y;
        assert!((total + 3.0 * pitch).abs() < 1e-6, "summed target: {total} vs 3 x {pitch}");
        assert!(Glide::start(first.unwrap(), None).is_none(), "overview motion off: each notch is instant");
        // A glide retargeted by a later notch keeps its speed.
        let mut g = Glide::start(first.unwrap(), Some(tuning(1.0, 0.0))).unwrap();
        for _ in 0..6 {
            g.step(1.0 / 120.0);
        }
        let rest = overview::Camera { zoom: 0.5, shown: 0, shift: 0.0, offsets: vec![0.0], pan: None, selected: None };
        let before = g.camera(&rest).shift;
        g.retarget(-pitch);
        assert!((g.camera(&rest).shift - (before - 1.0)).abs() < 1e-6, "the rest moved a workspace, the picture did not");
        let moved = g.camera(&rest).shift;
        g.step(1.0 / 120.0);
        assert!((g.camera(&rest).shift - moved).abs() > 0.0, "and the retarget keeps it moving");
    }

    #[test]
    fn a_sideways_notch_that_scrolls_the_row_throws_the_shift() {
        let mut b = bench();
        // Focus walks right; once it leaves the screen the row scrolls, and that move is thrown.
        let found = (0..9).map(|i| {
            let input = Wheel { horizontal: true, delta: 120, shift: false };
            throws(&b.feed(DomainEvent::Pointer { input, at_ms: 1_100 + i * 5 }))
        });
        let t: Vec<_> = found.flatten().collect();
        assert!(!t.is_empty(), "the row scrolled at some notch");
        assert!(t.iter().all(|t| !t.vertical && t.residual < 0.0 && t.velocity == 0.0));
    }

    #[test]
    fn touchpad_deltas_follow_then_a_quiet_frame_coasts_to_a_snapped_rest() {
        let mut b = bench();
        let rows = b.layout.overview_rows();
        let pitch = rows[1].view.y - rows[0].view.y;
        // 1 px per unit: scroll down ~0.4 workspace in fast small deltas.
        let units = (0.4 * pitch) as i32 / 8;
        for i in 0..8 {
            let out = wheel(&mut b, -units, 1_100 + i * 4);
            assert!(throws(&out).is_empty(), "following, not throwing");
        }
        assert_eq!(selected(&b), 0, "the canvas follows the fingers, nothing snapped yet");
        let out = b.feed(DomainEvent::PanTick { at_ms: 1_130 });
        assert!(throws(&out).is_empty(), "still within the frame budget");
        let out = b.feed(DomainEvent::PanTick { at_ms: 1_200 });
        let t = throws(&out);
        assert_eq!(t.len(), 1, "the lift throws: {out:?}");
        assert!(t[0].velocity.abs() > 0.0);
        assert!(selected(&b) >= 1, "coasts to a snapped rest");
    }
}

// Ticket overview-niri-motion/11: the drop rule's holds. The hint's own rectangle is tested through the one
// hint function in tests/overview.rs (one-scene-3 ticket 02, map decision 4).
mod insert_hint {
    use niriwin::model::geom::Rect;
    use niriwin::model::ids::{MonitorId, WindowId};
    use niriwin::model::overview::{self, Cell, DropTarget, Row, Tile};

    const M: MonitorId = MonitorId(1);
    const Z: f64 = 0.5;
    const GAP: f64 = 10.0;

    fn cell(x: f64, w: f64, tiles: &[(f64, f64)]) -> Cell {
        let tile = |i, (y, h): (f64, f64)| Tile { id: WindowId(i), rect: Rect::new(x, y, w, h), full: Rect::new(x, y, w, h) };
        Cell {
            rect: Rect::new(x, 0.0, w, 400.0),
            tabs: 0,
            tiles: tiles.iter().enumerate().map(|(i, t)| tile(i as u64 + 1, *t)).collect(),
            plate: Rect::new(x, 0.0, w, 22.0),
            head: Some(WindowId(1)),
            name: None,
        }
    }

    fn row(columns: Vec<Cell>) -> Vec<Row> {
        let view = Rect::new(0.0, 100.0, 1000.0, 400.0);
        vec![Row { monitor: M, workspace: 0, number: 1, name: None, rect: view, view, columns, pan: 0.0, floats: Vec::new(), selected: false, focus: None }]
    }

    fn seam(at: usize) -> DropTarget {
        DropTarget::Seam { monitor: M, workspace: 0, at }
    }

    fn two() -> Vec<Row> {
        row(vec![cell(0.0, 300.0, &[(0.0, 400.0)]), cell(305.0, 300.0, &[(0.0, 195.0), (205.0, 195.0)])])
    }

    /// One-scene-2 ticket 10: the row holds like the column and the slot.
    #[test]
    fn a_held_row_stays_until_the_pointer_is_20_px_outside_it() {
        let held = DropTarget::Merge { monitor: M, workspace: 0, column: 1, at: 1 };
        let aim = |y| overview::aim_window(&two(), (450.0, y), Some(held));
        assert!(matches!(aim(510.0), DropTarget::Merge { column: 1, .. }), "10 px below the row (100..500) is still the held row");
        assert_eq!(aim(530.0), DropTarget::Nowhere, "30 px below it gives it up");
        assert_eq!(overview::aim_window(&two(), (450.0, 510.0), None), DropTarget::Nowhere, "nothing held, nothing kept");
    }

    /// One-scene-2 ticket 10: a held seam shrinks the join zone by 20 px, but never to nothing.
    #[test]
    fn a_narrow_column_keeps_a_join_zone_while_a_seam_is_held() {
        let rows = row(vec![cell(0.0, 60.0, &[(0.0, 400.0)])]);
        let held = Some(seam(0));
        let at = (30.0, 300.0);
        assert!(matches!(overview::aim_window(&rows, at, held), DropTarget::Merge { column: 0, .. }), "the middle of a 60 px column joins");
        let wide = row(vec![cell(0.0, 300.0, &[(0.0, 400.0)])]);
        assert!(matches!(overview::aim_window(&wide, (110.0, 300.0), held), DropTarget::Seam { .. }), "a wide column still holds its seam 10 px in");
    }
}

// Ticket overview-niri-motion/12: a column dragged by its plate is carried like a window.
mod column_drag {
    use super::niri_drag::{ov, sizes};
    use super::*;
    use niriwin::model::events::PointerPhase;
    use super::LIFT_PX;

    /// Columns [1, 2] and [3]; a press is down on the plate of the second.
    fn pressed() -> (Bench, (f64, f64)) {
        let mut b = Bench::with(3);
        b.consume();
        b.layout.toggle_overview(2_000);
        let plate = b.layout.overview_rows().iter().flat_map(|r| r.columns.iter()).nth(1).unwrap().plate;
        let at = (plate.x + plate.w / 2.0, plate.y + plate.h / 2.0);
        ov(&mut b, PointerPhase::Down, at);
        (b, at)
    }

    /// Map decision 4: the hint is the overlay list's seam or join; `None` when no list was published.
    fn hint(out: &[PlacementIntent]) -> Option<Option<(niriwin::model::ids::MonitorId, Rect)>> {
        use niriwin::model::intents::OverlayHint;
        out.iter().find_map(|i| match i {
            PlacementIntent::Overlay { monitor, hints } => Some(hints.iter().find_map(|h| match h {
                OverlayHint::InsertionSeam { rect } | OverlayHint::JoinBar { rect } => Some((*monitor, *rect)),
                _ => None,
            })),
            _ => None,
        })
    }

    #[test]
    fn a_window_lifts_only_past_16_px_then_its_column_closes_up_and_only_a_new_column_hint_shows() {
        let (mut b, at) = pressed();
        let out = ov(&mut b, PointerPhase::Moved, (at.0 - LIFT_PX + 20.0, at.1));
        assert_eq!(sizes(&b), [2, 1], "still in the strip under the lift");
        assert!(hint(&out).is_none());
        let out = ov(&mut b, PointerPhase::Moved, (at.0 - LIFT_PX - 20.0, at.1));
        assert_eq!(sizes(&b), [2], "its column closed up, nothing parted for a gap");
        let (_, bar) = hint(&out).flatten().expect("a hint over the seam");
        assert!(bar.h > bar.w, "a vertical new-column bar, not a join: {bar:?}");
    }

    /// One-scene-2 ticket 04: a carried column holds its seam by the window carry's 20 px, not 16.
    #[test]
    fn a_carried_column_holds_its_seam_by_20_px() {
        let (mut b, at) = pressed();
        let y = at.1;
        let mut cur = None;
        let mut feed = |b: &mut Bench, x: f64| {
            if let Some(h) = hint(&ov(b, PointerPhase::Moved, (x, y))).flatten() {
                cur = Some(h.1);
            }
            cur
        };
        let mut x = at.0 - LIFT_PX - 20.0;
        let first = feed(&mut b, x);
        while feed(&mut b, x) == first {
            x -= 1.0;
            assert!(x > -4_000.0, "the seam never moved");
        }
        let moved = feed(&mut b, x);
        assert_eq!(feed(&mut b, x + 18.0), moved, "18 px back keeps the seam");
        assert_ne!(feed(&mut b, x + 22.0), moved, "22 px back gives it up");
    }

    #[test]
    fn esc_returns_the_column_and_a_drop_lands_it_and_overview_stays_up() {
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 - LIFT_PX - 20.0, at.1));
        b.press(Chord { vk: niriwin::model::input::VK_ESCAPE, modifiers: 0 });
        assert!(b.layout.overview_open());
        assert_eq!(sizes(&b), [2, 1]);

        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 - LIFT_PX - 20.0, at.1));
        ov(&mut b, PointerPhase::Up, (at.0 - LIFT_PX - 20.0, at.1));
        assert!(b.layout.overview_open());
        assert_eq!(sizes(&b).len(), 2);
    }
}

// Ticket overview-niri-motion/07: the zoom bar is an overview region of the model's.
mod zoom_bar {
    use super::*;
    use niriwin::model::events::{OverlayEvent, OverlaySurface, PointerInput, PointerPhase};
    use niriwin::model::overview::ZOOM_BAR_MAX;

    fn open() -> Bench {
        let mut b = Bench::with(3);
        b.layout.toggle_overview(1_000);
        b
    }

    fn press(b: &mut Bench, phase: PointerPhase, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        let event = OverlayEvent { surface: OverlaySurface::Overview, phase, at };
        b.feed(DomainEvent::Overlay { event, at_ms })
    }

    fn bar(b: &Bench) -> overview::ZoomBar {
        b.layout.overview_bars().first().expect("a bar per monitor").1
    }

    fn centre(r: Rect) -> (f64, f64) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    fn last_camera(out: &[PlacementIntent]) -> Option<(overview::Camera, Option<(f64, f64)>)> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::OverviewCamera { camera, anchor, .. } => Some((camera.clone(), *anchor)),
            _ => None,
        })
    }

    #[test]
    fn dragging_the_thumb_zooms_about_the_centre_and_never_pans() {
        let mut b = open();
        let (before, from) = (bar(&b), b.layout.overview_standing_pictures()[0].1.clone());
        let start = centre(before.thumb);
        press(&mut b, PointerPhase::Down, start, 2_000);
        let up = press(&mut b, PointerPhase::Moved, (start.0, start.1 - 60.0), 2_010);
        let (cam, anchor) = last_camera(&up).expect("a drag publishes the camera");
        assert!(cam.zoom > from.zoom, "{} vs {}", cam.zoom, from.zoom);
        let work = b.layout.overview_standing_pictures()[0].0.work;
        assert_eq!(anchor, Some(centre(work)), "the monitor's centre holds still");
        let out = press(&mut b, PointerPhase::Up, (start.0, start.1 - 60.0), 2_020);
        assert!(!out.iter().any(|i| matches!(i, PlacementIntent::OverviewClose { .. })), "{out:?}");
        let (after, now) = (bar(&b), b.layout.overview_standing_pictures()[0].1.clone());
        assert!(after.thumb.y < before.thumb.y, "the thumb rose with the zoom");
        assert_eq!((now.offsets, now.shown), (from.offsets, from.shown), "no pan, no scroll");
        assert!(b.layout.overview_open());
    }

    #[test]
    fn a_track_click_glides_there_and_the_thumb_stops_short_of_the_close_point() {
        let mut b = open();
        let track = bar(&b).track;
        let out = press(&mut b, PointerPhase::Down, (track.x + 1.0, track.y + 1.0), 2_000);
        let (cam, anchor) = last_camera(&out).expect("the click publishes the camera");
        assert!(anchor.is_some());
        assert!(cam.zoom <= ZOOM_BAR_MAX + 1e-9 && cam.zoom > 0.7, "{}", cam.zoom);
        press(&mut b, PointerPhase::Up, (track.x + 1.0, track.y + 1.0), 2_010);
        assert!(b.layout.overview_open(), "a click on the bar is no click on a tile");
        assert!(bar(&b).thumb.y >= track.y - 1e-9, "the thumb stays on its track");
        // And a click at the very bottom reaches the lowest zoom, not below it.
        let out = press(&mut b, PointerPhase::Down, (track.x + 1.0, track.bottom() - 1.0), 3_000);
        let (cam, _) = last_camera(&out).expect("camera");
        let low = overview::zoom_min(b.layout.overview_standing_pictures()[0].0.work.h);
        assert!((cam.zoom - low).abs() < 0.05 * low, "{} vs {low}", cam.zoom);
    }

    #[test]
    fn the_canvas_never_moves_the_bar_and_a_key_zoom_moves_the_thumb() {
        let mut b = open();
        let before = bar(&b);
        press(&mut b, PointerPhase::Down, (5.0, 400.0), 2_000);
        press(&mut b, PointerPhase::Moved, (5.0, 380.0), 2_001);
        press(&mut b, PointerPhase::Moved, (5.0, 300.0), 2_020);
        press(&mut b, PointerPhase::Up, (5.0, 300.0), 2_030);
        assert_eq!(bar(&b).track, before.track);
        assert_eq!(bar(&b).thumb, before.thumb, "a pan of the canvas leaves the thumb");
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 600.0, y: 450.0 }, at_ms: 2_100 });
        b.feed(DomainEvent::Pointer { input: PointerInput::Zoom { delta: -120 }, at_ms: 2_200 });
        assert!(bar(&b).thumb.y > before.thumb.y, "zooming out lowers the thumb");
    }

    #[test]
    fn the_wheel_over_the_bar_zooms_without_ctrl() {
        let mut b = open();
        let before = bar(&b);
        let at = centre(before.track);
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: at.0, y: at.1 }, at_ms: 2_000 });
        let out = b.feed(DomainEvent::Pointer { input: PointerInput::Wheel { horizontal: false, delta: 120, shift: false }, at_ms: 2_010 });
        let (cam, anchor) = last_camera(&out).expect("camera");
        assert!(anchor.is_some() && bar(&b).thumb.y < before.thumb.y, "{anchor:?}");
        assert_eq!(cam.shown, 0, "the wheel on the bar zooms, it does not scroll the canvas");
    }
}

// The fix pass after the review of overview-niri-motion (items refer to `.scratch/overview-niri-motion/review.md`).
mod review_fixes {
    use super::niri_drag::ov;
    use super::*;
    use niriwin::model::events::{PointerInput, PointerPhase};
    use super::LIFT_PX;
    use niriwin::model::overview::PLATE_H;

    fn open(n: u64) -> Bench {
        let mut b = Bench::with(n);
        b.layout.toggle_overview(1_000);
        b
    }

    fn feed(b: &mut Bench, input: PointerInput, at_ms: u64) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::Pointer { input, at_ms })
    }

    fn tile(b: &Bench, id: u64) -> Rect {
        let rows = b.layout.overview_rows();
        rows.iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).find(|t| t.id.0 == id).expect("tile").rect
    }

    fn work(b: &Bench) -> Rect {
        b.layout.overview_standing_pictures()[0].0.work
    }

    // Item 1.
    #[test]
    fn at_the_lowest_zoom_all_ten_rows_stand_on_the_screen_with_the_stack_centred() {
        let mut b = open(3);
        feed(&mut b, PointerInput::Moved { x: 600.0, y: 450.0 }, 1_100);
        for i in 0..40 {
            feed(&mut b, PointerInput::Zoom { delta: -120 }, 1_200 + i);
        }
        let (rows, work) = (b.layout.overview_rows(), work(&b));
        assert_eq!(rows.len(), 10);
        for r in &rows {
            assert!(r.view.y - PLATE_H >= work.y - 1e-6 && r.view.bottom() <= work.bottom() + 1e-6, "row {}: {:?}", r.workspace, r.view);
        }
        let (top, bottom) = (rows[0].view.y - PLATE_H - work.y, work.bottom() - rows[9].view.bottom());
        assert!((top - bottom).abs() < 1e-6, "centred: {top} vs {bottom}");
    }

    // Item 2.
    #[test]
    fn a_window_dropped_on_a_column_lands_in_the_slot_the_join_hint_showed() {
        let mut b = Bench::with(3);
        b.consume();
        b.layout.toggle_overview(2_000);
        let r = tile(&b, 3);
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        ov(&mut b, PointerPhase::Down, at);
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX + 20.0, at.1));
        let t = tile(&b, 1);
        let target = (t.x + t.w / 2.0, t.y + 2.0);
        let out = ov(&mut b, PointerPhase::Moved, target);
        // Map decision 5: the hint is the tile the window gets, so it stands on the column's top edge.
        let hint = out.iter().find_map(|i| match i {
            PlacementIntent::Overlay { monitor, hints } => hints.iter().find_map(|h| match h {
                niriwin::model::intents::OverlayHint::JoinBar { rect } => Some((*monitor, *rect)),
                _ => None,
            }),
            _ => None,
        });
        assert!(hint.is_some_and(|h| (h.1.y - t.y).abs() < 0.5), "the hint stands on the column's top edge: {hint:?} vs {t:?}");
        ov(&mut b, PointerPhase::Up, target);
        let rows = b.layout.overview_rows();
        let ids: Vec<u64> = rows[0].columns[0].tiles.iter().map(|t| t.id.0).collect();
        assert_eq!(ids, [3, 1, 2], "inserted at the top, where the hint was");
    }

    // Ticket corners-edges/11: the hint is a function of the target, not of the pointer.
    #[test]
    fn a_move_resolving_to_the_same_target_publishes_no_new_hint_and_a_new_target_publishes_at_once() {
        let mut b = Bench::with(3);
        b.consume();
        b.layout.toggle_overview(2_000);
        let r = tile(&b, 3);
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        ov(&mut b, PointerPhase::Down, at);
        ov(&mut b, PointerPhase::Moved, (at.0 + LIFT_PX + 20.0, at.1));
        let t = tile(&b, 1);
        // Map decision 4: a published hint is an overlay list.
        let marker = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::Overlay { .. }));
        let first = ov(&mut b, PointerPhase::Moved, (t.x + t.w / 2.0, t.y + 2.0));
        assert!(marker(&first), "a new target is published");
        let same = ov(&mut b, PointerPhase::Moved, (t.x + t.w / 2.0 + 3.0, t.y + 3.0));
        assert!(!marker(&same), "the same target publishes nothing");
        let other = ov(&mut b, PointerPhase::Moved, (t.x + t.w / 2.0, t.bottom() - 2.0));
        assert!(marker(&other), "another target replaces it at once");
    }

    // Item 3.
    #[test]
    fn a_move_starting_on_a_panned_row_carries_the_pan_to_nothing_instead_of_snapping() {
        use niriwin::model::overview::{Camera, CameraMove};
        use niriwin::model::spring::tuning;
        let cam = |zoom: f64, pan| Camera { zoom, shown: 0, shift: 0.0, offsets: vec![0.0], pan, selected: None };
        let mut mv = CameraMove::new(cam(0.5, Some((0, 120.0))), cam(1.0, None), 0.0, 1.0, Some(tuning(1.0, 0.0)));
        assert_eq!(mv.camera().pan, Some((0, 120.0)), "the first frame is where the eye was");
        for _ in 0..6 {
            mv.step(0.016);
        }
        let mid = mv.camera().pan.expect("still panned mid-move").1;
        assert!(mid > 0.0 && mid < 120.0, "{mid}");
        for _ in 0..600 {
            mv.step(0.016);
        }
        assert_eq!(mv.camera(), cam(1.0, None));
    }

    // Item 10, second bullet.
    #[test]
    fn reversing_a_move_that_is_only_a_scroll_keeps_its_velocity() {
        use niriwin::model::overview::{Camera, CameraMove};
        use niriwin::model::spring::tuning;
        let cam = |x: f64| Camera { zoom: 0.5, shown: 0, shift: 0.0, offsets: vec![x], pan: None, selected: None };
        let t = Some(tuning(1.0, 0.0));
        let mut mv = CameraMove::new(cam(0.0), cam(300.0), 0.0, 0.0, t);
        for _ in 0..4 {
            mv.step(0.016);
        }
        let before = mv.camera().offsets[0];
        let mut back = mv.reverse(cam(0.0), 0.0, t);
        back.step(0.004);
        assert!(back.camera().offsets[0] > before, "it goes on a moment the way it was going");
    }

    fn camera_pan(b: &Bench) -> Option<(usize, f64)> {
        b.layout.overview_standing_pictures()[0].1.pan
    }

    fn offsets(b: &Bench) -> Vec<f64> {
        b.layout.overview_standing_pictures()[0].1.offsets.clone()
    }

    // Items 4 and 6.
    #[test]
    fn a_zoom_pans_only_the_camera_within_the_strips_room_and_never_scrolls_the_strip() {
        let mut b = open(10);
        let before = offsets(&b);
        b.clock = 5_000;
        feed(&mut b, PointerInput::Moved { x: 100.0, y: 450.0 }, 1_100);
        feed(&mut b, PointerInput::Zoom { delta: -120 }, 1_200);
        let pan = camera_pan(&b).expect("a zoom about a point off the strip pans the camera").1;
        assert!(pan > 0.0);
        // A press that goes nowhere stops the glide; it must not scroll the real strip by the zoom's pan.
        ov(&mut b, PointerPhase::Down, (5.0, 450.0));
        ov(&mut b, PointerPhase::Up, (5.0, 450.0));
        assert_eq!(offsets(&b), before, "zoom moves the camera, never the strips");
        assert_eq!(camera_pan(&b).map(|p| p.1), Some(pan), "and the camera keeps standing where the zoom left it");
        // Zooming back in would pull the strip's start off its left room: clamped.
        feed(&mut b, PointerInput::Zoom { delta: 240 }, 1_300);
        assert!(camera_pan(&b).is_none_or(|p| p.1 >= -1e-9), "{:?}", camera_pan(&b));
    }

    #[test]
    fn a_grab_on_another_row_keeps_the_pan_a_zoom_left_on_this_one() {
        let mut b = open(10);
        b.clock = 5_000;
        feed(&mut b, PointerInput::Moved { x: 100.0, y: 450.0 }, 1_100);
        feed(&mut b, PointerInput::Zoom { delta: -120 }, 1_200);
        ov(&mut b, PointerPhase::Down, (5.0, 450.0));
        ov(&mut b, PointerPhase::Up, (5.0, 450.0));
        let x = tile(&b, 1).x;
        let row1 = b.layout.overview_rows()[1].rect;
        let y = row1.y + row1.h / 2.0;
        ov(&mut b, PointerPhase::Down, (5.0, y));
        ov(&mut b, PointerPhase::Moved, (65.0, y));
        assert_eq!(tile(&b, 1).x, x, "the picture does not jump when another row is grabbed");
    }

    // Item 7.
    #[test]
    fn a_horizontal_touchpad_follows_one_to_one_then_coasts() {
        use niriwin::model::events::PointerInput::Wheel;
        let mut b = open(10);
        feed(&mut b, PointerInput::Moved { x: 600.0, y: 450.0 }, 1_050);
        for i in 0..4 {
            let out = feed(&mut b, Wheel { horizontal: true, delta: 30, shift: false }, 1_100 + i * 4);
            assert!(!out.iter().any(|i| matches!(i, PlacementIntent::OverviewThrow { .. })), "following, not throwing");
        }
        assert_eq!(camera_pan(&b), Some((0, 120.0)), "30 units a frame, four frames, 1 px each");
        let out = b.feed(DomainEvent::PanTick { at_ms: 1_200 });
        let throw = out.iter().find_map(|i| if let PlacementIntent::OverviewThrow { throw, .. } = i { Some(*throw) } else { None });
        assert!(throw.is_some_and(|t| !t.vertical && t.velocity.abs() > 0.0), "the lift throws the row: {out:?}");
    }

    // Item 10, first bullet.
    #[test]
    fn the_thumb_follows_the_pointer_and_only_a_track_click_glides() {
        use niriwin::model::events::{OverlayEvent, OverlaySurface};
        let mut b = open(3);
        let bar = b.layout.overview_bars()[0].1;
        let follow = |out: &[PlacementIntent]| {
            out.iter().rev().find_map(|i| if let PlacementIntent::OverviewCamera { follow, .. } = i { Some(*follow) } else { None })
        };
        let ev = |b: &mut Bench, phase, at: (f64, f64), at_ms| {
            b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms })
        };
        let out = ev(&mut b, PointerPhase::Down, (bar.track.x + 1.0, bar.track.y + 1.0), 2_000);
        assert_eq!(follow(&out), Some(false), "a track click glides there");
        ev(&mut b, PointerPhase::Up, (bar.track.x + 1.0, bar.track.y + 1.0), 2_010);
        let thumb = b.layout.overview_bars()[0].1.thumb;
        let start = (thumb.x + 1.0, thumb.y + thumb.h / 2.0);
        ev(&mut b, PointerPhase::Down, start, 3_000);
        let out = ev(&mut b, PointerPhase::Moved, (start.0, start.1 + 40.0), 3_010);
        assert_eq!(follow(&out), Some(true), "dragging the thumb is 1:1");
    }

    // Item 8.
    #[test]
    fn a_tabbed_columns_tile_is_the_rectangle_under_the_tab_strip() {
        let mut b = Bench::with(2);
        b.layout.configure(&niriwin::model::config::Config::parse("[appearance]\ntab-strip = 24\n"), &[]);
        b.consume();
        b.press(Chord { vk: niriwin::model::input::VK_W, modifiers: WIN });
        b.layout.toggle_overview(2_000);
        let (standing, camera) = b.layout.overview_standing_pictures().remove(0);
        let at_one = overview::Camera { zoom: 1.0, shift: 0.0, pan: None, selected: None, ..camera };
        let rows = standing.rows(&at_one);
        let t = rows[0].columns[0].tiles[0];
        let placed = b.rect(t.id.0).expect("the visible tab is on the desktop");
        assert_eq!((t.rect.x, t.rect.y, t.rect.w, t.rect.h), (placed.x, placed.y, placed.w, placed.h));
    }
}

// The ring around a column takes its radius from the window's corner shape, full width or
// not (`tests/corner_shape.rs` drives it through the layout).
// Also here because the pipeline's red-first check runs this one module only.
#[test]
fn a_ring_radius_follows_the_shape() {
    use niriwin::model::config::CornerShape;
    assert_eq!(CornerShape::Round.radius(8.0), 8.0);
    assert_eq!(CornerShape::Small.radius(8.0), 4.0);
    assert_eq!(CornerShape::Square.radius(8.0), 0.0);
}

// Ticket corners-edges/10: the overview mouse choices, each value of each setting at the seam.
mod overview_mouse {
    use super::*;
    use niriwin::model::config::Config;
    use niriwin::model::events::{OverlayEvent, OverlaySurface, PointerInput, PointerPhase};

    fn open(n: u64, setting: &str) -> Bench {
        let mut b = Bench::with(n);
        b.layout.configure(&Config::parse(&format!("[layout]\n{setting}\n")), &[]);
        b.layout.toggle_overview(1_000);
        b
    }

    fn ov(b: &mut Bench, phase: PointerPhase, at: (f64, f64), at_ms: u64) {
        b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::Overview, phase, at }, at_ms });
    }

    /// Window 1's tile: where the picture stands.
    fn picture(b: &Bench) -> Rect {
        let rows = b.layout.overview_rows();
        rows.iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).find(|t| t.id.0 == 1).expect("tile").rect
    }

    #[test]
    fn left_drag_on_empty_space_pans_when_ours_and_a_click_closes_when_niri() {
        for (word, pans) in [("\"ours\"", true), ("\"niri\"", false)] {
            // Ten columns: a strip long enough for a pan to have room.
            let mut b = open(10, &format!("overview-left-drag = {word}"));
            let before = picture(&b);
            // Dragged left: the row's pan starts at its far left and can only grow.
            ov(&mut b, PointerPhase::Down, (65.0, 450.0), 2_000);
            ov(&mut b, PointerPhase::Moved, (5.0, 450.0), 2_010);
            assert_eq!(picture(&b) != before, pans, "{word}");
            ov(&mut b, PointerPhase::Up, (5.0, 450.0), 2_020);
            if !pans {
                assert!(!b.layout.overview_open(), "niri: the release is a click that closes overview");
            }
        }
    }

    #[test]
    fn shift_wheel_focus_steps_from_the_column_under_the_pointer_not_the_focused_one() {
        let mut b = open(3, "overview-shift-wheel = \"focus\"");
        let rows = b.layout.overview_rows();
        let r = rows.iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).find(|t| t.id.0 == 3).unwrap().rect;
        // Window 1 is focused; the pointer is on column 3; a notch up goes left of 3, to 2.
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: r.x + r.w / 2.0, y: r.y + r.h / 2.0 }, at_ms: 1_050 });
        b.feed(DomainEvent::Pointer { input: PointerInput::Wheel { horizontal: false, delta: 120, shift: true }, at_ms: 1_100 });
        let out = b.layout.toggle_overview(2_000);
        let focus = out.iter().find_map(|i| if let PlacementIntent::Focus { id } = i { Some(id.0) } else { None });
        assert_eq!(focus, Some(2), "{out:?}");
    }

    #[test]
    fn shift_wheel_focuses_the_next_column_or_carries_the_column_to_a_workspace() {
        for (word, carries) in [("\"focus\"", false), ("\"carry\"", true)] {
            let mut b = open(3, &format!("overview-shift-wheel = {word}"));
            b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 600.0, y: 450.0 }, at_ms: 1_050 });
            let cols = |b: &Bench| b.layout.overview_rows().iter().find(|r| r.workspace == 0).unwrap().columns.len();
            assert_eq!(cols(&b), 3);
            b.feed(DomainEvent::Pointer {
                input: PointerInput::Wheel { horizontal: false, delta: -120, shift: true },
                at_ms: 1_100,
            });
            assert_eq!(cols(&b), if carries { 2 } else { 3 }, "{word}");
        }
    }
}

// Ticket corners-edges/09: thresholds, zoom-scaled lift, the right button mid-carry.
mod thresholds_and_carry {
    use super::niri_drag::{ov, sizes};
    use super::*;
    use niriwin::model::events::PointerPhase;
    use niriwin::model::layout::DRAG_PX;

    fn pressed() -> (Bench, (f64, f64)) {
        let mut b = Bench::with(3);
        b.consume();
        b.layout.toggle_overview(2_000);
        let rows = b.layout.overview_rows();
        let r = rows.iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).find(|t| t.id.0 == 2).unwrap().rect;
        let at = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        ov(&mut b, PointerPhase::Down, at);
        (b, at)
    }

    #[test]
    fn the_column_in_hand_is_published_at_nine_tenths_opacity() {
        let mut b = Bench::with(3);
        b.consume();
        b.layout.toggle_overview(2_000);
        let p = b.layout.overview_rows().iter().flat_map(|r| &r.columns).next().unwrap().plate;
        let at = (p.x + p.w / 2.0, p.y + p.h / 2.0);
        ov(&mut b, PointerPhase::Down, at);
        let mut out = ov(&mut b, PointerPhase::Moved, (at.0 + niriwin::model::layout::LIFT_PX + 1.0, at.1 + 1.0));
        out.extend(ov(&mut b, PointerPhase::Moved, (at.0 + 40.0, at.1 + 5.0)));
        // Map decision 16: the column in hand is the strip's drag thumbnail, at the strip's 0.9.
        let opacity = out.iter().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
                niriwin::model::intents::OverlayHint::DragThumbnail { opacity, .. } => Some(*opacity),
                _ => None,
            }),
            _ => None,
        });
        assert_eq!(opacity.expect("a column in hand is drawn"), 0.9);
    }

    #[test]
    fn seven_px_is_a_click_and_eight_is_a_drag() {
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + 7.0, at.1));
        let out = ov(&mut b, PointerPhase::Up, (at.0 + 7.0, at.1));
        assert!(!b.layout.overview_open(), "7 px released is a click that lands: {out:?}");
        let (mut b, at) = pressed();
        assert_eq!(DRAG_PX, 8.0);
        ov(&mut b, PointerPhase::Moved, (at.0 + 8.0, at.1));
        ov(&mut b, PointerPhase::Up, (at.0 + 8.0, at.1));
        assert!(b.layout.overview_open(), "8 px released is a drag, not a click");
    }

    #[test]
    fn the_lift_is_16_screen_px_and_a_release_before_it_springs_back() {
        let (mut b, at) = pressed();
        // 16 px of screen travel at any zoom (map decision 10); 12 is a drag that lifts nothing.
        ov(&mut b, PointerPhase::Moved, (at.0 + 17.0, at.1));
        assert_eq!(sizes(&b)[..2], [1, 1], "lifted at 17 screen px");
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + 12.0, at.1));
        assert_eq!(sizes(&b)[..2], [2, 1], "12 screen px: not lifted");
        ov(&mut b, PointerPhase::Up, (at.0 + 12.0, at.1));
        assert_eq!(sizes(&b)[..2], [2, 1], "released before the lift: back in its column");
    }

    #[test]
    fn the_right_button_mid_carry_floats_the_drop_and_again_tiles_it() {
        // A float is on no strip, so it has no tile; a tiled drop leaves all three.
        let float_count = |b: &Bench| 3 - sizes(b).iter().sum::<usize>();
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + 200.0, at.1));
        b.feed(DomainEvent::OverviewPan { button: niriwin::model::events::MouseButton::Right, phase: PointerPhase::Down, at: (at.0 + 200.0, at.1), at_ms: 3_000 });
        ov(&mut b, PointerPhase::Up, (at.0 + 200.0, at.1));
        assert_eq!(float_count(&b), 1, "dropped as a float");
        let (mut b, at) = pressed();
        ov(&mut b, PointerPhase::Moved, (at.0 + 200.0, at.1));
        b.feed(DomainEvent::OverviewPan { button: niriwin::model::events::MouseButton::Right, phase: PointerPhase::Down, at: (at.0 + 200.0, at.1), at_ms: 3_000 });
        b.feed(DomainEvent::OverviewPan { button: niriwin::model::events::MouseButton::Right, phase: PointerPhase::Down, at: (at.0 + 200.0, at.1), at_ms: 3_001 });
        ov(&mut b, PointerPhase::Up, (at.0 + 200.0, at.1));
        assert_eq!(float_count(&b), 0, "pressed twice: tiled");
    }
}

/// The hot corner is the pointer's own door to overview; the full seam is in `hot_corner.rs`.
#[test]
fn the_pointer_arriving_on_the_top_left_pixel_opens_overview() {
    let mut layout = Layout::new(64);
    layout.handle(&DomainEvent::Topology {
        monitors: vec![MonitorDesc { id: MON, key: None, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true }],
        desktop: DESKTOP,
        at_ms: 0,
    });
    layout.handle(&DomainEvent::Cursor { at: (0.0, 0.0), fullscreen: vec![], at_ms: 1 });
    assert!(layout.overview_open());
}

#[test]
fn an_anchor_places_a_window_inward_from_its_corner_or_centred_on_its_side() {
    use niriwin::model::rules::Anchor;
    // Two work areas of different sizes and origins, one window, offsets (16, 10).
    for work in [(0.0, 0.0, 2560.0, 1400.0), (2560.0, 40.0, 1920.0, 1000.0)] {
        let (x, y, w, h) = work;
        let (right, bottom) = (x + w - 800.0, y + h - 600.0);
        let (mid_x, mid_y) = (x + (w - 800.0) / 2.0, y + (h - 600.0) / 2.0);
        for (a, want) in [
            (Anchor::TopLeft, (x + 16.0, y + 10.0)),
            (Anchor::TopRight, (right - 16.0, y + 10.0)),
            (Anchor::BottomLeft, (x + 16.0, bottom - 10.0)),
            (Anchor::BottomRight, (right - 16.0, bottom - 10.0)),
            (Anchor::Top, (mid_x, y + 10.0)),
            (Anchor::Bottom, (mid_x, bottom - 10.0)),
            (Anchor::Left, (x + 16.0, mid_y)),
            (Anchor::Right, (right - 16.0, mid_y)),
        ] {
            assert_eq!(a.place(work, (800.0, 600.0), (16.0, 10.0)), want, "{a:?} in {work:?}");
        }
    }
    assert_eq!(Anchor::default(), Anchor::TopLeft);
}

// corners-edges 08: the right button pans a row in overview, over a window too.
mod overview_button_pan {
    use super::*;
    use niriwin::model::events::{MouseButton, PointerPhase};

    #[test]
    fn a_right_drag_over_a_window_moves_the_picture_and_lifts_nothing() {
        let mut b = Bench::with(8);
        b.layout.toggle_overview(1_000);
        let tile = |b: &Bench| b.layout.overview_rows().iter().flat_map(|r| &r.columns).flat_map(|c| &c.tiles).find(|t| t.id.0 == 1).expect("tile").rect;
        let before = tile(&b);
        let at = (before.x + before.w / 2.0, before.y + before.h / 2.0);
        let pan = |b: &mut Bench, phase, dx: f64| {
            b.feed(DomainEvent::OverviewPan { button: MouseButton::Right, phase, at: (at.0 - dx, at.1), at_ms: 1_100 });
        };
        pan(&mut b, PointerPhase::Down, 0.0);
        pan(&mut b, PointerPhase::Moved, 3.0);
        assert!((tile(&b).x - (before.x - 3.0)).abs() < 1e-6);
        assert!(!b.layout.overview_carrying());
        pan(&mut b, PointerPhase::Up, 3.0);
        assert!(b.layout.overview_open());
    }
}

mod witnessed_load {
    use niriwin::model::events::{ContentDragEvent, DomainEvent, MonitorDesc};
    use niriwin::model::geom::Rect;
    use niriwin::model::ids::MonitorId;
    use niriwin::model::layout::Layout;

    #[test]
    fn overview_witnessing_a_load_makes_the_drag_known() {
        let r = Rect::new(0.0, 0.0, 1200.0, 900.0);
        let mut l = Layout::new(64);
        let m = MonitorId(1);
        l.handle(&DomainEvent::Topology {
            monitors: vec![MonitorDesc { id: m, bounds: r, work_area: r, scale: 1.0, primary: true, key: None }],
            desktop: r,
            at_ms: 0,
        });
        assert!(!l.content_drag_open());
        l.handle(&DomainEvent::ContentDrag { event: ContentDragEvent::Witness { monitor: m }, at_ms: 1 });
        assert!(l.content_drag_open());
    }

    #[test]
    fn a_load_entering_the_bar_is_known_with_the_default_config() {
        let r = Rect::new(0.0, 0.0, 1200.0, 900.0);
        let mut l = Layout::new(64);
        let m = MonitorId(1);
        l.handle(&DomainEvent::Topology {
            monitors: vec![MonitorDesc { id: m, bounds: r, work_area: r, scale: 1.0, primary: true, key: None }],
            desktop: r,
            at_ms: 0,
        });
        let out = l.handle(&DomainEvent::ContentDrag {
            event: ContentDragEvent::Enter { monitor: m, shelvable: false },
            at_ms: 1,
        });
        assert!(out.is_empty(), "{out:?}");
        assert!(l.content_drag_open());
    }
}

mod edge_scroll_rule {
    use niriwin::model::edge_scroll::{ramp, Clock, VIEW};

    #[test]
    fn no_scroll_before_the_delay_then_the_ramp_speed_and_a_stop_on_leaving() {
        let pull = ramp(1200.0, 0.0, VIEW.band);
        assert_eq!(pull, 1.0);
        let mut c = Clock::default();
        assert_eq!(c.tick(pull, 1_000, &VIEW), 0.0);
        assert_eq!(c.tick(pull, 1_050, &VIEW), 0.0, "inside the 100 ms delay");
        assert!((c.tick(pull, 1_110, &VIEW) - 15.0).abs() < 1e-9, "10 ms at 1500 px/s");
        assert_eq!(c.tick(0.0, 1_120, &VIEW), 0.0, "leaving the band stops it");
        assert_eq!(c.speed, 0.0);
    }
}

mod overview_list_scroll_pull {
    use niriwin::model::geom::Rect;
    use niriwin::model::overview::scroll_pull;

    #[test]
    fn fifty_px_bands_and_only_beside_the_strip() {
        let area = Rect::new(0.0, 0.0, 2400.0, 1200.0);
        let strip = (600.0, 1800.0);
        assert!(scroll_pull(area, strip, (1000.0, 1199.0), 50.0) > 0.97);
        assert!(scroll_pull(area, strip, (1000.0, 1160.0), 50.0) > 0.0, "40 px in");
        assert_eq!(scroll_pull(area, strip, (1000.0, 1100.0), 50.0), 0.0);
        assert_eq!(scroll_pull(area, strip, (300.0, 1199.0), 50.0), 0.0, "beside the strip");
    }
}

// Ticket corners-edges/06: a known load resting 750 ms over a window on the live strip activates it.
mod live_strip_hold {
    use super::*;
    use niriwin::model::config::Config;
    use niriwin::model::events::{ContentDragEvent, PointerInput};

    fn moved(b: &mut Bench, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: at.0, y: at.1 }, at_ms })
    }

    /// Four windows; a known load carried into the right band scrolls the strip until the
    /// last one straddles the edge. Returns its id and a point on its visible part.
    fn partly_hidden() -> (Bench, WindowId, (f64, f64)) {
        let mut b = Bench::with(4);
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 200 });
        known(&mut b);
        moved(&mut b, (1_195.0, 400.0), 1_000);
        for t in [1_100, 1_200, 1_300] {
            b.feed(DomainEvent::PanTick { at_ms: t });
        }
        moved(&mut b, (100.0, 400.0), 1_310);
        let (id, r) = b
            .on_screen()
            .into_iter()
            .find(|(_, r)| r.x < 1100.0 && r.x + r.w > 1200.0)
            .unwrap_or_else(|| panic!("{:?}", b.on_screen()));
        (b, WindowId(id), (r.x + 20.0, 400.0))
    }

    fn known(b: &mut Bench) {
        b.feed(DomainEvent::ContentDrag { event: ContentDragEvent::Witness { monitor: MON }, at_ms: 300 });
    }

    #[test]
    fn rests_750_ms_then_focuses_and_brings_it_into_view() {
        let (mut b, id, p) = partly_hidden();
        moved(&mut b, p, 2_000);
        assert!(rects(&b.feed(DomainEvent::PanTick { at_ms: 2_749 })).is_empty());
        let out = b.feed(DomainEvent::PanTick { at_ms: 2_750 });
        assert!(rects(&out).contains(&id), "the strip moved: {out:?}");
        assert!(b.rect(id.0).is_some_and(|r| r.x + r.w <= 1200.0), "in view: {:?}", b.rect(id.0));
        // The real foreground waits for the drop; the model's focus is the activated window's.
        b.feed(DomainEvent::Key { chord: Chord { vk: niriwin::model::input::VK_ESCAPE, modifiers: 0 }, at_ms: 2_800 });
        let left = b.feed(DomainEvent::Key { chord: LEFT, at_ms: 2_900 });
        assert_eq!(focused(&left), vec![id.0 - 1], "{left:?}");
    }

    #[test]
    fn moving_off_before_750_ms_does_nothing() {
        let (mut b, _, p) = partly_hidden();
        moved(&mut b, p, 2_000);
        moved(&mut b, (100.0, 400.0), 2_700);
        assert!(rects(&b.feed(DomainEvent::PanTick { at_ms: 2_800 })).is_empty());
        assert!(rects(&b.feed(DomainEvent::PanTick { at_ms: 3_400 })).is_empty(), "the clock restarted at 2_700");
    }

    #[test]
    fn a_guess_does_nothing_with_the_switch_off_and_holds_with_it_on() {
        for (on, want) in [(false, 0), (true, 1)] {
            let mut b = Bench::with(3);
            let mut c = Config::default();
            c.content_drag.guess = on;
            b.feed(DomainEvent::Configured { config: Box::new(c), at_ms: 150 });
            b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 200 });
            moved(&mut b, (100.0, 400.0), 250);
            b.feed(DomainEvent::Pointer {
                input: PointerInput::Button { button: niriwin::model::events::MouseButton::Left, down: true },
                at_ms: 260,
            });
            moved(&mut b, (600.0, 400.0), 300);
            b.feed(DomainEvent::PanTick { at_ms: 1_100 });
            b.feed(DomainEvent::Key { chord: Chord { vk: niriwin::model::input::VK_ESCAPE, modifiers: 0 }, at_ms: 1_200 });
            let left = b.feed(DomainEvent::Key { chord: LEFT, at_ms: 1_300 });
            assert_eq!(focused(&left).len(), want, "guess switch {on}: {left:?}");
        }
    }
}

mod drag_frame_edge_scroll {
    use super::*;
    use niriwin::model::events::{DragEndCause, PointerInput};

    #[test]
    fn a_tiled_windows_drag_frame_in_the_right_band_scrolls_and_settles_the_strip() {
        let mut b = Bench::with(5);
        b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: 100 });
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 1199.9, y: 400.0 }, at_ms: 101 });
        b.feed(DomainEvent::PanTick { at_ms: 102 });
        let out = b.feed(DomainEvent::PanTick { at_ms: 300 });
        assert!(out.iter().any(|i| matches!(i, PlacementIntent::Batch(_))), "scrolled");
        let end = DomainEvent::DragEnded { id: WindowId(1), cause: DragEndCause::MoveSizeEnd, drop_point: (1199.9, 400.0), at_ms: 301 };
        assert!(b.feed(end).iter().any(|i| matches!(i, PlacementIntent::Batch(_))), "settled");
    }
}

mod drag_frame_lift {
    use super::*;
    use niriwin::model::intents::{DragLevel, OverlayHint};

    fn dragging(b: &mut Bench, id: u64) {
        b.feed(DomainEvent::DragStarted { id: WindowId(id), at_ms: 2_000 });
    }

    /// The dragged window reports a frame `dx` px right of where it was taken.
    fn carried(b: &mut Bench, id: u64, dx: f64) {
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(id as f64 * 10.0 + dx, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON,
            at_ms: 2_001,
        });
    }

    /// Every x a window was asked for in `out`, in order.
    fn xs(out: &[PlacementIntent], id: u64) -> Vec<f64> {
        out.iter()
            .filter_map(|i| match i { PlacementIntent::Batch(b) => Some(b), _ => None })
            .flat_map(|b| b.entries().iter().filter(|e| e.id == WindowId(id)).filter_map(|e| match e.target {
                Target::MoveAndSize(r) => Some(r.x),
                _ => None,
            }).collect::<Vec<_>>())
            .collect()
    }

    /// A strip drag in flight when overview opens is handed to it (a thumbnail shows there), handed back
    /// when it closes, and the drop then lands exactly as it does without the round trip.
    #[test]
    fn a_lifted_strip_window_is_handed_to_overview_and_back_and_drops_as_before() {
        use niriwin::model::events::{DragEndCause, PointerInput};
        let run = |toggle: bool| {
            let mut b = Bench::with(3);
            dragging(&mut b, 2);
            carried(&mut b, 2, 100.0);
            b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 500.0, y: 400.0 }, at_ms: 2_002 });
            if toggle {
                let open = b.layout.toggle_overview(2_100);
                assert!(thumb(&open).is_some_and(|t| t.is_some()), "handed over: a thumbnail shows in overview");
                let back = b.layout.toggle_overview(2_200);
                assert!(thumb(&back).is_some_and(|t| t.is_some()), "handed back: still in hand");
            }
            let end = DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (500.0, 400.0), at_ms: 2_300 };
            format!("{:?}", b.feed(end))
        };
        assert_eq!(run(true), run(false));
    }

    /// One scene, stage 5 / 02: `Esc` with the handed-over window in hand puts it back in its own column.
    #[test]
    fn esc_puts_a_handed_over_strip_window_back_where_it_was_lifted_from() {
        use niriwin::model::events::PointerInput;
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        carried(&mut b, 2, 100.0);
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 500.0, y: 400.0 }, at_ms: 2_002 });
        b.layout.toggle_overview(2_100);
        b.feed(DomainEvent::Key { chord: Chord { vk: niriwin::model::input::VK_ESCAPE, modifiers: 0 }, at_ms: 2_200 });
        let row = b.layout.overview_rows().into_iter().find(|r| r.workspace == 0).expect("row");
        let ids: Vec<Vec<u64>> = row.columns.iter().map(|c| c.tiles.iter().map(|t| t.id.0).collect()).collect();
        assert_eq!(ids, vec![vec![1], vec![2], vec![3]]);
    }

    /// One scene, stage 5 / 05: the strip's insert hint comes back with the window when overview hands it back.
    #[test]
    fn the_strips_hint_is_put_back_when_a_handed_over_window_is_handed_back() {
        use niriwin::model::events::PointerInput;
        let seam = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::Overlay { hints, .. } if hints.iter().any(|h| matches!(h, OverlayHint::InsertionSeam { .. } | OverlayHint::JoinBar { .. }))));
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 500.0, y: 400.0 }, at_ms: 2_000 });
        let shown = b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame: Rect::new(120.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_001 });
        assert!(seam(&shown), "the strip shows a hint before the round trip: {shown:?}");
        b.layout.toggle_overview(2_100);
        let back = b.layout.toggle_overview(2_200);
        assert!(seam(&back), "handed back: the strip's hint is shown again: {back:?}");
    }

    /// One scene, stage 5 / 03: a window pressed but not yet moved 16 px when overview opens is handed over too.
    #[test]
    fn a_pressed_window_not_yet_lifted_is_handed_over_and_lifted_when_overview_opens() {
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        let open = b.layout.toggle_overview(2_100);
        assert!(thumb(&open).is_some_and(|t| t.is_some()), "a thumbnail shows in overview");
    }

    /// One scene, stage 5 / 04: a column dragged by its tab strip is handed to overview too (a thumbnail shows
    /// there), and the strip release after the round trip drops exactly as without it.
    #[test]
    fn a_column_dragged_by_its_tab_strip_is_handed_to_overview_and_back_and_drops_as_before() {
        use niriwin::model::events::{OverlayEvent, OverlaySurface, PointerPhase};
        let run = |toggle: bool| {
            let mut b = Bench::with(3);
            let strip = |b: &mut Bench, phase, at, at_ms| b.feed(DomainEvent::Overlay { event: OverlayEvent { surface: OverlaySurface::TabStrip, phase, at }, at_ms });
            pointer_at(&mut b, 500.0, 60.0);
            strip(&mut b, PointerPhase::Down, (500.0, 60.0), 2_000);
            pointer_at(&mut b, 560.0, 90.0);
            strip(&mut b, PointerPhase::Moved, (560.0, 90.0), 2_001);
            if toggle {
                let open = b.layout.toggle_overview(2_100);
                assert!(thumb(&open).is_some_and(|t| t.is_some()), "handed over: a thumbnail shows in overview");
                let back = b.layout.toggle_overview(2_200);
                assert!(thumb(&back).is_some_and(|t| t.is_none()), "handed back: the strip drag shows none");
            }
            format!("{:?}", strip(&mut b, PointerPhase::Up, (560.0, 90.0), 2_300))
        };
        assert_eq!(run(true), run(false));
    }

    /// Ticket drag-feedback/07 (recording 13:02:07): the press that grabs a window activates it, the
    /// activation scrolls the strip to it, and the lift 30 ms later takes it out again - the
    /// neighbours went right and straight back. A press held down scrolls nothing.
    #[test]
    fn the_press_that_grabs_a_window_does_not_scroll_the_strip_before_the_lift() {
        use niriwin::model::events::{MouseButton, PointerInput};
        let wider = Chord { vk: niriwin::model::input::VK_T, modifiers: WIN };
        let mut b = Bench::with(3);
        for i in 1..=3 {
            b.feed(DomainEvent::FocusObserved { id: WindowId(i), monitor: MON, has_owner: false, at_ms: 1_400 + i });
            b.press(wider);
            b.press(wider);
        }
        b.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 1_500 });
        let before: Vec<(u64, f64)> = [2, 3].iter().filter_map(|i| b.rect(*i).map(|r| (*i, r.x))).collect();
        let mut out = b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Left, down: true }, at_ms: 1_990 });
        out.extend(b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 2_000 }));
        out.extend(b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: 2_001 }));
        out.extend(b.feed(DomainEvent::WindowObserved {
            attrs: attrs(1), frame: Rect::new(10.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_002,
        }));
        out.extend(b.feed(DomainEvent::WindowObserved {
            attrs: attrs(1), frame: Rect::new(40.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_020,
        }));
        for (id, x0) in before {
            let mut trace = vec![x0];
            trace.extend(xs(&out, id));
            let Some(end) = b.rect(id).map(|r| r.x) else { continue };
            let dir = (end - x0).signum();
            assert!(trace.windows(2).all(|w| (w[1] - w[0]) * dir >= 0.0), "window {id} went back and forth: {trace:?}");
        }
    }

    #[test]
    fn under_16_px_nothing_leaves_the_strip_and_at_16_the_neighbours_close_the_gap() {
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        carried(&mut b, 2, 15.0);
        assert_eq!(b.rect(3).map(|r| r.x), Some(2.0 * THIRD));
        carried(&mut b, 2, 16.0);
        assert_eq!(b.rect(3).map(|r| r.x), Some(THIRD));
    }

    /// `true` is *hidden*, `false` *normal*; a lift never asks for the middle level.
    fn opacity(out: &[PlacementIntent]) -> Vec<bool> {
        out.iter().filter_map(|i| match i {
            PlacementIntent::DragOpacity { level, .. } => {
                assert_ne!(*level, DragLevel::Translucent);
                Some(*level == DragLevel::Hidden)
            }
            _ => None,
        }).collect()
    }

    /// The thumbnail the last overlay said: `None` no overlay was said, `Some(None)` one without a thumbnail.
    fn thumb(out: &[PlacementIntent]) -> Option<Option<(f64, f64, (f64, f64), f64)>> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.iter().find_map(|h| match h {
                OverlayHint::DragThumbnail { w, h, grip, opacity, .. } => Some((*w, *h, *grip, *opacity)),
                _ => None,
            })),
            _ => None,
        })
    }

    fn pointer_at(b: &mut Bench, x: f64, y: f64) {
        b.feed(DomainEvent::Pointer { input: niriwin::model::events::PointerInput::Moved { x, y }, at_ms: 1_900 });
    }

    fn observed(b: &mut Bench, dx: f64) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(2), frame: Rect::new(20.0 + dx, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_001,
        })
    }

    /// Window 2 as the OS last reported it: 500 x 300 at (100, 100) - the size the thumbnail is a fraction of.
    fn known_frame(b: &mut Bench) -> Rect {
        let frame = Rect::new(100.0, 100.0, 500.0, 300.0);
        b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame, minimized: false, monitor: MON, at_ms: 1_800 });
        frame
    }

    #[test]
    fn below_the_threshold_there_is_no_thumbnail() {
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        let out = observed(&mut b, 15.0);
        assert_eq!(thumb(&out).flatten(), None, "{out:?}");
    }

    /// The move loop's frame at the lift, 500 x 300, with the cursor `grip` into it.
    fn carried_with_cursor(b: &mut Bench, grip: (f64, f64)) -> Vec<PlacementIntent> {
        let frame = Rect::new(700.0, 150.0, 500.0, 300.0);
        pointer_at(b, frame.x + frame.w * grip.0, frame.y + frame.h * grip.1);
        b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame, minimized: false, monitor: MON, at_ms: 2_001 })
    }

    #[test]
    fn the_lift_thumbnail_names_the_rectangle_its_shrink_starts_from() {
        let mut b = Bench::with(3);
        known_frame(&mut b);
        pointer_at(&mut b, 900.0, 300.0);
        dragging(&mut b, 2);
        let out = carried_with_cursor(&mut b, (0.25, 0.5));
        let from = out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
                OverlayHint::DragThumbnail { from, .. } => Some(*from),
                _ => None,
            }),
            _ => None,
        });
        assert_eq!(from, Some(Rect::new(700.0, 150.0, 500.0, 300.0)), "{out:?}");
    }

    #[test]
    fn the_lift_publishes_the_scaled_thumbnail_with_the_grip_and_hides_the_window() {
        let mut b = Bench::with(3);
        // The frame remembered at drag start is stale and the cursor lies beyond it: the
        // grip is read at the lift, from the move loop's frame and the cursor it moves with.
        known_frame(&mut b);
        pointer_at(&mut b, 900.0, 300.0);
        dragging(&mut b, 2);
        let out = carried_with_cursor(&mut b, (0.25, 0.5));
        let (w, h, grip, alpha) = thumb(&out).flatten().expect("a thumbnail");
        assert_eq!(opacity(&out), [true]);
        // 0.4 of 500 is 200, under the 320 px floor: 320 x 192, nearly opaque.
        assert!((w - 320.0).abs() < 1e-9 && (h - 192.0).abs() < 1e-9, "{w}x{h}");
        assert!((grip.0 - 0.25).abs() < 1e-9 && (grip.1 - 0.5).abs() < 1e-9, "{grip:?}");
        assert_eq!(alpha, 0.9);
        assert_eq!(thumb_target(&out), Some((false, false)), "aimed at the strip: {out:?}");
    }

    /// `(floating, sticky)` of the thumbnail the last overlay said.
    fn thumb_target(out: &[PlacementIntent]) -> Option<(bool, bool)> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
                OverlayHint::DragThumbnail { floating, sticky, .. } => Some((*floating, *sticky)),
                _ => None,
            }),
            _ => None,
        })
    }

    #[test]
    fn a_user_set_scale_still_wins_above_the_floor() {
        let mut b = Bench::with(3);
        b.layout.configure(&niriwin::model::config::Config::parse("[layout]
drag-thumbnail-scale = 0.8
"), &[]);
        dragging(&mut b, 2);
        let (w, h, ..) = thumb(&carried_with_cursor(&mut b, (0.5, 0.5))).flatten().expect("a thumbnail");
        assert!((w - 400.0).abs() < 1e-9 && (h - 240.0).abs() < 1e-9, "{w}x{h}");
    }

    #[test]
    fn a_narrow_thumbnail_is_floored_at_320_px_keeping_the_aspect() {
        let mut b = Bench::with(3);
        b.layout.configure(&niriwin::model::config::Config::parse("[layout]
drag-thumbnail-scale = 0.1
"), &[]);
        dragging(&mut b, 2);
        let (w, h, ..) = thumb(&carried_with_cursor(&mut b, (0.5, 0.5))).flatten().expect("a thumbnail");
        assert!((w - 320.0).abs() < 1e-9 && (h - 192.0).abs() < 1e-9, "{w}x{h}");
    }

    /// The slot the last overlay told the thumbnail to fly to.
    fn flight(out: &[PlacementIntent]) -> Option<Option<Rect>> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.iter().find_map(|h| match h {
                OverlayHint::DragFlight { to, .. } => Some(*to),
                _ => None,
            })),
            _ => None,
        })
    }

    #[test]
    fn a_drop_into_the_strip_keeps_the_window_hidden_in_its_slot_until_the_flight_settles() {
        use niriwin::model::events::DragEndCause;
        for cause in [DragEndCause::MoveSizeEnd, DragEndCause::ButtonUp, DragEndCause::Timeout] {
            let mut b = Bench::with(3);
            dragging(&mut b, 2);
            observed(&mut b, 40.0);
            let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause, drop_point: (500.0, 400.0), at_ms: 3_000 });
            assert_eq!((thumb(&out), opacity(&out)), (Some(None), vec![]), "{cause:?}: still hidden {out:?}");
            let slot = b.rect(2).expect("placed in its slot");
            assert_eq!(flight(&out), Some(Some(slot)), "{cause:?}: flies to the slot {out:?}");
            let done = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_300 });
            assert_eq!((opacity(&done), flight(&done)), (vec![false], Some(None)), "{cause:?}: {done:?}");
            let again = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_301 });
            assert!(opacity(&again).is_empty(), "a second report changes nothing: {again:?}");
        }
    }

    /// Ticket 06: no empty ring of the old size flashes while the picture flies; it returns on landing.
    #[test]
    fn the_carried_window_has_no_ring_from_the_lift_until_the_flight_settles() {
        use niriwin::model::events::DragEndCause;
        let ring = |out: &[PlacementIntent]| {
            out.iter().rev().find_map(|i| match i {
                PlacementIntent::Overlay { hints, .. } => Some(hints.iter().any(|h| matches!(h, OverlayHint::FocusRing { id, .. } if *id == WindowId(2)))),
                _ => None,
            })
        };
        let mut b = Bench::with(3);
        b.layout.configure(&niriwin::model::config::Config::parse("[appearance]\nring = 3\n"), &[]);
        b.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 1_500 });
        dragging(&mut b, 2);
        let mut said = None;
        let out = observed(&mut b, 40.0);
        said = ring(&out).or(said);
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (500.0, 400.0), at_ms: 3_000 });
        said = ring(&out).or(said);
        assert_eq!(said, Some(false), "no ring while it flies: {out:?}");
        let done = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_300 });
        assert_eq!(ring(&done), Some(true), "the ring returns on landing: {done:?}");
    }

    #[test]
    fn a_slot_that_changes_after_the_drop_republishes_the_flight_with_the_new_slot() {
        use niriwin::model::events::DragEndCause;
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        observed(&mut b, 40.0);
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (500.0, 400.0), at_ms: 3_000 });
        let first = flight(&out).flatten().expect("flies");
        let out = b.feed(DomainEvent::WindowVanished { id: WindowId(1), at_ms: 3_002 });
        let slot = b.rect(2).expect("still placed");
        assert_ne!(slot, first, "the test must move the slot");
        assert_eq!(flight(&out), Some(Some(slot)), "{out:?}");
    }

    #[test]
    fn a_flight_still_pending_is_settled_by_the_next_lift_or_the_next_drag_end() {
        use niriwin::model::events::DragEndCause;
        let end = |id, at_ms| DomainEvent::DragEnded { id: WindowId(id), cause: DragEndCause::ButtonUp, drop_point: (500.0, 400.0), at_ms };
        let drop = |b: &mut Bench| {
            dragging(b, 2);
            observed(b, 40.0);
            b.feed(end(2, 3_000));
        };
        let mut b = Bench::with(3);
        drop(&mut b);
        let out = b.feed(DomainEvent::DragStarted { id: WindowId(3), at_ms: 3_100 });
        assert_eq!(opacity(&out), vec![false], "a new lift shows the first window: {out:?}");
        assert!(opacity(&b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_300 })).is_empty());
        let mut b = Bench::with(3);
        drop(&mut b);
        let out = b.feed(end(3, 3_100));
        assert_eq!(opacity(&out), vec![false], "another drag end shows it: {out:?}");
    }

    /// Owner's review 2026-11-15: a flip to the floating layer keeps the window hidden and shows
    /// the thumbnail at the size it will float at; the drop brings the window to life right there.
    #[test]
    fn a_flip_to_the_floating_layer_shows_the_thumbnail_at_its_floating_size_and_the_drop_lands_there() {
        use niriwin::model::events::{DragEndCause, MouseButton, PointerInput};
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        carried_with_cursor(&mut b, (0.5, 0.25));
        let out = b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
        assert!(opacity(&out).is_empty(), "still a picture: the window stays hidden {out:?}");
        // Not resizable, so its floating size is the one it was born at: 300 x 300.
        let (w, h, grip, alpha) = thumb(&out).flatten().expect("a thumbnail at the floating size");
        assert_eq!((w, h, grip, alpha), (300.0, 300.0, (0.5, 0.25), 1.0), "{out:?}");
        assert_eq!(thumb_target(&out), Some((true, false)), "aimed at the floating layer, not sticky: {out:?}");
        let drop = (950.0, 225.0);
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: drop, at_ms: 3_000 });
        assert_eq!(b.rect(2), Some(Rect::new(800.0, 150.0, 300.0, 300.0)), "where the thumbnail was: {out:?}");
        let placed = out.iter().position(|i| matches!(i, PlacementIntent::Batch(x) if x.entries().iter().any(|e| e.id == WindowId(2))));
        assert!(placed.is_some() && opacity(&out).is_empty(), "placed, still hidden for the move loop's end: {out:?}");
        assert_eq!(thumb(&out), Some(None), "the picture goes: {out:?}");
        let end = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: drop, at_ms: 3_050 });
        assert_eq!(opacity(&end), [false], "shown once the move loop is over: {end:?}");
    }

    /// A strip window a rule makes sticky, flipped to the floating layer: the thumbnail says sticky.
    #[test]
    fn a_sticky_strip_window_flipped_to_the_floating_layer_has_a_sticky_floating_thumbnail() {
        use niriwin::model::events::{MouseButton, PointerInput};
        let mut b = Bench::with(0);
        b.layout.configure(&niriwin::model::config::Config::parse("[[window-rule]]\nfloating = false\nsticky = true\nmatch = { class-equals = \"X\" }\n"), &[]);
        let mut sticky = attrs(2);
        sticky.identity.class = Some("X".into());
        let frame = |i: u64| Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0);
        for i in [1, 3] {
            b.feed(DomainEvent::WindowObserved { attrs: attrs(i), frame: frame(i), minimized: false, monitor: MON, at_ms: i });
        }
        b.feed(DomainEvent::WindowObserved { attrs: sticky.clone(), frame: frame(2), minimized: false, monitor: MON, at_ms: 2 });
        b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 100 });
        dragging(&mut b, 2);
        let lifted = Rect::new(700.0, 150.0, 500.0, 300.0);
        pointer_at(&mut b, 900.0, 225.0);
        b.feed(DomainEvent::WindowObserved { attrs: sticky, frame: lifted, minimized: false, monitor: MON, at_ms: 2_001 });
        let out = b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
        assert_eq!(thumb_target(&out), Some((true, true)), "floating and sticky: {out:?}");
    }

    #[test]
    fn a_drop_on_the_floating_layer_says_normal_at_the_move_loops_end_and_flies_nothing() {
        use niriwin::model::events::{DragEndCause, MouseButton, PointerInput};
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        observed(&mut b, 40.0);
        b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (700.0, 400.0), at_ms: 3_000 });
        assert_eq!((opacity(&out), flight(&out).flatten()), (vec![], None), "{out:?}");
        let end = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (700.0, 400.0), at_ms: 3_050 });
        assert_eq!((opacity(&end), flight(&end).flatten()), (vec![false], None), "{end:?}");
        // A move loop whose end was MOVESIZEEND first shows at once.
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        observed(&mut b, 40.0);
        b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (700.0, 400.0), at_ms: 3_000 });
        assert_eq!(opacity(&out), [false], "{out:?}");
    }

    #[test]
    fn a_window_that_dies_in_flight_leaves_no_thumbnail_and_forgets_its_dimming() {
        use niriwin::model::events::DragEndCause;
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        observed(&mut b, 40.0);
        b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (500.0, 400.0), at_ms: 3_000 });
        let out = b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 3_100 });
        assert_eq!((thumb(&out), flight(&out), opacity(&out)), (Some(None), Some(None), vec![false]), "{out:?}");
        let late = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_300 });
        assert!(opacity(&late).is_empty(), "nothing is said to the dead window afterwards: {late:?}");
    }

    #[test]
    fn a_window_that_dies_lifted_takes_its_thumbnail_and_is_not_written_to() {
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        observed(&mut b, 40.0);
        let out = b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 3_000 });
        assert_eq!(thumb(&out), Some(None), "{out:?}");
    }

    #[test]
    fn the_lift_asks_for_75_percent_once_and_not_below_the_threshold() {
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        let under = b.feed(DomainEvent::WindowObserved {
            attrs: attrs(2), frame: Rect::new(35.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_001,
        });
        assert!(opacity(&under).is_empty(), "{under:?}");
        let lift = b.feed(DomainEvent::WindowObserved {
            attrs: attrs(2), frame: Rect::new(37.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_002,
        });
        assert_eq!(opacity(&lift), [true]);
        let again = b.feed(DomainEvent::WindowObserved {
            attrs: attrs(2), frame: Rect::new(60.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_003,
        });
        assert!(opacity(&again).is_empty(), "{again:?}");
    }

    #[test]
    fn every_drop_of_a_lifted_window_says_normal_and_a_window_gone_says_nothing() {
        use niriwin::model::events::DragEndCause;
        for cause in [DragEndCause::MoveSizeEnd, DragEndCause::Timeout, DragEndCause::WindowGone] {
            let mut b = Bench::with(3);
            dragging(&mut b, 2);
            carried(&mut b, 2, 40.0);
            let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause, drop_point: (500.0, 400.0), at_ms: 3_000 });
            let mut said = opacity(&out);
            // A drop into the strip says normal when the flight has settled, not before.
            said.extend(opacity(&b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_300 })));
            let want: &[bool] = if cause == DragEndCause::WindowGone { &[] } else { &[false] };
            assert_eq!(said, want, "{cause:?}");
        }
    }

    #[test]
    fn a_window_that_dies_lifted_is_told_to_forget_its_dimming() {
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        carried(&mut b, 2, 40.0);
        let out = b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 3_000 });
        assert_eq!(opacity(&out), [false], "{out:?}");
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        carried(&mut b, 2, 5.0);
        let out = b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 3_000 });
        assert!(opacity(&out).is_empty(), "never dimmed: {out:?}");
    }

    #[test]
    fn a_drag_that_never_lifted_says_nothing_on_the_drop() {
        use niriwin::model::events::DragEndCause;
        let mut b = Bench::with(3);
        dragging(&mut b, 2);
        carried(&mut b, 2, 5.0);
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (100.0, 400.0), at_ms: 3_000 });
        assert!(opacity(&out).is_empty(), "{out:?}");
    }

    #[test]
    fn a_lifted_window_leaves_a_shared_column_standing_narrowed_to_the_others() {
        let mut b = Bench::with(3);
        b.one_column_of_three();
        let before = b.rect(1).expect("on screen").h;
        dragging(&mut b, 3);
        carried(&mut b, 3, 20.0);
        let after = b.rect(1).expect("on screen").h;
        assert!(after > before, "the column kept its others and gave them the band: {before} -> {after}");
    }
}

// The join rule over a column's tile spans (shared by overview and the desktop drag frame).
mod join_rule {
    use niriwin::model::overview::{join_edges, join_slot};

    // Two tiles, 0..100 and 110..200: edges at 0, 105, 200.
    const SPANS: [(f64, f64); 2] = [(0.0, 100.0), (110.0, 200.0)];

    #[test]
    fn nearest_edge_wins() {
        assert_eq!(join_slot(&SPANS, (0.0, 200.0), -50.0), 0);
        assert_eq!(join_slot(&SPANS, (0.0, 200.0), 30.0), 0);
        assert_eq!(join_slot(&SPANS, (0.0, 200.0), 90.0), 1);
        assert_eq!(join_slot(&SPANS, (0.0, 200.0), 150.0), 1);
        assert_eq!(join_slot(&SPANS, (0.0, 200.0), 180.0), 2);
    }

    #[test]
    fn edges_are_top_gap_middles_bottom() {
        assert_eq!(join_edges(&SPANS, (0.0, 200.0)), vec![(0.0, true), (105.0, false), (200.0, true)]);
    }

    #[test]
    fn empty_column_uses_its_own_span() {
        assert_eq!(join_edges(&[], (10.0, 50.0)), vec![(10.0, true), (50.0, true)]);
        assert_eq!(join_slot(&[], (10.0, 50.0), 20.0), 0);
        assert_eq!(join_slot(&[], (10.0, 50.0), 40.0), 1);
    }

    #[test]
    fn a_tie_goes_to_the_lower_slot() {
        assert_eq!(join_slot(&SPANS, (0.0, 200.0), 52.5), 1);
        assert_eq!(join_slot(&[], (0.0, 100.0), 50.0), 1);
    }
}

mod drag_frame_lift_ends {
    use super::*;
    use niriwin::model::attrs::WS_MAXIMIZE;
    use niriwin::model::events::{DragEndCause, PointerInput};

    fn observe(b: &mut Bench, id: u64, style: u32, monitor: MonitorId, x: f64, at_ms: u64) {
        let mut a = attrs(id);
        a.style |= style;
        b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(x, 100.0, 300.0, 300.0), minimized: false, monitor, at_ms });
    }

    fn drop_at(b: &mut Bench, id: u64, cause: DragEndCause, x: f64) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::DragEnded { id: WindowId(id), cause, drop_point: (x, 400.0), at_ms: 3_000 })
    }

    #[test]
    fn the_timeout_latch_drops_a_lifted_window_at_the_seam() {
        let mut b = Bench::with(3);
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        observe(&mut b, 2, 0, MON, 1_100.0, 2_001);
        drop_at(&mut b, 2, DragEndCause::Timeout, 1_190.0);
        assert_eq!((b.rect(3).map(|r| r.x), b.rect(1).map(|r| r.x), b.rect(2).map(|r| r.x)), (Some(THIRD), Some(0.0), Some(2.0 * THIRD)));
    }

    #[test]
    fn a_drop_over_another_monitor_lands_in_that_monitors_strip() {
        let mut b = Bench::with(3);
        b.feed(DomainEvent::Topology {
            monitors: vec![
                MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None },
                MonitorDesc {
                    id: MonitorId(2),
                    bounds: Rect::new(1200.0, 0.0, 1200.0, 940.0),
                    work_area: Rect::new(1200.0, 0.0, 1200.0, 900.0),
                    scale: 1.0,
                    primary: false,
                    key: None,
                },
            ],
            desktop: Rect::new(0.0, 0.0, 2400.0, 940.0),
            at_ms: 1_500,
        });
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        observe(&mut b, 2, 0, MonitorId(2), 1_500.0, 2_001);
        drop_at(&mut b, 2, DragEndCause::MoveSizeEnd, 1_500.0);
        let r = b.rect(2).expect("placed");
        assert!(r.x >= 1_200.0, "{r:?}");
    }

    #[test]
    fn edge_scroll_still_carries_the_strip_with_a_window_lifted() {
        let mut b = Bench::with(5);
        b.feed(DomainEvent::DragStarted { id: WindowId(1), at_ms: 100 });
        observe(&mut b, 1, 0, MON, 40.0, 101);
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 1199.9, y: 400.0 }, at_ms: 102 });
        b.feed(DomainEvent::PanTick { at_ms: 103 });
        let out = b.feed(DomainEvent::PanTick { at_ms: 300 });
        assert!(out.iter().any(|i| matches!(i, PlacementIntent::Batch(_))), "scrolled");
    }

    #[test]
    fn a_maximized_window_that_never_lifted_is_left_maximized_on_the_drop() {
        let mut b = Bench::with(3);
        observe(&mut b, 2, WS_MAXIMIZE, MON, 20.0, 1_500);
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        observe(&mut b, 2, WS_MAXIMIZE, MON, 25.0, 2_001);
        let out = drop_at(&mut b, 2, DragEndCause::MoveSizeEnd, 25.0);
        assert!(!out.iter().any(|i| matches!(i, PlacementIntent::PlacementRestore { .. })), "{out:?}");
    }

    #[test]
    fn a_maximized_window_is_restored_when_a_lifted_one_drops() {
        let mut b = Bench::with(3);
        observe(&mut b, 2, WS_MAXIMIZE, MON, 20.0, 1_500);
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        observe(&mut b, 2, WS_MAXIMIZE, MON, 60.0, 2_001);
        let out = drop_at(&mut b, 2, DragEndCause::MoveSizeEnd, 60.0);
        assert!(out.iter().any(|i| matches!(i, PlacementIntent::PlacementRestore { id, .. } if *id == WindowId(2))), "{out:?}");
    }
}

// Ticket niri-drag/05: the right button flips a drag frame's target between strip and floating layer.
mod drag_frame_flip {
    use super::*;
    use niriwin::model::events::{DragEndCause, MouseButton, PointerInput};
    use niriwin::model::intents::OverlayHint;

    fn observe(b: &mut Bench, dx: f64, at_ms: u64) -> Vec<PlacementIntent> {
        let mut a = attrs(2);
        a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX; // resizable: it has a floating size to take
        b.feed(DomainEvent::WindowObserved {
            attrs: a, frame: Rect::new(20.0 + dx, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms,
        })
    }

    pub(super) fn rmb(b: &mut Bench, down: bool) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down }, at_ms: 2_500 })
    }

    // One-scene stage 2, ticket 08: a middle press aims the carry at sticky; the drop pins, once.
    #[test]
    fn a_middle_press_aims_the_carry_at_sticky_and_the_drop_requests_one_pin() {
        let mut b = Bench::with(3);
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        observe(&mut b, 40.0, 2_001);
        let out = b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Middle, down: true }, at_ms: 2_500 });
        let sticky = out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h { OverlayHint::DragThumbnail { sticky, .. } => Some(*sticky), _ => None }),
            _ => None,
        });
        assert_eq!(sticky, Some(true), "the thumbnail wears the sticky ring");
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (700.0, 400.0), at_ms: 3_000 });
        let pins: Vec<_> = out.iter().filter_map(|i| match i { PlacementIntent::PinWindow { pinned, .. } => Some(*pinned), _ => None }).collect();
        assert_eq!(pins, [true], "{out:?}");
    }

    /// `true` is *hidden* (a lift aimed at the strip), `false` *normal*.
    pub(super) fn opacity(out: &[PlacementIntent]) -> Vec<bool> {
        out.iter().filter_map(|i| match i {
            PlacementIntent::DragOpacity { level, .. } => Some(*level == niriwin::model::intents::DragLevel::Hidden),
            _ => None,
        }).collect()
    }

    /// `Some(true)` the last overlay shows the insertion seam, `Some(false)` it shows none, `None` no overlay was said.
    pub(super) fn seam(out: &[PlacementIntent]) -> Option<bool> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.iter().any(|h| matches!(h, OverlayHint::InsertionSeam { .. }))),
            _ => None,
        })
    }

    /// `Some(true)` the last overlay carries the drag thumbnail, `Some(false)` it carries none, `None` no overlay was said.
    pub(super) fn thumbnail(out: &[PlacementIntent]) -> Option<bool> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.iter().any(|h| matches!(h, OverlayHint::DragThumbnail { .. }))),
            _ => None,
        })
    }

    fn lifted() -> Bench {
        let mut b = Bench::with(3);
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        let out = observe(&mut b, 40.0, 2_001);
        assert_eq!((opacity(&out), seam(&out)), (vec![true], Some(true)), "{out:?}");
        b
    }

    #[test]
    fn each_press_flips_the_hint_the_window_stays_hidden_and_the_up_changes_nothing() {
        let mut b = lifted();
        let out = rmb(&mut b, true);
        assert_eq!((opacity(&out), seam(&out)), (vec![], Some(false)), "floating: still hidden, no hint: {out:?}");
        let up = rmb(&mut b, false);
        assert!(opacity(&up).is_empty() && seam(&up).is_none(), "{up:?}");
        let out = rmb(&mut b, true);
        assert_eq!((opacity(&out), seam(&out)), (vec![], Some(true)), "back: still hidden, hint: {out:?}");
        let out = observe(&mut b, 60.0, 2_600);
        assert_ne!(seam(&out), Some(false), "the next frame keeps the hint: {out:?}");
        rmb(&mut b, true);
        let out = observe(&mut b, 80.0, 2_700);
        assert_ne!(seam(&out), Some(true), "aimed at the floating layer the next frame draws no hint: {out:?}");
    }

    #[test]
    fn a_flip_either_way_keeps_a_thumbnail_and_the_window_hidden() {
        let mut b = lifted();
        let out = rmb(&mut b, true);
        assert_eq!((thumbnail(&out), opacity(&out)), (Some(true), vec![]), "floating: its floating-size thumbnail: {out:?}");
        let out = observe(&mut b, 60.0, 2_600);
        assert_ne!(thumbnail(&out), Some(false), "the next frame keeps it: {out:?}");
        let out = rmb(&mut b, true);
        assert_eq!((thumbnail(&out), opacity(&out)), (Some(true), vec![]), "strip: its strip thumbnail: {out:?}");
    }

    #[test]
    fn a_flip_before_the_threshold_is_kept_and_the_lift_starts_with_it() {
        let mut b = Bench::with(3);
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        let out = rmb(&mut b, true);
        assert!(opacity(&out).is_empty(), "nothing is lifted yet: {out:?}");
        observe(&mut b, 5.0, 2_001);
        let out = observe(&mut b, 40.0, 2_002);
        assert!(opacity(&out) == [true] && seam(&out) != Some(true), "lifts hidden (a floating-size picture), no hint: {out:?}");
    }

    #[test]
    fn a_drop_aimed_at_the_floating_layer_floats_at_the_drop_with_the_floating_size() {
        let mut b = lifted();
        rmb(&mut b, true);
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (700.0, 400.0), at_ms: 3_000 });
        assert!(opacity(&out).is_empty(), "hidden until the move loop's end: {out:?}");
        let r = b.rect(2).expect("a float is placed");
        // No pointer was ever reported, so the grip is the corner: the window lands at the drop point.
        assert_eq!((r.x, r.y), (700.0, 400.0), "where its thumbnail was: {out:?}");
        assert!(r.w > 300.0 && r.w != THIRD, "the remembered floating size, not its column's: {r:?}");
        assert_eq!((b.rect(1).map(|r| r.x), b.rect(3).map(|r| r.x)), (Some(0.0), Some(THIRD)), "the strip closed over the gap");
    }

    /// The hook hears the button come up before the OS move loop ends, and the loop's last
    /// write puts the column size back: `MOVESIZEEND` sends the floating size again.
    #[test]
    fn the_floating_size_is_sent_again_when_the_move_loop_ends_after_the_button_up() {
        let mut b = lifted();
        rmb(&mut b, true);
        b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (700.0, 400.0), at_ms: 3_000 });
        let float = b.rect(2).expect("a float is placed");
        observe(&mut b, 40.0, 3_001); // the move loop's own last frame: back at 300 x 300
        let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (700.0, 400.0), at_ms: 3_002 });
        let sent = out.iter().any(|i| matches!(i, PlacementIntent::Batch(batch)
            if batch.entries().iter().any(|e| e.id == WindowId(2) && e.target == niriwin::model::intents::Target::MoveAndSize(float))));
        assert!(sent, "the floating size is written again over the move loop's last write: {out:?}");
    }

    #[test]
    fn a_drop_flipped_back_to_the_strip_lands_on_the_strip() {
        let mut b = lifted();
        rmb(&mut b, true);
        rmb(&mut b, true);
        b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (1_190.0, 400.0), at_ms: 3_000 });
        assert_eq!(b.rect(2).map(|r| r.w), Some(THIRD));
    }

    #[test]
    fn a_border_resize_drops_as_it_always_did_whatever_the_right_button_did() {
        let run = |flip: bool| {
            let mut b = Bench::with(3);
            b.layout.configure(&niriwin::model::config::Config::parse("[experimental]\nnative-resize = true\n"), &[]);
            b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
            if flip {
                rmb(&mut b, true);
            }
            // The right edge pulled out: same origin, wider than the column asked.
            let frame = Rect::new(400.0, 0.0, 500.0, 900.0);
            let mut a = attrs(2);
            a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX;
            let seen = b.feed(DomainEvent::WindowObserved { attrs: a, frame, minimized: false, monitor: MON, at_ms: 2_001 });
            let drop = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (700.0, 400.0), at_ms: 3_000 });
            assert!(opacity(&seen).is_empty() && opacity(&drop).is_empty(), "no lift, no opacity: {seen:?} {drop:?}");
            let thumbnail = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::Overlay { hints, .. } if hints.iter().any(|h| matches!(h, OverlayHint::DragThumbnail { .. }))));
            assert!(!thumbnail(&seen), "a border resize gets no thumbnail: {seen:?}");
            (b.rect(1), b.rect(2), b.rect(3))
        };
        assert_eq!(run(true), run(false));
        assert_eq!(run(true).1.map(|r| r.w), Some(500.0), "the column took the border's width");
    }

    #[test]
    fn a_right_press_in_a_frame_with_no_lift_never_starts_a_resize() {
        let mut b = Bench::with(3);
        let before = b.rect(2);
        b.feed(DomainEvent::DragStarted { id: WindowId(99), at_ms: 2_000 });
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 600.0, y: 450.0 }, at_ms: 2_100 });
        let down = rmb(&mut b, true);
        let moved = b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 700.0, y: 450.0 }, at_ms: 2_200 });
        assert!(opacity(&down).is_empty() && opacity(&moved).is_empty(), "{down:?} {moved:?}");
        assert_eq!(b.rect(2), before, "nothing was resized");
    }

    #[test]
    fn a_right_press_with_no_frame_open_does_nothing() {
        let mut b = Bench::with(3);
        let out = rmb(&mut b, true);
        assert!(opacity(&out).is_empty() && seam(&out).is_none(), "{out:?}");
    }
}

// Ticket niri-drag/03: the lifted window's hint is a new-column seam or a join bar, and the drop
// lands where the hint stood.
mod drag_frame_join {
    use super::*;
    use niriwin::model::events::{DragEndCause, PointerInput};
    use niriwin::model::intents::OverlayHint;

    /// Windows 1-3 in one column (alone, at its third), window 4 beside it, carried off and
    /// aimed at `(x, y)`; the hints the aim published.
    fn aimed(x: f64, y: f64) -> (Bench, Vec<OverlayHint>) {
        let mut b = Bench::with(4);
        b.one_column_of_three();
        b.feed(DomainEvent::DragStarted { id: WindowId(4), at_ms: 2_000 });
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x, y }, at_ms: 2_001 });
        let out = b.feed(DomainEvent::WindowObserved {
            attrs: attrs(4),
            frame: Rect::new(40.0 + 20.0, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON,
            at_ms: 2_002,
        });
        let hints = out
            .iter()
            .rev()
            .find_map(|i| match i {
                PlacementIntent::Overlay { hints, .. } => Some(hints.clone()),
                _ => None,
            })
            .unwrap_or_default();
        (b, hints)
    }

    fn drop_at(b: &mut Bench, x: f64, y: f64) {
        b.feed(DomainEvent::DragEnded { id: WindowId(4), cause: DragEndCause::MoveSizeEnd, drop_point: (x, y), at_ms: 3_000 });
    }

    fn order(b: &Bench) -> Vec<u64> {
        let mut v: Vec<(u64, Rect)> = b.on_screen().into_iter().filter(|(_, r)| r.x < 1200.0).collect();
        v.sort_by(|a, c| a.1.y.total_cmp(&c.1.y));
        v.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn over_the_middle_of_a_column_the_hint_is_the_tile_the_drop_takes() {
        for y in [10.0, 310.0, 590.0, 890.0] {
            let (mut b, hints) = aimed(200.0, y);
            let tiles: Vec<Rect> = hints.iter().filter_map(|h| if let OverlayHint::JoinBar { rect } = h { Some(*rect) } else { None }).collect();
            assert_eq!(tiles.len(), 1, "one join hint at y={y}: {hints:?}");
            assert!(!hints.iter().any(|h| matches!(h, OverlayHint::InsertionSeam { .. })), "{hints:?}");
            drop_at(&mut b, 200.0, y);
            assert_eq!(Some(tiles[0]), b.rect(4), "the window lands where the hint stood, y={y}");
        }
    }

    #[test]
    fn over_a_column_edge_the_hint_is_a_narrow_bar_where_the_drop_opens_a_column() {
        let (mut b, hints) = aimed(50.0, 450.0);
        assert!(!hints.iter().any(|h| matches!(h, OverlayHint::JoinBar { .. })), "{hints:?}");
        let seams: Vec<Rect> = hints.iter().filter_map(|h| if let OverlayHint::InsertionSeam { rect } = h { Some(*rect) } else { None }).collect();
        assert_eq!(seams.len(), 1, "{hints:?}");
        assert_eq!(seams[0].w, 8.0, "a bar on the seam, not the neighbour filled: {hints:?}");
        drop_at(&mut b, 50.0, 450.0);
        assert_eq!(b.rect(4).map(|r| r.x), Some(seams[0].x), "the window lands at the bar");
    }

    #[test]
    fn the_drop_joins_the_slot_the_bar_showed_at_top_middle_and_bottom() {
        for (y, want) in [(10.0, [4, 1, 2, 3]), (310.0, [1, 4, 2, 3]), (590.0, [1, 2, 4, 3]), (890.0, [1, 2, 3, 4])] {
            let (mut b, _) = aimed(200.0, y);
            drop_at(&mut b, 200.0, y);
            assert_eq!(order(&b), want, "drop at y={y}");
        }
    }

    #[test]
    fn a_drop_over_a_seam_still_opens_a_new_column() {
        let (mut b, _) = aimed(50.0, 450.0);
        drop_at(&mut b, 50.0, 450.0);
        assert!(b.rect(4).is_some_and(|r| r.h == VH), "a column of its own: {:?}", b.rect(4));
    }

    /// Hints after the pointer moves on to `(x, y)` within the same drag.
    fn move_to(b: &mut Bench, x: f64, y: f64) -> Option<Vec<OverlayHint>> {
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x, y }, at_ms: 2_010 });
        let out = b.feed(DomainEvent::WindowObserved {
            attrs: attrs(4),
            frame: Rect::new(60.0, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON,
            at_ms: 2_011,
        });
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.clone()),
            _ => None,
        })
    }

    fn joins(h: &[OverlayHint]) -> bool {
        h.iter().any(|h| matches!(h, OverlayHint::JoinBar { .. }))
    }

    /// Whether the hint is a join after a move: no new overlay means the hint did not change.
    fn joins_after(b: &mut Bench, x: f64, y: f64, before: bool) -> bool {
        move_to(b, x, y).map_or(before, |h| joins(&h))
    }

    // Ticket drag-feedback/03: the place under the pointer is held until the pointer leaves
    // its zone by 20 px.
    #[test]
    fn a_held_join_survives_twenty_px_past_the_border_and_gives_way_beyond() {
        let col = aimed(200.0, 450.0).0.rect(1).expect("column");
        let (left, right) = (col.x + col.w / 3.0, col.x + col.w * 2.0 / 3.0);
        for (inside, edge, sign) in [(left + 10.0, left, -1.0), (right - 10.0, right, 1.0)] {
            let (mut b, hints) = aimed(inside, 450.0);
            assert!(joins(&hints), "joined at {inside}: {hints:?}");
            assert!(joins_after(&mut b, edge + sign * 15.0, 450.0, true), "held 15 px past {edge}");
            assert!(!joins_after(&mut b, edge + sign * 25.0, 450.0, true), "gives way 25 px past {edge}");
        }
    }

    #[test]
    fn a_held_seam_survives_twenty_px_into_the_join_zone_and_gives_way_beyond() {
        let col = aimed(200.0, 450.0).0.rect(1).expect("column");
        let (left, right) = (col.x + col.w / 3.0, col.x + col.w * 2.0 / 3.0);
        for (outside, edge, sign) in [(left - 10.0, left, 1.0), (right + 10.0, right, -1.0)] {
            let (mut b, hints) = aimed(outside, 450.0);
            assert!(!joins(&hints), "seam at {outside}: {hints:?}");
            assert!(!joins_after(&mut b, edge + sign * 15.0, 450.0, false), "held 15 px past {edge}");
            assert!(joins_after(&mut b, edge + sign * 25.0, 450.0, false), "gives way 25 px past {edge}");
        }
    }

    /// The bar of the tile slot the pointer's `y` names, as a rect (the hint after a fresh aim at x = 200).
    fn bar_at(y: f64) -> Rect {
        let hints = aimed(200.0, y).1;
        hints.iter().find_map(|h| if let OverlayHint::JoinBar { rect } = h { Some(*rect) } else { None }).expect("a join bar")
    }

    // Spec finding: the tile slot is held like the column, 20 px past the border between two edges.
    #[test]
    fn a_held_tile_slot_survives_twenty_px_past_the_border_and_gives_way_beyond() {
        let (a, c) = (bar_at(310.0), bar_at(590.0));
        let (ya, yc) = (a.y + a.h / 2.0, c.y + c.h / 2.0);
        let border = (ya + yc) / 2.0;
        let (mut b, hints) = aimed(200.0, ya);
        assert_eq!(hints.iter().find_map(|h| if let OverlayHint::JoinBar { rect } = h { Some(*rect) } else { None }), Some(a));
        assert!(move_to(&mut b, 200.0, border + 15.0).is_none(), "held 15 px past the border");
        let hints = move_to(&mut b, 200.0, border + 25.0).expect("gives way 25 px past it");
        assert!(hints.iter().any(|h| matches!(h, OverlayHint::JoinBar { rect } if *rect == c)), "{hints:?}");
    }

    // Spec finding: a new column is as wide as the drop will make it, floor included; its hint
    // next to a column is the bar at that column's edge (owner, 2026-11-28).
    #[test]
    fn the_new_column_a_window_with_a_floor_opens_is_the_floor_wide_and_its_hint_a_bar() {
        let mut b = Bench::with(4);
        b.one_column_of_three();
        let r4 = b.rect(4).expect("placed");
        // The window would not go narrower than 700: reality's fact, recorded as the episode closes.
        b.feed(DomainEvent::WindowMoved { id: WindowId(4), frame: Rect::new(r4.x, r4.y, 700.0, r4.h), at_ms: 1_900 });
        b.feed(DomainEvent::DragStarted { id: WindowId(4), at_ms: 2_000 });
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 50.0, y: 450.0 }, at_ms: 2_001 });
        let out = b.feed(DomainEvent::WindowObserved { attrs: attrs(4), frame: Rect::new(60.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_002 });
        let hint = out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| if let OverlayHint::InsertionSeam { rect } = h { Some(*rect) } else { None }),
            _ => None,
        });
        drop_at(&mut b, 50.0, 450.0);
        // The column is as wide as the window's floor, and the next one starts where it ends.
        let hint = hint.expect("a new-column hint");
        assert_eq!((hint.x, hint.w), (0.0, 8.0), "the hint is the bar: {hint:?}");
        assert_eq!(b.rect(1).map(|r| r.x), Some(700.0), "the column is the floor wide: the next one starts at 700");
    }

    #[test]
    fn a_drop_inside_the_margin_lands_at_the_held_place_and_fills_the_hint() {
        let col = aimed(200.0, 450.0).0.rect(1).expect("column");
        let left = col.x + col.w / 3.0;
        let (mut b, aimed_hints) = aimed(left + 10.0, 450.0);
        // Held: no new hint is published, so the tile is the one shown at the first aim.
        assert!(move_to(&mut b, left - 10.0, 450.0).is_none());
        let hints = aimed_hints.clone();
        let tiles: Vec<Rect> = hints.iter().filter_map(|h| if let OverlayHint::JoinBar { rect } = h { Some(*rect) } else { None }).collect();
        assert_eq!(tiles.len(), 1, "{hints:?}");
        drop_at(&mut b, left - 10.0, 450.0);
        assert_eq!(Some(tiles[0]), b.rect(4), "the drop joins where the hint stood");
    }
}

// Ticket niri-drag/06: a float carried in a drag frame stays a float until the right button
// aims it at the strip; then it drops in through the same insertion a lifted window uses.
mod drag_float_into_strip {
    use super::drag_frame_flip::{opacity, rmb, seam, thumbnail};
    use super::*;
    use niriwin::model::events::DragEndCause;

    fn observe(b: &mut Bench, ex_style: u32, dx: f64, at_ms: u64) -> Vec<PlacementIntent> {
        let mut a = attrs(2);
        a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX;
        a.ex_style = ex_style;
        b.feed(DomainEvent::WindowObserved {
            attrs: a, frame: Rect::new(20.0 + dx, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms,
        })
    }

    fn end(b: &mut Bench, at: (f64, f64)) -> Vec<PlacementIntent> {
        b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: at, at_ms: 5_000 })
    }

    /// Window 2 floated (sticky when `ex_style` pins it) and a drag frame open on it.
    fn carried(ex_style: u32) -> Bench {
        let mut b = Bench::with(0);
        for i in [1, 2, 3] {
            let mut a = attrs(i);
            a.ex_style = if i == 2 { ex_style } else { 0 }; // a pinned window is born on the layer
            b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(i as f64 * 10.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: i });
        }
        if ex_style == 0 {
            b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
            rmb(&mut b, true);
            observe(&mut b, 0, 40.0, 2_001);
            end(&mut b, (700.0, 400.0));
        }
        assert!(b.rect(2).is_none_or(|r| r.w != THIRD), "ex={ex_style}: a float: {:?}", b.rect(2));
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 6_000 });
        b
    }

    fn cases() -> [u32; 2] {
        [0, niriwin::model::attrs::WS_EX_TOPMOST]
    }

    #[test]
    fn a_float_border_resize_is_never_lifted_hinted_flipped_or_dimmed() {
        let mut b = carried(0);
        // The right edge pulled out: the size left the one the drag was taken with.
        let mut a = attrs(2);
        a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX;
        let seen = b.feed(DomainEvent::WindowObserved { attrs: a, frame: Rect::new(20.0, 100.0, 500.0, 300.0), minimized: false, monitor: MON, at_ms: 6_001 });
        let flip = rmb(&mut b, true);
        assert!(opacity(&seen).is_empty() && opacity(&flip).is_empty(), "{seen:?} {flip:?}");
        assert_ne!(seam(&flip), Some(true), "{flip:?}");
        let out = end(&mut b, (1_190.0, 400.0));
        assert!(opacity(&out).is_empty(), "{out:?}");
        assert!(b.rect(2).is_none_or(|r| r.w != THIRD), "still a float: {:?}", b.rect(2));
    }

    #[test]
    fn an_unflipped_float_changes_nothing_and_lands_where_dropped() {
        for ex in cases() {
            let mut b = carried(ex);
            let out = observe(&mut b, ex, 300.0, 6_001);
            assert!(opacity(&out).is_empty() && seam(&out) != Some(true), "ex={ex}: {out:?}");
            let out = end(&mut b, (900.0, 400.0));
            assert!(opacity(&out).is_empty(), "ex={ex}: {out:?}");
            assert!(b.rect(2).is_none_or(|r| r.w != THIRD), "ex={ex}: still a float: {:?}", b.rect(2));
        }
    }

    #[test]
    fn an_unflipped_float_gets_no_thumbnail_and_a_flipped_one_gets_it() {
        for ex in cases() {
            let mut b = carried(ex);
            let out = observe(&mut b, ex, 300.0, 6_001);
            assert_ne!(thumbnail(&out), Some(true), "ex={ex}: {out:?}");
            let out = rmb(&mut b, true);
            assert_eq!((thumbnail(&out), opacity(&out)), (Some(true), vec![true]), "ex={ex}: {out:?}");
            let out = rmb(&mut b, true);
            // Map decisions 12-13: a pinned float aimed at the plain layer is cued (unpinned at the drop): thumbnail, window hidden.
            let want = if ex == 0 { (Some(false), vec![false]) } else { (Some(true), vec![true]) };
            assert_eq!((thumbnail(&out), opacity(&out)), want, "ex={ex}: {out:?}");
        }
    }

    #[test]
    fn a_flipped_float_is_translucent_hinted_and_enters_the_strip_on_drop() {
        for ex in cases() {
            let mut b = carried(ex);
            let out = rmb(&mut b, true);
            assert_eq!((opacity(&out), seam(&out)), (vec![true], Some(true)), "ex={ex}: 75 %, hint: {out:?}");
            let out = observe(&mut b, ex, 300.0, 6_001);
            assert_ne!(seam(&out), Some(false), "ex={ex}: the next frame keeps the hint: {out:?}");
            let out = end(&mut b, (1_190.0, 400.0));
            assert!(opacity(&out).is_empty(), "ex={ex}: hidden until the flight lands: {out:?}");
            let done = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 6_900 });
            assert_eq!(opacity(&done), [false], "ex={ex}: {done:?}");
            assert_eq!(b.rect(2).map(|r| r.w), Some(THIRD), "ex={ex}: a column now");
            // The window's own next report must not throw it back to the layer.
            observe(&mut b, ex, 300.0, 7_000);
            assert_eq!(b.rect(2).map(|r| r.w), Some(THIRD), "ex={ex}: stays in the strip");
        }
    }

    #[test]
    fn a_flipped_float_dropped_on_another_monitor_enters_that_monitors_strip() {
        let mut b = carried(0);
        b.feed(DomainEvent::Topology {
            monitors: vec![
                MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None },
                MonitorDesc {
                    id: MonitorId(2),
                    bounds: Rect::new(1200.0, 0.0, 1200.0, 940.0),
                    work_area: Rect::new(1200.0, 0.0, 1200.0, 900.0),
                    scale: 1.0,
                    primary: false,
                    key: None,
                },
            ],
            desktop: Rect::new(0.0, 0.0, 2400.0, 940.0),
            at_ms: 6_100,
        });
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 6_200 });
        rmb(&mut b, true);
        end(&mut b, (1_500.0, 400.0));
        let r = b.rect(2).expect("placed");
        assert!(r.x >= 1_200.0 && r.w == THIRD, "a column of the second monitor's strip: {r:?}");
    }

    #[test]
    fn flipped_twice_it_stays_a_float_and_opaque() {
        for ex in cases() {
            let mut b = carried(ex);
            assert_eq!(opacity(&rmb(&mut b, true)), [true]);
            // Map decisions 12-13: a pinned float aimed at the plain layer is cued: hidden now, shown *normal* at the drop.
            assert_eq!(opacity(&rmb(&mut b, true)), [ex != 0]);
            let out = observe(&mut b, ex, 300.0, 6_001);
            assert!(seam(&out) != Some(true), "ex={ex}: {out:?}");
            let out = end(&mut b, (900.0, 400.0));
            assert_eq!(opacity(&out), if ex == 0 { vec![] } else { vec![false] }, "ex={ex}: {out:?}");
            assert!(b.rect(2).is_none_or(|r| r.w != THIRD), "ex={ex}: {:?}", b.rect(2));
        }
    }
}

#[test]
fn drag_ledger_round_trips_both_hiding_methods() {
    use niriwin::shell::place::{ledger_format, ledger_parse, Hid};
    let v = vec![(7, Hid::Alpha), (9, Hid::OffScreen { x: -120, y: 35 })];
    assert_eq!(ledger_parse(&ledger_format(&v)), v);
    // an old bare id reads as alpha; junk lines are skipped
    assert_eq!(
        ledger_parse("5\nnonsense\n6 off 1\n8 off 3 4\n"),
        vec![(5, Hid::Alpha), (8, Hid::OffScreen { x: 3, y: 4 })]
    );
    // self-layered, alpha changed: carries the alpha to restore
    let s = vec![(3, Hid::SelfAlpha { alpha: 255 }), (4, Hid::SelfAlpha { alpha: 200 })];
    assert_eq!(ledger_parse(&ledger_format(&s)), s);
    assert_eq!(ledger_parse("3 self\n3 self 999\n"), vec![]);
}

// Live bugs 2026-11-15 (.scratch/niri-drag-thumbnail/live-bugs.md, B1/B2): the window in
// hand is the move loop's; the model must neither write it nor strike it out.
mod live_drag_window_in_hand {
    use super::*;

    #[test]
    fn a_long_drag_of_the_last_column_never_writes_or_strikes_the_window_in_hand() {
        let mut b = Bench::with(3);
        b.layout.configure(
            &niriwin::model::config::Config::parse("[window]\ndefault-width = \"1/2\"\nfull-width-when-alone = true\n[layout]\ncenter-focused-column = \"always\"\n"),
            &[],
        );
        b.feed(DomainEvent::FocusObserved { id: WindowId(3), monitor: MON, has_owner: false, at_ms: 1_500 });
        let start = b.rect(3).expect("placed");
        b.feed(DomainEvent::DragStarted { id: WindowId(3), at_ms: 2_000 });
        let mut bad = Vec::new();
        for step in 0..150u64 {
            let at_ms = 2_010 + step * 100;
            let frame = Rect::new(start.x - step as f64 * 30.0, start.y + 50.0, start.w, start.h);
            for ev in [
                DomainEvent::WindowMoved { id: WindowId(3), frame, at_ms },
                DomainEvent::Tick { at_ms: at_ms + 50 },
            ] {
                for i in b.feed(ev) {
                    match &i {
                        PlacementIntent::Batch(x) if x.entries().iter().any(|e| e.id == WindowId(3)) => bad.push(format!("{at_ms}: {i:?}")),
                        PlacementIntent::Diagnostic(d) if format!("{d:?}").contains("StruckOut") => bad.push(format!("{at_ms}: {i:?}")),
                        _ => {}
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

mod live_drag_across_monitors {
    use super::*;
    use niriwin::model::events::PointerInput;

    const LEFT_MON: MonitorId = MonitorId(2);

    #[test]
    fn carrying_the_window_in_hand_onto_the_left_monitor_never_writes_or_strikes_it() {
        let mut b = Bench::with(3);
        b.layout.configure(
            &niriwin::model::config::Config::parse("[window]\ndefault-width = \"1/2\"\nfull-width-when-alone = true\n[layout]\ncenter-focused-column = \"always\"\n"),
            &[],
        );
        let left = Rect::new(-1200.0, 0.0, 1200.0, 940.0);
        b.feed(DomainEvent::Topology {
            monitors: vec![
                MonitorDesc { id: MON, bounds: DESKTOP, work_area: WORK, scale: 1.0, primary: true, key: None },
                MonitorDesc { id: LEFT_MON, bounds: left, work_area: Rect::new(-1200.0, 0.0, 1200.0, 900.0), scale: 1.0, primary: false, key: None },
            ],
            desktop: Rect::new(-1200.0, 0.0, 2400.0, 940.0),
            at_ms: 1_400,
        });
        b.feed(DomainEvent::FocusObserved { id: WindowId(3), monitor: MON, has_owner: false, at_ms: 1_500 });
        let start = b.rect(3).expect("placed");
        let grip = (start.w - 40.0, 15.0);
        b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: start.x + grip.0, y: start.y + grip.1 }, at_ms: 1_900 });
        b.feed(DomainEvent::DragStarted { id: WindowId(3), at_ms: 2_000 });
        let mut bad = Vec::new();
        for step in 0..120u64 {
            let at_ms = 2_010 + step * 100;
            let cursor = (start.x + grip.0 - step as f64 * 15.0, start.y + grip.1 + 50.0);
            let frame = Rect::new(cursor.0 - grip.0, cursor.1 - grip.1, start.w, start.h);
            let monitor = if cursor.0 < 0.0 { LEFT_MON } else { MON };
            let mut evs = vec![
                DomainEvent::Pointer { input: PointerInput::Moved { x: cursor.0, y: cursor.1 }, at_ms },
                DomainEvent::WindowMoved { id: WindowId(3), frame, at_ms },
                DomainEvent::Tick { at_ms: at_ms + 50 },
                DomainEvent::PanTick { at_ms: at_ms + 60 },
            ];
            if step % 10 == 0 {
                evs.push(DomainEvent::WindowObserved { attrs: attrs(3), frame, minimized: false, monitor, at_ms: at_ms + 70 });
            }
            for ev in evs {
                for i in b.feed(ev) {
                    match &i {
                        PlacementIntent::Batch(x) if x.entries().iter().any(|e| e.id == WindowId(3)) => bad.push(format!("{at_ms}: {i:?}")),
                        PlacementIntent::Diagnostic(d) if format!("{d:?}").contains("StruckOut") => bad.push(format!("{at_ms}: {i:?}")),
                        _ => {}
                    }
                }
            }
        }
        assert!(bad.is_empty(), "{bad:#?}");
    }
}

// Live re-recording 10:32-10:33 (live-bugs.md): a strip drop ends twice - the hook's
// button-up, then the move loop's MOVESIZEEND 15-90 ms later. The second end is the same
// drop and must not cut the flight short.
mod live_drop_ends_twice {
    use super::*;
    use niriwin::model::events::DragEndCause;
    use niriwin::model::intents::{DragLevel, OverlayHint};

    fn shown(out: &[PlacementIntent]) -> bool {
        out.iter().any(|i| matches!(i, PlacementIntent::DragOpacity { level: DragLevel::Normal, .. }))
    }

    fn flying(out: &[PlacementIntent]) -> Option<bool> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.iter().any(|h| matches!(h, OverlayHint::DragFlight { .. }))),
            _ => None,
        })
    }

    #[test]
    fn the_move_loops_end_after_the_button_up_keeps_the_flight_going() {
        for (first, second) in [(DragEndCause::ButtonUp, DragEndCause::MoveSizeEnd), (DragEndCause::MoveSizeEnd, DragEndCause::ButtonUp)] {
            let mut b = Bench::with(3);
            b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
            b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame: Rect::new(60.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_001 });
            let end = |cause, at_ms| DomainEvent::DragEnded { id: WindowId(2), cause, drop_point: (500.0, 400.0), at_ms };
            let out = b.feed(end(first, 3_000));
            assert_eq!((shown(&out), flying(&out)), (false, Some(true)), "{first:?}: flies, hidden: {out:?}");
            let out = b.feed(end(second, 3_050));
            assert!(!shown(&out) && flying(&out) != Some(false), "{second:?} 50 ms later cut the flight: {out:?}");
            let done = b.feed(DomainEvent::DragFlightSettled { id: WindowId(2), at_ms: 3_300 });
            assert!(shown(&done), "the landing shows it: {done:?}");
        }
    }
}

// Owner's review 2026-11-15: a float flipped to the strip mid-drag left its ring behind.
mod live_float_flipped_to_strip_ring {
    use super::*;
    use niriwin::model::events::{DragEndCause, MouseButton, PointerInput};
    use niriwin::model::intents::OverlayHint;

    fn ring(out: &[PlacementIntent]) -> Option<bool> {
        out.iter().rev().find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => Some(hints.iter().any(|h| matches!(h, OverlayHint::FocusRing { id, .. } if *id == WindowId(3)))),
            _ => None,
        })
    }

    #[test]
    fn a_float_flipped_to_the_strip_drops_its_ring_and_gets_it_back_flipped_again() {
        let mut b = Bench::with(3);
        b.layout.configure(&niriwin::model::config::Config::parse("[appearance]
ring = 3
"), &[]);
        let mut a = attrs(3);
        a.style |= niriwin::model::attrs::WS_MAXIMIZEBOX;
        // The ring as the last overlay said it, across every event fed.
        let mut said: Option<bool> = None;
        let mut feed = |b: &mut Bench, e: DomainEvent| {
            let out = b.feed(e);
            said = ring(&out).or(said);
            said
        };
        let obs = |frame: Rect, at_ms| DomainEvent::WindowObserved { attrs: a.clone(), frame, minimized: false, monitor: MON, at_ms };
        let rmb = |at_ms| DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms };
        feed(&mut b, DomainEvent::DragStarted { id: WindowId(3), at_ms: 1_100 });
        feed(&mut b, obs(Rect::new(500.0, 150.0, 300.0, 300.0), 1_101));
        feed(&mut b, rmb(1_200));
        feed(&mut b, DomainEvent::DragEnded { id: WindowId(3), cause: DragEndCause::ButtonUp, drop_point: (700.0, 300.0), at_ms: 1_300 });
        feed(&mut b, DomainEvent::DragEnded { id: WindowId(3), cause: DragEndCause::MoveSizeEnd, drop_point: (700.0, 300.0), at_ms: 1_301 });
        let float = b.rect(3).expect("floated");
        feed(&mut b, obs(float, 1_400));
        let now = feed(&mut b, DomainEvent::FocusObserved { id: WindowId(3), monitor: MON, has_owner: false, at_ms: 1_500 });
        assert_eq!(now, Some(true), "a focused float has its ring");
        feed(&mut b, DomainEvent::DragStarted { id: WindowId(3), at_ms: 2_000 });
        feed(&mut b, obs(Rect::new(float.x + 40.0, float.y, float.w, float.h), 2_001));
        feed(&mut b, rmb(2_100));
        let now = feed(&mut b, obs(Rect::new(float.x + 50.0, float.y, float.w, float.h), 2_101));
        assert_eq!(now, Some(false), "aimed at the strip, a thumbnail: no ring");
        feed(&mut b, rmb(2_200));
        let now = feed(&mut b, obs(Rect::new(float.x + 60.0, float.y, float.w, float.h), 2_201));
        assert_eq!(now, Some(true), "flipped back, the float has its ring again");
    }
}

// Owner's review 2026-11-15, after the merge.
mod live_lift_and_float_drop {
    use super::*;
    use niriwin::model::events::{DragEndCause, MouseButton, PointerInput};
    use niriwin::model::intents::DragLevel;

    fn lift_2(b: &mut Bench) {
        b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: 2_000 });
        b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame: Rect::new(700.0, 150.0, 400.0, 300.0), minimized: false, monitor: MON, at_ms: 2_001 });
    }

    #[test]
    fn lifting_one_of_two_columns_leaves_the_other_its_width() {
        let mut b = Bench::with(2);
        b.layout.configure(&niriwin::model::config::Config::parse("[window]\nfull-width-when-alone = true\n"), &[]);
        b.feed(DomainEvent::Tick { at_ms: 1_200 });
        let before = b.rect(1).expect("placed");
        lift_2(&mut b);
        assert_eq!(b.rect(1).map(|r| r.w), Some(before.w), "the neighbour kept its width under the lift");
        b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (1_190.0, 400.0), at_ms: 3_000 });
        assert_eq!(b.rect(1).map(|r| r.w), Some(before.w), "and after the drop back");
    }

    fn shown(out: &[PlacementIntent]) -> bool {
        out.iter().any(|i| matches!(i, PlacementIntent::DragOpacity { id, level: DragLevel::Normal } if *id == WindowId(2)))
    }

    fn animated(out: &[PlacementIntent]) -> bool {
        out.iter().any(|i| matches!(i, PlacementIntent::RaiseCurtain { participants, .. } if participants.iter().any(|p| p.id == WindowId(2))))
    }

    /// The flash: the button-up showed the window at the column size the move loop still held,
    /// and the curtain flew it down to the floating size - twice, the move loop's end again.
    #[test]
    fn a_floating_drop_lands_unanimated_and_shows_only_after_the_move_loop_ends() {
        let mut b = Bench::with(3);
        lift_2(&mut b);
        b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
        let up = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::ButtonUp, drop_point: (700.0, 400.0), at_ms: 3_000 });
        let float = b.rect(2).expect("placed at the floating size");
        assert!(!shown(&up) && !animated(&up), "button-up: placed, still hidden, no flight: {up:?}");
        // The move loop's own last frame: back at the column size.
        b.feed(DomainEvent::WindowObserved { attrs: attrs(2), frame: Rect::new(700.0, 400.0, 400.0, 900.0), minimized: false, monitor: MON, at_ms: 3_010 });
        let end = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (700.0, 400.0), at_ms: 3_050 });
        assert!(shown(&end) && !animated(&end), "the move loop's end: shown, no flight: {end:?}");
        assert_eq!(b.rect(2), Some(float), "at the floating size");
    }
}

// Owner's review 2026-11-15: two columns, one floated off by a flip and a drop - the one left
// takes the full width (full-width-when-alone) and must stand in view, not where the old scroll left it.
mod live_lone_column_after_a_floating_drop {
    use super::*;
    use niriwin::model::events::{DragEndCause, MouseButton, PointerInput};

    /// The log of 11:26:52: [Explorer, Rusta], Rusta centred at half width; Explorer is floated
    /// off by a flip and a drop, and Rusta, alone, took the full width at the offset that centred
    /// its half (x 646 of 2560) - half of it off the screen.
    #[test]
    fn the_column_left_alone_fills_the_view_from_its_left_edge() {
        for (centre, lifted, left) in [("never", 2, 1), ("always", 2, 1), ("never", 1, 2), ("always", 1, 2)] {
            let mut b = Bench::with(2);
            b.layout.configure(
                &niriwin::model::config::Config::parse(&format!("[window]
default-width = \"1/2\"
full-width-when-alone = true
[layout]
center-focused-column = \"{centre}\"
")),
                &[],
            );
            b.feed(DomainEvent::FocusObserved { id: WindowId(left), monitor: MON, has_owner: false, at_ms: 1_500 });
            for (id, t) in [(1, 1_600), (2, 1_610)] {
                let r = b.rect(id).expect("placed");
                b.feed(DomainEvent::WindowObserved { attrs: attrs(id), frame: r, minimized: false, monitor: MON, at_ms: t });
            }
            b.feed(DomainEvent::DragStarted { id: WindowId(lifted), at_ms: 2_000 });
            b.feed(DomainEvent::WindowObserved { attrs: attrs(lifted), frame: Rect::new(700.0, 150.0, 600.0, 900.0), minimized: false, monitor: MON, at_ms: 2_001 });
            b.feed(DomainEvent::Pointer { input: PointerInput::Button { button: MouseButton::Right, down: true }, at_ms: 2_500 });
            b.feed(DomainEvent::DragEnded { id: WindowId(lifted), cause: DragEndCause::ButtonUp, drop_point: (900.0, 300.0), at_ms: 3_000 });
            b.feed(DomainEvent::DragEnded { id: WindowId(lifted), cause: DragEndCause::MoveSizeEnd, drop_point: (900.0, 300.0), at_ms: 3_050 });
            // The column left takes the size it was given, as a real window does, a moment later.
            for t in [3_100, 3_200] {
                let r = b.rect(left).expect("placed");
                b.feed(DomainEvent::WindowObserved { attrs: attrs(left), frame: r, minimized: false, monitor: MON, at_ms: t });
                b.feed(DomainEvent::Tick { at_ms: t + 50 });
            }
            // The layout area: the work area inside the 8 px gaps.
            let r = b.rect(left).expect("placed");
            assert!((r.x - 8.0).abs() < 0.01 && r.w == 1184.0, "center-focused-column = {centre}, lifted {lifted}: {:?}", b.on_screen());
        }
    }
}

// Ticket drag-feedback/05: a drag flight under way is aimed again at the slot the window finally takes.
#[test]
fn aiming_a_spring_at_its_own_target_changes_nothing_and_at_another_keeps_the_speed() {
    use niriwin::model::spring::{tuning, Spring};
    let t = tuning(1.0, 0.0);
    let mut s = Spring::with_velocity([0.0], [100.0], [50.0], t);
    s.step(1.0 / 120.0);
    let (pos, vel) = (s.pos(), s.velocity());
    s.aim([100.0], tuning(2.0, 0.5));
    assert_eq!((s.pos(), s.velocity()), (pos, vel), "the same target: nothing happens");
    s.aim([200.0], t);
    assert_eq!((s.target(), s.velocity()), ([200.0], vel), "another target: same spring, same speed, new destination");
}

// The strip hint's motion: it fades in, glides between places, fades out; with motion off it is instant.

#[test]
fn the_hint_fades_in_glides_between_places_and_fades_out() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let (a, b) = ([100.0, 50.0, 300.0, 400.0], [900.0, 50.0, 300.0, 400.0]);
    let mut h = niriwin::model::spring::HintGlide::new();
    assert_eq!(h.view(255), None, "nothing before the first aim");
    h.aim(Some(a), true, glide, fade);
    assert_eq!(h.view(255), Some(((100, 50, 300, 400), 0)), "it appears where it is, clear");
    let mut alpha = 0;
    for _ in 0..120 {
        h.step(1.0 / 120.0);
        let now = h.view(255).unwrap().1;
        assert!(now >= alpha, "it never dims on the way in");
        alpha = now;
    }
    assert_eq!(alpha, 255, "and ends whole");
    h.aim(Some(b), true, glide, fade);
    let ((x0, ..), _) = h.view(255).unwrap();
    assert_eq!(x0, 100, "a new place is not taken in one jump");
    h.step(1.0 / 120.0);
    let ((x1, ..), _) = h.view(255).unwrap();
    assert!(x1 > 100 && x1 < 900, "it travels: {x1}");
    for _ in 0..600 {
        h.step(1.0 / 120.0);
    }
    assert_eq!(h.view(255).unwrap().0, (900, 50, 300, 400));
    h.aim(None, true, glide, fade);
    assert!(h.view(255).is_some_and(|(_, a)| a == 255), "it does not vanish in the frame it is withdrawn");
    for _ in 0..120 {
        h.step(1.0 / 120.0);
    }
    assert_eq!(h.view(255), None, "faded out, it is off the screen");
    assert!(!h.moving());
}

#[test]
fn the_hint_never_shows_above_the_cap_it_is_given() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut h = niriwin::model::spring::HintGlide::new();
    h.aim(Some([0.0, 0.0, 10.0, 10.0]), true, glide, fade);
    for _ in 0..240 {
        h.step(1.0 / 120.0);
    }
    assert_eq!(h.view(255).map(|v| v.1), Some(255));
    assert_eq!(h.view(254).map(|v| v.1), Some(254), "a click-through surface stays under 255");
}

#[test]
fn with_animations_off_the_hint_is_instant() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut h = niriwin::model::spring::HintGlide::new();
    h.aim(Some([0.0, 0.0, 10.0, 10.0]), false, glide, fade);
    assert_eq!(h.view(255), Some(((0, 0, 10, 10), 255)));
    h.aim(Some([500.0, 0.0, 10.0, 10.0]), false, glide, fade);
    assert_eq!(h.view(255), Some(((500, 0, 10, 10), 255)));
    assert!(!h.moving());
    h.aim(None, false, glide, fade);
    assert_eq!(h.view(255), None);
}

// The carried picture's motion: the lift starts opaque at the window's size, a flip fades.

#[test]
fn the_lift_starts_opaque_at_the_windows_size_then_shrinks_and_dims() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut t = niriwin::model::spring::ThumbGlide::lift([1000.0, 600.0], [400.0, 240.0], 230.0, true, glide, fade);
    assert_eq!((t.size(), t.opacity()), ([1000.0, 600.0], 255), "first frame: the window's own rectangle, opaque");
    t.step(1.0 / 120.0);
    assert!(t.size()[0] < 1000.0 && t.opacity() < 255, "it shrinks and dims together");
    for _ in 0..240 {
        t.step(1.0 / 120.0);
    }
    assert_eq!((t.size()[0].round(), t.opacity()), (400.0, 230));
}

#[test]
fn a_flip_fades_over_about_a_tenth_of_a_second_and_motion_off_is_instant() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut t = niriwin::model::spring::ThumbGlide::lift([400.0, 240.0], [400.0, 240.0], 230.0, true, glide, fade);
    for _ in 0..120 {
        t.step(1.0 / 120.0);
    }
    t.aim([400.0, 240.0], 255.0, true, glide, fade);
    assert_eq!(t.opacity(), 230, "no one-frame jump");
    for _ in 0..12 {
        t.step(1.0 / 120.0);
    }
    assert!(t.opacity() >= 250, "about 100 ms: {}", t.opacity());
    let off = niriwin::model::spring::ThumbGlide::lift([1000.0, 600.0], [400.0, 240.0], 230.0, false, glide, fade);
    assert_eq!((off.size(), off.opacity()), ([400.0, 240.0], 230));
}

// The handover between a window and its picture (recordings of 2026-12-04): nothing blinks.

#[test]
fn a_hint_barely_on_screen_takes_its_new_place_at_once() {
    // The seam under a frame not yet lifted, then the lift: the hint did not grow across the screen.
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut h = niriwin::model::spring::HintGlide::new();
    h.aim(Some([0.0, 0.0, 8.0, 400.0]), true, glide, fade);
    h.step(1.0 / 120.0);
    h.aim(Some([0.0, 0.0, 900.0, 400.0]), true, glide, fade);
    assert_eq!(h.view(255).unwrap().0, (0, 0, 900, 400), "no glide from a place nobody saw");
}

#[test]
fn the_dress_waits_for_the_picture_to_stop_changing_size() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut t = niriwin::model::spring::ThumbGlide::lift([1000.0, 600.0], [400.0, 240.0], 230.0, true, glide, fade);
    assert!(t.resizing(), "a frame drawn mid-shrink trails the picture");
    for _ in 0..240 {
        t.step(1.0 / 120.0);
    }
    assert!(!t.resizing());
    t.aim([400.0, 240.0], 255.0, true, glide, fade);
    assert!(!t.resizing(), "a fade alone is no resize");
}

#[test]
fn a_landing_picture_arrives_opaque() {
    let (glide, fade) = (niriwin::model::spring::tuning(1.0, 0.0), (5_100.0, 1.0));
    let mut t = niriwin::model::spring::ThumbGlide::lift([400.0, 240.0], [400.0, 240.0], 230.0, true, glide, fade);
    for _ in 0..120 {
        t.step(1.0 / 120.0);
    }
    t.land(true, fade);
    for _ in 0..24 {
        t.step(1.0 / 120.0);
    }
    assert_eq!(t.opacity(), 255, "the window it hands over to is opaque");
}

#[test]
fn a_withdrawn_picture_leaves_only_after_its_window_is_back() {
    use niriwin::model::spring::{ThumbLeave, LEAVE_DEADLINE_MS};
    let mut l = ThumbLeave::default();
    for _ in 0..20 {
        assert!(!l.step(true, 16.0), "the window is still hidden: the picture holds");
    }
    assert!(!l.step(false, 16.0), "the window just came back: not composed yet");
    let mut frames = 1;
    while !l.step(false, 16.0) {
        frames += 1;
    }
    assert!((2..=6).contains(&frames), "a few frames after: {frames}");
    let mut stuck = ThumbLeave::default();
    let mut waited = 0.0;
    while !stuck.step(true, 16.0) {
        waited += 16.0;
    }
    assert!(waited <= LEAVE_DEADLINE_MS, "a window that never comes back cannot hold it forever");
}

#[test]
fn the_projection_at_zoom_one_is_the_strip_and_a_camera_the_caller_moves_shifts_it() {
    let b = Bench::with(3);
    let at = |scroll: f64| {
        let camera = overview::Camera { zoom: 1.0, shown: 0, shift: 0.0, offsets: vec![scroll; 10], pan: None, selected: None };
        b.layout.project(MON, &camera)[0].columns[0].tiles[0].rect
    };
    let Some(Target::MoveAndSize(placed)) = b.placed.get(&WindowId(1)).copied() else {
        panic!("window 1 is placed");
    };
    assert_eq!(at(0.0), placed);
    assert_eq!(at(100.0), Rect::new(placed.x - 100.0, placed.y, placed.w, placed.h));
}


// Fix pass: a monitor whose overview canvas has no height draws no picture, and relayout must
// still place every window, without panicking.
#[test]
fn a_monitor_with_no_overview_canvas_still_places_every_window() {
    let mut b = Bench::with(2);
    let flat = Rect::new(0.0, 0.0, 1200.0, 0.0);
    b.placed.clear();
    b.feed(DomainEvent::Topology {
        monitors: vec![MonitorDesc { id: MON, bounds: flat, work_area: WORK, scale: 1.0, primary: true, key: None }],
        desktop: DESKTOP,
        at_ms: 500,
    });
    b.consume();
    assert!(b.placed.contains_key(&WindowId(1)) && b.placed.contains_key(&WindowId(2)), "no window is dropped");
}

/// One-scene-2 ticket 02: the one drop rule (`overview::aim_window`) holds the place last held by 20 screen px.
#[test]
fn the_drop_rule_holds_the_place_last_held_by_20_screen_px() {
    use niriwin::model::overview::{DropTarget, StripColumn};
    let col = |i: u64, x: f64| StripColumn { x, w: 300.0, windows: vec![(WindowId(i), 0.0, 600.0)], tabs: 0, head: Some(WindowId(i)), name: None };
    // At the opening zoom the columns stand at 225..375 and 375..525; the second one's middle third is 425..475.
    let rows = overview::rows(MON, Rect::new(0.0, 0.0, 900.0, 600.0), &[vec![col(1, 0.0), col(2, 300.0)]]);
    let seam = DropTarget::Seam { monitor: MON, workspace: 0, at: 1 };
    let join = DropTarget::Merge { monitor: MON, workspace: 0, column: 1, at: 1 };
    let aim = |x: f64, held| overview::aim_window(&rows, (x, 300.0), held);
    assert_eq!(aim(410.0, None), seam, "nothing held: the outer third is a seam");
    assert_eq!(aim(410.0, Some(join)), join, "a held join stays 15 px past the border");
    assert_eq!(aim(400.0, Some(join)), seam, "and goes 25 px past it");
    assert_eq!(aim(440.0, Some(seam)), seam, "a held seam stays 15 px into the middle third");
    assert_eq!(aim(450.0, Some(seam)), join, "and goes once the zone, shrunk by 20 px, is reached");
    assert_eq!(aim(430.0, None), join);
}

/// One-scene-2 ticket 03: a carry's pointer above the work area still joins the column under it, at the top slot.
#[test]
fn a_carry_with_the_pointer_above_the_work_area_still_joins_the_column_under_it() {
    use niriwin::model::events::{DragEndCause, PointerInput};
    let mut b = Bench::with(4);
    b.consume();
    b.consume();
    b.feed(DomainEvent::DragStarted { id: WindowId(4), at_ms: 2_000 });
    b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: 200.0, y: -30.0 }, at_ms: 2_001 });
    b.feed(DomainEvent::WindowObserved { attrs: attrs(4), frame: Rect::new(60.0, 100.0, 300.0, 300.0), minimized: false, monitor: MON, at_ms: 2_002 });
    b.feed(DomainEvent::DragEnded { id: WindowId(4), cause: DragEndCause::ButtonUp, drop_point: (200.0, -30.0), at_ms: 3_000 });
    let at = |id| match b.placed.get(&WindowId(id)) {
        Some(Target::MoveAndSize(r)) => (r.x, r.y),
        t => panic!("window {id}: {t:?}"),
    };
    assert_eq!(at(4).0, at(1).0, "joined the column, not a column of its own");
    assert!(at(4).1 < at(1).1, "at the top slot");
}

/// **A veil over an always-on-top window is put down once and left there.** Its window counted as a floor to
/// get under, the two were swapped on every event of the desktop (measured: 3 700 wake-ups a second).
#[test]
#[allow(non_snake_case)]
fn a_veil_and_the_topmost_window_under_it_do_not_fight() {
    use niriwin::model::seam_veil::{floor, on_floor};
    let (BAR, VEIL, OTHER, PIP, APP) = (1isize, 2isize, 3isize, 4isize, 5isize);
    // What `SetWindowPos(veil, after)` and then "the window goes back under its veil" do.
    let pass = |z: &mut Vec<(isize, bool)>, veil: isize, window: isize, aside: &[isize]| {
        let before = z.clone();
        if !on_floor(z, veil, aside) {
            let after = floor(z, aside);
            z.retain(|w| w.0 != veil);
            let i = after.map_or(0, |a| z.iter().position(|w| w.0 == a).unwrap() + 1);
            z.insert(i, (veil, true));
        }
        let at = |z: &[(isize, bool)], h| z.iter().position(|w| w.0 == h).unwrap();
        if z[at(z, window)].1 && at(z, window) < at(z, veil) {
            let w = z.remove(at(z, window));
            let i = at(z, veil) + 1;
            z.insert(i, w);
        }
        *z != before
    };
    let aside = [VEIL, OTHER, PIP];
    // Its own window under it, another crossing's veil anywhere: nothing to move.
    let mut z = vec![(BAR, true), (VEIL, true), (OTHER, true), (PIP, true), (APP, false)];
    assert!(!pass(&mut z, VEIL, PIP, &aside) && !pass(&mut z, OTHER, PIP, &aside));
    // Over the bars, as a curtain leaves it: one move down, and that is all.
    let mut z = vec![(VEIL, true), (PIP, true), (BAR, true), (APP, false)];
    assert!(pass(&mut z, VEIL, PIP, &aside));
    assert_eq!(z.iter().map(|w| w.0).collect::<Vec<_>>(), [BAR, VEIL, PIP, APP]);
    assert!(!pass(&mut z, VEIL, PIP, &aside), "the second pass finds nothing to do");
    // An ordinary window under the veil is no part of the band.
    assert!(on_floor(&[(BAR, true), (VEIL, true), (APP, false)], VEIL, &aside));
    assert!(!on_floor(&[(VEIL, true), (BAR, true), (APP, false)], VEIL, &aside));
}
