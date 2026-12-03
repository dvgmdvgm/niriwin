//! The tracer bullet at the seam: domain events in, placement intents out.
//!
//! Everything the live desktop is supposed to do is replayed here as events - windows
//! appearing, closing, minimizing, fighting, failing to be written - and asserted as
//! intents. No Win32, no sleeping, no reading of a private field: the tests know the
//! model only through the two enums that cross the seam.

use std::collections::BTreeMap;

use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_MAXIMIZE, WS_THICKFRAME};
use niriwin::model::events::{DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
/// A 2560x1440 monitor with a 40 px taskbar, which is the machine the probes ran on.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
/// One third of the work area at gap 0, which is what a new column defaults to.
const THIRD: f64 = (1.0 / 3.0) * 2560.0;
/// Past the 500 ms grace every adopted window gets.
const SETTLED: u64 = 1_000;

fn topology() -> DomainEvent {
    DomainEvent::Topology {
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
    }
}

fn attrs(id: u64, style: u32) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: Default::default(),
    }
}

/// A plain resizable window, born at `x`. Its birth position is what puts it in the
/// desktop's own left-to-right order on the strip.
fn born(id: u64, x: f64, at_ms: u64) -> DomainEvent {
    seen(attrs(id, WS_THICKFRAME | WS_CAPTION), x, false, at_ms)
}

fn seen(a: WindowAttrs, x: f64, minimized: bool, at_ms: u64) -> DomainEvent {
    DomainEvent::WindowObserved {
        attrs: a,
        frame: Rect::new(x, 100.0, 800.0, 600.0),
        minimized,
        monitor: MON,
        at_ms,
    }
}

/// The desktop as the intents describe it: what each window was last asked for.
struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    generation: u64,
}

impl Bench {
    /// A bench with the monitor already known - startup is a topology event with
    /// nothing before it.
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            generation: 0,
        };
        b.feed(topology());
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(b) = i {
                self.generation = b.generation;
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
        out
    }

    /// The window arrives where it was asked to. This is what the shell reports back,
    /// either as its own `LOCATIONCHANGE` or as the answer to a frame-bounds read.
    fn lands(&mut self, id: u64, at_ms: u64) {
        let id = WindowId(id);
        let frame = match self.placed[&id] {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    /// The 1 s rescan of a desktop that already matches the model: every window is
    /// reported exactly where it was last asked to be.
    fn rescan(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        let mut out = Vec::new();
        for id in ids {
            let frame = match self.placed[&id] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
            };
            out.extend(self.feed(DomainEvent::WindowObserved {
                attrs: attrs(id.0, WS_THICKFRAME | WS_CAPTION),
                frame,
                minimized: false,
                monitor: MON,
                at_ms,
            }));
        }
        out.extend(self.feed(DomainEvent::Tick { at_ms }));
        out
    }

    /// Three windows, born out of order, all settled at their columns.
    fn three_columns(&mut self) {
        self.feed(born(1, 1500.0, 1));
        self.feed(born(2, 100.0, 2));
        self.feed(born(3, 900.0, 3));
        for id in [1, 2, 3] {
            self.lands(id, 10);
        }
    }

    fn target(&self, id: u64) -> Target {
        self.placed[&WindowId(id)]
    }
}

fn rects(intents: &[PlacementIntent]) -> Vec<(WindowId, Target)> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::Batch(b) => b.entries().iter().map(|e| (e.id, e.target)).collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn struck_out(intents: &[PlacementIntent]) -> Vec<WindowId> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Diagnostic(Diagnostic::StruckOut { id, .. }) => Some(*id),
            _ => None,
        })
        .collect()
}

fn restores(intents: &[PlacementIntent]) -> Vec<(WindowId, Rect)> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::PlacementRestore { id, rect } => Some((*id, *rect)),
            _ => None,
        })
        .collect()
}

fn verified(intents: &[PlacementIntent]) -> Vec<WindowId> {
    intents
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::VerifyFrame { id } => Some(*id),
            _ => None,
        })
        .collect()
}

fn column(index: usize) -> Target {
    Target::MoveAndSize(Rect::new(THIRD * index as f64, 0.0, THIRD, 1400.0))
}

#[test]
fn every_managed_window_becomes_its_own_column_in_the_desktops_own_order() {
    let mut b = Bench::new();
    b.three_columns();

    // Born at 1500, 100 and 900: the strip reads left to right, not birth order.
    assert_eq!(b.target(2), column(0));
    assert_eq!(b.target(3), column(1));
    assert_eq!(b.target(1), column(2));

    // Three columns of one third tile the work area edge to edge, and no two windows
    // overlap - which at gap 0 is the same sentence.
    let (a, c) = (column(0), column(2));
    assert_eq!(a.position().0, 0.0);
    match c {
        Target::MoveAndSize(r) => assert!((r.right() - WORK.w).abs() < 1e-9),
        _ => panic!("a column window is always given a size"),
    }
}

#[test]
fn a_column_that_does_not_fit_the_viewport_parks_dead_and_is_never_given_a_size() {
    let mut b = Bench::new();
    b.three_columns();
    let out = b.feed(born(4, 2000.0, 20));

    // The fourth column starts exactly at the viewport's right edge, so not one pixel
    // of it is on the desktop: parked, and parked beyond the virtual desktop itself.
    let target = b.target(4);
    assert!(!target.carries_size(), "a parked window is never given a size");
    let (x, _) = target.position();
    assert!(
        x >= DESKTOP.right(),
        "parked at {x}, which is not beyond the desktop edge {}",
        DESKTOP.right()
    );
    // Its arrival disturbs nobody: the three columns before it did not move.
    assert_eq!(rects(&out), vec![(WindowId(4), target)]);
    assert_eq!(b.target(2), column(0));
}

#[test]
fn closing_a_column_collapses_the_gap_by_the_normal_rule() {
    let mut b = Bench::new();
    b.three_columns();

    let out = b.feed(DomainEvent::WindowVanished {
        id: WindowId(3),
        at_ms: 30,
    });

    assert!(out.contains(&PlacementIntent::Release { id: WindowId(3) }));
    // Only the window to the right of the hole is written, and it moves one slot left.
    assert_eq!(rects(&out), vec![(WindowId(1), column(1))]);
    assert_eq!(b.target(2), column(0));
}

/// Focus `id`, then press its maximize button: its column goes full width and the
/// viewport scrolls to it, parking every other column.
fn focus_full_width(b: &mut Bench, id: u64, x: f64) {
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(id),
        monitor: MON,
        has_owner: false,
        at_ms: SETTLED,
    });
    b.feed(seen(
        attrs(id, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZE),
        x,
        false,
        SETTLED + 1,
    ));
}

fn on_screen(t: Target) -> bool {
    let (x, _) = t.position();
    t.carries_size() && x >= 0.0 && x < WORK.right()
}

/// A browser closing does not hand the foreground to anything on the strip, so the
/// model cannot wait for an activation to tell it where to look: the focused window
/// dying moves focus to its nearest column itself.
#[test]
fn closing_the_focused_full_width_last_column_focuses_and_shows_its_left_neighbour() {
    let mut b = Bench::new();
    b.three_columns(); // strip: 2, 3, 1
    focus_full_width(&mut b, 1, 1500.0);
    assert!(!on_screen(b.target(3)), "the neighbour starts off screen");

    let out = b.feed(DomainEvent::WindowVanished {
        id: WindowId(1),
        at_ms: SETTLED + 10,
    });

    assert!(out.contains(&PlacementIntent::Focus { id: WindowId(3) }));
    assert!(on_screen(b.target(3)), "the viewport must not stay past the end");
}

#[test]
fn closing_the_focused_full_width_middle_column_focuses_its_right_neighbour() {
    let mut b = Bench::new();
    b.three_columns(); // strip: 2, 3, 1
    focus_full_width(&mut b, 3, 900.0);

    let out = b.feed(DomainEvent::WindowVanished {
        id: WindowId(3),
        at_ms: SETTLED + 10,
    });

    assert!(out.contains(&PlacementIntent::Focus { id: WindowId(1) }));
    assert!(on_screen(b.target(1)));
}

#[test]
fn a_floating_placed_window_is_adopted_and_its_geometry_is_never_touched() {
    let mut b = Bench::new();
    // No thick frame: dialogs, palettes, borderless windows, games and fullscreen apps
    // all arrive through this one line of the placement predicate.
    let out = b.feed(seen(attrs(9, WS_CAPTION), 400.0, false, 1));
    assert!(out.contains(&PlacementIntent::Adopt { id: WindowId(9) }));
    assert!(rects(&out).is_empty());

    // And it stays untouched while the strip fills up around it.
    b.three_columns();
    assert!(!b.placed.contains_key(&WindowId(9)));
}

#[test]
fn three_foreign_moves_in_one_episode_float_the_window_and_the_strip_reflows() {
    let mut b = Bench::new();
    b.three_columns();

    // A script drags the middle window away, three times, past its grace.
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    let mut out = Vec::new();
    for step in 0..3 {
        out = b.feed(DomainEvent::WindowMoved {
            id: WindowId(3),
            frame: renegade,
            at_ms: SETTLED + step,
        });
    }

    assert_eq!(struck_out(&out), vec![WindowId(3)]);
    // Given up to the floating layer means off the strip: the window to its right
    // takes the freed slot in the same breath.
    assert_eq!(rects(&out), vec![(WindowId(1), column(1))]);
}

#[test]
fn a_diagnostic_names_the_struck_out_window_with_its_coordinates() {
    let mut b = Bench::new();
    b.three_columns();
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    let mut out = Vec::new();
    for step in 0..3 {
        out = b.feed(DomainEvent::WindowMoved {
            id: WindowId(3),
            frame: renegade,
            at_ms: SETTLED + step,
        });
    }
    let named: Vec<_> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::Diagnostic(Diagnostic::StruckOut { id, rect }) => Some((*id, *rect)),
            _ => None,
        })
        .collect();
    assert_eq!(named, vec![(WindowId(3), renegade)]);
}

/// Ticket 08. Five of the twenty-two relayout calls deliberately skip the strike pass,
/// on one shared claim: **a relayout on its own never strikes anything** - only the
/// automaton's own scale does, and a relayout speaks to it in batches. Two strikes
/// standing, then the path with the most to relayout and no automaton at all - a
/// topology resync - and the third strike must not fall out of it.
#[test]
fn a_relayout_without_the_strike_pass_never_floats_a_window_on_its_own() {
    let mut b = Bench::new();
    b.three_columns();
    let renegade = Rect::new(1234.0, 567.0, 800.0, 600.0);
    for step in 0..2 {
        let out = b.feed(DomainEvent::WindowMoved {
            id: WindowId(3),
            frame: renegade,
            at_ms: SETTLED + step,
        });
        assert_eq!(struck_out(&out), vec![], "two strikes never float anything");
    }

    let out = b.feed(topology());
    assert_eq!(struck_out(&out), vec![]);
    // Still a column of the strip, not a float: the middle one it has held all along.
    assert_eq!(b.target(3), column(1));
}

#[test]
fn a_minimized_window_keeps_its_slot_and_gives_up_its_width_until_it_is_back() {
    let mut b = Bench::new();
    b.three_columns();

    // Reality authored the state. The column keeps its slot on the strip and gives up
    // its width while its window is in the taskbar: the strip closes over the hole
    // instead of leaving a third of the viewport standing empty.
    let out = b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(3),
        minimized: true,
        at_ms: SETTLED,
    });
    assert_eq!(rects(&out), vec![(WindowId(1), column(1))]);
    assert_eq!(b.target(2), column(0), "the column to its left did not move");

    // Coming back is one placement-restore call - a plain move cannot express it -
    // plus the mandatory re-check, because toolkit bounds caches undo the rewrite.
    // At the slot it left, which the neighbour gives back in the same pass.
    let out = b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(3),
        minimized: false,
        at_ms: SETTLED + 1,
    });
    let Target::MoveAndSize(slot) = column(1) else {
        unreachable!()
    };
    assert_eq!(restores(&out), vec![(WindowId(3), slot)]);
    assert_eq!(verified(&out), vec![WindowId(3)]);
    assert_eq!(b.target(3), column(1));
    assert_eq!(b.target(1), column(2));
}

#[test]
fn a_minimized_window_is_told_from_a_parked_one_by_the_iconic_flag_alone() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(3),
        minimized: true,
        at_ms: SETTLED,
    });

    // The iconic convention puts a minimized window at DPI-scaled -32000-ish
    // coordinates, which is exactly where a parked window lives. Reading those
    // coordinates as a foreign move would strike the window for being minimized.
    let mut out = Vec::new();
    for step in 0..4 {
        out = b.feed(DomainEvent::WindowMoved {
            id: WindowId(3),
            frame: Rect::new(-32000.0, -32000.0, 160.0, 24.0),
            at_ms: SETTLED + step,
        });
    }
    assert!(struck_out(&out).is_empty());
    assert!(rects(&out).is_empty());
}

#[test]
fn a_maximized_window_enters_its_column_by_placement_restore_never_a_plain_move() {
    let mut b = Bench::new();
    // Maximization is placement, so it is the model's to remove - and it keeps
    // WS_THICKFRAME, so the predicate still gives it a column (issue 18).
    let out = b.feed(seen(
        attrs(1, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZE),
        0.0,
        false,
        1,
    ));
    let Target::MoveAndSize(slot) = column(0) else {
        unreachable!()
    };
    assert_eq!(restores(&out), vec![(WindowId(1), slot)]);
    assert_eq!(verified(&out), vec![WindowId(1)]);
    assert_eq!(rects(&out), vec![(WindowId(1), column(0))]);

    // Once stripped, it is an ordinary column window and nothing is restored again.
    b.lands(1, 10);
    let out = b.feed(born(1, 0.0, SETTLED));
    assert!(restores(&out).is_empty());
}

#[test]
fn a_window_that_fails_even_the_per_window_fallback_is_struck_on_the_common_scale() {
    let mut b = Bench::new();
    b.feed(born(1, 1500.0, 1));
    b.feed(born(2, 100.0, 2));
    b.feed(born(3, 900.0, 3));

    // A silently lost write is indistinguishable from resistance and is counted the
    // same: the window is not where it belongs, whatever the reason. Each failure
    // re-applies under a fresh generation, which the next outcome has to quote.
    let mut out = Vec::new();
    for step in 0..3 {
        let generation = b.generation;
        out = b.feed(DomainEvent::BatchOutcome {
            generation,
            failed: vec![WindowId(3)],
            at_ms: SETTLED + step,
        });
    }
    assert_eq!(struck_out(&out), vec![WindowId(3)]);
    assert_eq!(rects(&out), vec![(WindowId(1), column(1))]);
}

#[test]
fn a_stale_batch_outcome_says_nothing_and_the_survivors_keep_their_places() {
    let mut b = Bench::new();
    b.three_columns();
    let stale = b.generation.saturating_sub(1);

    let out = b.feed(DomainEvent::BatchOutcome {
        generation: stale,
        failed: vec![WindowId(3)],
        at_ms: SETTLED,
    });
    assert!(out.is_empty());
    assert_eq!(b.target(3), column(1));
}

#[test]
fn the_400_ms_check_reaches_the_model_as_a_tick_and_asks_for_a_frame_read() {
    let mut b = Bench::new();
    b.feed(born(1, 100.0, 0));

    // Silence, and then a tick. Correctness never depends on an event arriving, so
    // the model asks for the read itself.
    assert!(verified(&b.feed(DomainEvent::Tick { at_ms: 399 })).is_empty());
    assert_eq!(
        verified(&b.feed(DomainEvent::Tick { at_ms: 400 })),
        vec![WindowId(1)]
    );
}

#[test]
fn observing_a_settled_desktop_again_writes_nothing() {
    let mut b = Bench::new();
    b.three_columns();

    // The 1 s rescan re-runs the predicates over every window on the desktop. A
    // desktop that already matches the model must produce no episode at all,
    // otherwise the strip would rewrite itself forever.
    for step in 0..3 {
        let out = b.rescan(SETTLED + step * 1000);
        assert!(rects(&out).is_empty(), "the rescan re-wrote the strip");
        assert!(verified(&out).is_empty(), "a settled window was checked");
    }
}

#[test]
fn a_column_window_that_stops_qualifying_drops_out_and_its_column_collapses() {
    let mut b = Bench::new();
    b.three_columns();

    // Cloaked: a managed window taken to another native desktop, dropped for free by
    // the same predicate that adopted it.
    let mut a = attrs(3, WS_THICKFRAME | WS_CAPTION);
    a.cloaked = true;
    let out = b.feed(seen(a, 0.0, false, SETTLED));

    assert!(out.contains(&PlacementIntent::Release { id: WindowId(3) }));
    assert_eq!(rects(&out), vec![(WindowId(1), column(1))]);
}

#[test]
fn a_native_title_bar_drag_re_inserts_the_window_at_the_nearest_column_seam() {
    let mut b = Bench::new();
    b.three_columns();

    b.feed(DomainEvent::DragStarted {
        id: WindowId(2),
        at_ms: SETTLED,
    });
    // Dropped over the far right column: the leftmost window becomes the last one.
    let out = b.feed(DomainEvent::DragEnded {
        id: WindowId(2),
        cause: niriwin::model::events::DragEndCause::MoveSizeEnd,
        drop_point: (2400.0, 300.0),
        at_ms: SETTLED + 1,
    });

    assert!(!rects(&out).is_empty(), "the drop was not applied");
    assert_eq!(b.target(3), column(0));
    assert_eq!(b.target(1), column(1));
    assert_eq!(b.target(2), column(2));
}

/// The dragged window reports itself `dx` px to the right of where the strip put it.
fn carried(b: &mut Bench, id: u64, dx: f64, at_ms: u64) -> Vec<PlacementIntent> {
    let Target::MoveAndSize(r) = b.target(id) else { panic!("a column window has a rectangle") };
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
        frame: Rect::new(r.x + dx, r.y, r.w, r.h),
        minimized: false,
        monitor: MON,
        at_ms,
    })
}

#[test]
fn a_frame_under_16_px_from_its_origin_lifts_nothing() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: SETTLED });
    let out = carried(&mut b, 2, 15.0, SETTLED + 1);
    assert!(rects(&out).is_empty(), "{out:?}");
    assert_eq!(b.target(3), column(1));
}

#[test]
fn a_frame_at_16_px_lifts_the_window_and_the_neighbours_close_the_gap() {
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: SETTLED });
    carried(&mut b, 2, 16.0, SETTLED + 1);
    assert_eq!(b.target(3), column(0));
    assert_eq!(b.target(1), column(1));
}

#[test]
fn a_lifted_window_drops_as_a_new_column_at_the_seam_of_the_lifted_strip() {
    use niriwin::model::events::DragEndCause;
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: SETTLED });
    carried(&mut b, 2, 1300.0, SETTLED + 1);
    b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::MoveSizeEnd, drop_point: (2000.0, 300.0), at_ms: SETTLED + 2 });
    assert_eq!((b.target(3), b.target(1), b.target(2)), (column(0), column(1), column(2)));
}

#[test]
fn a_lifted_window_whose_frame_ends_because_it_died_is_not_put_back() {
    use niriwin::model::events::DragEndCause;
    let mut b = Bench::new();
    b.three_columns();
    b.feed(DomainEvent::DragStarted { id: WindowId(2), at_ms: SETTLED });
    carried(&mut b, 2, 100.0, SETTLED + 1);
    let out = b.feed(DomainEvent::DragEnded { id: WindowId(2), cause: DragEndCause::WindowGone, drop_point: (100.0, 300.0), at_ms: SETTLED + 2 });
    assert!(rects(&out).iter().all(|(id, _)| *id != WindowId(2)), "{out:?}");
    assert_eq!((b.target(3), b.target(1)), (column(0), column(1)));
}
