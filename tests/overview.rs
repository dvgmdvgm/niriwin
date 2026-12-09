//! Overview at the seam: gestures in, placement intents out.
//!
//! What is under test is what the spec's Testing Decisions names for this module:
//! **model-only mutation while open**, **the single exit episode**, and **drop-target
//! resolution** - seam, foreign workspace, foreign monitor, and merge by the rule of
//! thirds, boundaries included. No Win32, no sleeping, no private field: everything
//! below is events and public gestures in, intents and the model's own picture out.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, DomainEvent, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerInput, PointerPhase,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{
    chord, overview_takes, Bindings, Gate, ALT, SHIFT, WIN, VK_A, VK_P, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN,
    VK_RIGHT, VK_T, VK_UP,
};
use niriwin::model::intents::{Motion, OverlayHint, Participant, PlacementIntent, Target};
use niriwin::model::layout::{Layout, DRAG_PX};
/// The lift in screen px at the default overview zoom.
const LIFT_PX: f64 = niriwin::model::layout::LIFT_PX;
use niriwin::model::overview::{
    self, Cell, DropTarget, Row, StripColumn, Tile, PLATE_H,
};

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const WORK: Rect = Rect::new(0.0, 0.0, 2400.0, 1200.0);
const WORK2: Rect = Rect::new(2400.0, 0.0, 2400.0, 1200.0);
const BOTH: Rect = Rect::new(0.0, 0.0, 4800.0, 1200.0);

fn monitor(id: MonitorId, work: Rect, primary: bool) -> MonitorDesc {
    MonitorDesc {
        id,
        bounds: work,
        work_area: work,
        scale: 1.0,
        primary,
        key: None,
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

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    /// The last insert hint the model published, `None` when it withdrew it.
    hint: Option<Rect>,
}

impl Bench {
    fn new() -> Bench {
        Bench::with_monitors(vec![monitor(MON, WORK, true)], WORK)
    }

    fn two_monitors() -> Bench {
        Bench::with_monitors(
            vec![monitor(MON, WORK, true), monitor(MON2, WORK2, false)],
            BOTH,
        )
    }

    fn with_monitors(monitors: Vec<MonitorDesc>, desktop: Rect) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            hint: None,
        };
        b.feed(DomainEvent::Topology {
            monitors,
            desktop,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.note(&out);
        // The thumbnail's flight lands at once here (the shell's `DragFlightSettled`), so the
        // picture a test reads is the settled one; its own answer is not part of `out`.
        for i in &out {
            if let PlacementIntent::Overlay { hints, .. } = i {
                for h in hints {
                    if let OverlayHint::DragFlight { id, .. } = h {
                        let settled = self.layout.handle(&DomainEvent::DragFlightSettled { id: *id, at_ms: 0 });
                        self.note(&settled);
                    }
                }
            }
        }
        out
    }

    fn note(&mut self, out: &[PlacementIntent]) {
        for i in out {
            // Map decision 4: the insert hint is the monitor's overlay hint list, not overview's own marker.
            if let PlacementIntent::Overlay { hints, .. } = i {
                self.hint = hint_rect(hints);
            }
            if let PlacementIntent::Batch(b) = i {
                for e in b.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
    }

    fn born(&mut self, id: u64, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    /// The window arrives where it was asked to - what the shell reports back. This is
    /// also what settles the placement episodes, so a later drop is not confused with a
    /// window still in flight.
    fn lands(&mut self, id: u64, at_ms: u64) {
        let id = WindowId(id);
        let Some(target) = self.placed.get(&id).copied() else {
            return;
        };
        let frame = match target {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 800.0, 600.0),
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn open(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let out = self.layout.toggle_overview(at_ms);
        self.note(&out);
        out
    }

    /// Closing, and the surface's camera move arriving at once (the shell's answer with
    /// the overview motion off); `close_leaving` is the part before the arrival.
    fn close(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let mut out = self.close_leaving(at_ms);
        for monitor in [MON, MON2] {
            out.extend(self.feed(DomainEvent::OverviewArrived { monitor, at_ms }));
        }
        out
    }

    fn close_leaving(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let out = self.layout.toggle_overview(at_ms);
        self.note(&out);
        out
    }

    /// The episode opening or closing overview plays out: the shell's spring settles
    /// and every participant answers the frame-bounds read. Whatever the episode was
    /// carrying comes out here - which for an arrival is the overlay itself.
    fn curtain_done(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        let mut out = self.feed(DomainEvent::CurtainSettled {
            monitor: MON,
            at_ms,
        });
        for id in verifies(&out) {
            let frame = match self.placed.get(&id) {
                Some(Target::MoveAndSize(r)) => *r,
                Some(Target::MoveOnly { x, y }) => Rect::new(*x, *y, 800.0, 600.0),
                None => Rect::new(0.0, 100.0, 800.0, 600.0),
            };
            out.extend(self.feed(DomainEvent::WindowMoved { id, frame, at_ms }));
        }
        out
    }

    /// One pointer message on the overview overlay, through the one entry point. The
    /// gesture machine is the model's (ticket 3), so a test drives it with what the
    /// overlay actually reports and never with a verb.
    fn overlay(&mut self, phase: PointerPhase, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Overlay {
            event: OverlayEvent {
                surface: OverlaySurface::Overview,
                phase,
                at,
            },
            at_ms,
        })
    }

    /// **The lift**: a press on the window's own tile that then travels past the
    /// threshold. Both halves are needed - a press alone is still a click.
    fn pick_up(&mut self, id: u64) {
        let at = centre(tile(&self.rows(), WindowId(id)));
        self.overlay(PointerPhase::Down, at, 0);
        self.overlay(
            PointerPhase::Moved,
            (at.0 + LIFT_PX + 1.0, at.1 + 1.0),
            0,
        );
    }

    /// **The lift, by the plate** (ticket 3): a press on a column's handle that then
    /// travels past the threshold. Mirrors [`Bench::pick_up`] exactly, aimed at the
    /// plate instead of a window's own tile.
    fn pick_up_plate(&mut self, id: u64) {
        let at = centre(plate(&self.rows(), WindowId(id)));
        self.overlay(PointerPhase::Down, at, 0);
        self.overlay(
            PointerPhase::Moved,
            (at.0 + LIFT_PX + 1.0, at.1 + 1.0),
            0,
        );
    }

    /// One frame of the drag own cadence (ticket 6). It carries a time and nothing
    /// else, exactly as the real one does.
    fn pan_tick(&mut self, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::PanTick { at_ms })
    }

    /// **The release of a lift in progress** - and the travel that reaches the release
    /// point first, because a real pointer cannot arrive anywhere without moving there.
    ///
    /// The move is not a nicety of the harness. A column lands where the drag was last
    /// *aimed*, not wherever the button happened to come up, so that it lands in the gap
    /// the user is looking at and never in a slot the picture never showed (R-07/R-08).
    /// A release with no travel behind it therefore aims where the lift left it - one
    /// pixel past the threshold - and every cross-row drop would quietly land back home.
    fn drop_at(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        self.overlay(PointerPhase::Moved, at, at_ms);
        self.overlay(PointerPhase::Up, at, at_ms)
    }

    /// A window rule set, loaded the way the real config file is - the only route to a
    /// named column (ticket 23): a name is never something a test pokes in directly.
    fn configure(&mut self, toml: &str) {
        let cfg = Config::parse(toml);
        self.layout.configure(&cfg, &[]);
    }

    /// The same birth as [`Bench::born`], with an identity a window rule can match -
    /// what a named column needs to exist at all.
    fn born_as(&mut self, id: u64, x: f64, identity: Identity, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::WindowObserved {
            attrs: WindowAttrs {
                identity,
                ..attrs(id, WS_THICKFRAME | WS_CAPTION)
            },
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    /// A press and a release on the same spot: a click, whatever is under it.
    fn click_at(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        self.overlay(PointerPhase::Down, at, at_ms);
        self.overlay(PointerPhase::Up, at, at_ms)
    }

    fn rows(&self) -> Vec<Row> {
        self.layout.overview_rows()
    }

    /// One action, pressed through whatever chord the default table gives it - so a
    /// test naming a verb does not have to know which key it currently sits on.
    fn press_action(&mut self, action: Action, at_ms: u64) {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    self.feed(DomainEvent::Key { chord, at_ms });
                    return;
                }
            }
        }
        panic!("{action} is not in the default table");
    }
}

fn seeded() -> Bench {
    seeded_with("")
}

/// Three windows, one column each, on a layout configured before they arrive.
fn seeded_with(config: &str) -> Bench {
    let mut b = Bench::new();
    if !config.is_empty() {
        b.configure(config);
    }
    for (i, x) in [(1u64, 0.0), (2, 900.0), (3, 1800.0)] {
        b.born(i, x, i * 10);
    }
    for i in 1..=3u64 {
        b.lands(i, 100 + i);
    }
    b
}

/// Everything a turn said that is **not** the overview picture keeping itself in step.
/// The marker and the re-raise move no window and touch no real desktop: they are the
/// overlay redrawing what the model just changed under it (ticket 3).
fn desktop_writes(out: &[PlacementIntent]) -> Vec<&PlacementIntent> {
    out.iter()
        .filter(|i| {
            !matches!(
                i,
                PlacementIntent::Overlay { .. }
                    | PlacementIntent::Overview { up: true, .. }
                    | PlacementIntent::OverviewCamera { .. }
                    | PlacementIntent::OverviewThrow { .. }
                    | PlacementIntent::OverviewMotion(_)
                    | PlacementIntent::Bar(_)
            )
        })
        .collect()
}

fn batches(out: &[PlacementIntent]) -> usize {
    out.iter()
        .filter(|i| matches!(i, PlacementIntent::Batch(_)))
        .count()
}

/// The curtain episodes in a turn, with the movement each one says it is.
fn raises(out: &[PlacementIntent]) -> Vec<(MonitorId, Vec<Participant>, Motion)> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain {
                monitor,
                participants,
                motion,
                ..
            } => Some((*monitor, participants.clone(), *motion)),
            _ => None,
        })
        .collect()
}

fn verifies(out: &[PlacementIntent]) -> Vec<WindowId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::VerifyFrame { id } => Some(*id),
            _ => None,
        })
        .collect()
}

/// One participant of one episode, by name.
fn who(participants: &[Participant], id: u64) -> Participant {
    participants
        .iter()
        .find(|p| p.id == WindowId(id))
        .copied()
        .unwrap_or_else(|| panic!("{id} is not a participant: {participants:?}"))
}

/// Where an intent sits in the turn - the answer to "which of these was said first".
fn at(out: &[PlacementIntent], f: impl Fn(&PlacementIntent) -> bool) -> Option<usize> {
    out.iter().position(f)
}

fn focus_targets(out: &[PlacementIntent]) -> Vec<WindowId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::Focus { id } => Some(*id),
            _ => None,
        })
        .collect()
}

/// The row of one monitor's workspace, as the model draws it.
fn row(rows: &[Row], mon: MonitorId, ws: usize) -> Row {
    rows.iter()
        .find(|r| r.monitor == mon && r.workspace == ws)
        .cloned()
        .unwrap_or_else(|| panic!("no row for {mon:?} workspace {ws}: {rows:?}"))
}

/// Where a window is drawn in the picture.
fn tile(rows: &[Row], id: WindowId) -> Rect {
    rows.iter()
        .flat_map(|r| r.columns.iter())
        .flat_map(|c| c.tiles.iter())
        .find(|t| t.id == id)
        .map(|t| t.rect)
        .unwrap_or_else(|| panic!("no tile for {id:?}"))
}

fn centre(r: Rect) -> (f64, f64) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

/// The plate of the column whose head is `id` - the handle a column drag takes hold of.
fn plate(rows: &[Row], id: WindowId) -> Rect {
    rows.iter()
        .flat_map(|r| r.columns.iter())
        .find(|c| c.head == Some(id))
        .map(|c| c.plate)
        .unwrap_or_else(|| panic!("no plate for a column headed by {id:?}"))
}

/// The rectangle the last `Moved` said the drop would land at, if any.
fn marker_rect(out: &[PlacementIntent]) -> Option<Rect> {
    // Map decision 4: read off the overlay hint list.
    out.iter().find_map(|i| match i {
        PlacementIntent::Overlay { hints, .. } => hint_rect(hints),
        _ => None,
    })
}

/// The insert hint a monitor's overlay hint list carries: the seam or the join.
fn hint_rect(hints: &[niriwin::model::intents::OverlayHint]) -> Option<Rect> {
    use niriwin::model::intents::OverlayHint;
    hints.iter().find_map(|h| match h {
        OverlayHint::InsertionSeam { rect } | OverlayHint::JoinBar { rect } => Some(*rect),
        _ => None,
    })
}

fn rect_of(b: &Bench, id: u64) -> Rect {
    match b.placed.get(&WindowId(id)) {
        Some(Target::MoveAndSize(r)) => *r,
        other => panic!("{id} was not placed with a size: {other:?}"),
    }
}

// ---------------------------------------------------------------------------------
// Drop-target resolution, as a pure function over the picture
// ---------------------------------------------------------------------------------

/// One workspace, one column. The canvas stands at niri's zoom of a half, so the 900x600
/// screen is drawn 450x300 from x 225, and a column 900 wide is that whole copy.
fn one_column(w: f64) -> Vec<Row> {
    overview::rows(
        MON,
        Rect::new(0.0, 0.0, 900.0, 600.0),
        &[vec![StripColumn {
            x: 0.0,
            w,
            windows: vec![(WindowId(1), 0.0, 600.0)],
            tabs: 0,
            head: Some(WindowId(1)),
            name: None,
        }]],
    )
}

#[test]
fn the_rule_of_thirds_decides_seam_against_merge() {
    // 900 wide on the strip is 450 on the canvas, from 225 to 675: thirds of 150, so
    // the boundaries below land on whole pixels.
    let rows = one_column(900.0);
    let seam = |at: usize| DropTarget::Seam {
        monitor: MON,
        workspace: 0,
        at,
    };
    let merge = DropTarget::Merge {
        monitor: MON,
        workspace: 0,
        column: 0,
        at: 1,
    };
    for (x, want, why) in [
        (0.0, seam(0), "left of the strip, on the backdrop, inserts before it"),
        (225.0, seam(0), "the column's left edge inserts before it"),
        (374.0, seam(0), "still in the left third"),
        (375.0, merge, "the boundary belongs to the merge"),
        (450.0, merge, "the middle third merges"),
        (524.0, merge, "still in the middle third"),
        (525.0, seam(1), "two thirds in inserts after it"),
        (674.0, seam(1), "still in the right third"),
        (675.0, seam(1), "past the column is the end of the strip"),
    ] {
        assert_eq!(
            overview::aim_window(&rows, (x, 300.0), None),
            want,
            "at x={x}: {why}"
        );
    }
}

#[test]
fn two_neighbouring_columns_agree_on_the_seam_between_them() {
    // No gaps in v0, so the two columns touch: the right third of one and the left
    // third of the other must name the same seam or a drop on the join would jump.
    let rows = overview::rows(
        MON,
        Rect::new(0.0, 0.0, 900.0, 600.0),
        &[vec![
            StripColumn {
                x: 0.0,
                w: 300.0,
                windows: vec![(WindowId(1), 0.0, 600.0)],
                tabs: 0,
                head: Some(WindowId(1)),
                name: None,
            },
            StripColumn {
                x: 300.0,
                w: 300.0,
                windows: vec![(WindowId(2), 0.0, 600.0)],
                tabs: 0,
                head: Some(WindowId(2)),
                name: None,
            },
        ]],
    );
    let seam_1 = DropTarget::Seam {
        monitor: MON,
        workspace: 0,
        at: 1,
    };
    // On the canvas the two stand at 225..375 and 375..525.
    assert_eq!(overview::aim_window(&rows, (350.0, 300.0), None), seam_1);
    assert_eq!(overview::aim_window(&rows, (400.0, 300.0), None), seam_1);
    assert_eq!(
        overview::aim_window(&rows, (450.0, 300.0), None),
        DropTarget::Merge {
            monitor: MON,
            workspace: 0,
            column: 1,
            at: 1
        },
        "the middle of the second column merges into it"
    );
}

#[test]
fn a_point_outside_every_row_lands_nowhere() {
    let rows = one_column(300.0);
    assert_eq!(overview::aim_window(&rows, (150.0, 700.0), None), DropTarget::Nowhere);
    assert_eq!(overview::aim_window(&rows, (-5.0, 300.0), None), DropTarget::Nowhere);
}

#[test]
fn an_empty_row_is_a_seam_at_its_beginning() {
    let rows = overview::rows(MON, Rect::new(0.0, 0.0, 900.0, 600.0), &[Vec::new()]);
    assert_eq!(
        overview::aim_window(&rows, (450.0, 300.0), None),
        DropTarget::Seam {
            monitor: MON,
            workspace: 0,
            at: 0
        },
        "the only way to reach an empty workspace with the mouse"
    );
}

// ---------------------------------------------------------------------------------
// Model-only mutation, and the single exit episode
// ---------------------------------------------------------------------------------

/// **`Esc` closes the session, through the one entry point.** It is not a row of the
/// binding table - a flat table matches whole chords, so such a row would swallow `Esc`
/// globally and always (ticket 37) - and it is no longer a helper of the overlay module
/// either: the hook's gate swallows it on the session, and the model hears it here.
#[test]
fn escape_closes_the_session_and_only_while_one_is_up() {
    let esc = chord(0, VK_ESCAPE);
    let mut b = seeded();

    // Outside a session `Esc` is nobody's, and the model does nothing with it.
    assert!(b.feed(DomainEvent::Key { chord: esc, at_ms: 900 }).is_empty());

    b.open(1_000);
    b.curtain_done(1_100);
    assert!(b.layout.overview_open());

    let down = b.feed(DomainEvent::Key {
        chord: esc,
        at_ms: 2_000,
    });
    assert!(!b.layout.overview_open(), "Esc closed it");
    assert!(
        down.iter().any(|i| matches!(i, PlacementIntent::OverviewClose { .. })),
        "and the surface carries the camera in: {down:?}"
    );
    let down = [down, b.feed(DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_300 })].concat();
    assert!(down.contains(&PlacementIntent::Overview { monitor: MON, up: false }), "then it came down: {down:?}");

    // The exit foreground still comes out. `Layout::handle` swallows every `Focus`
    // intent while a session is open, and the exit's is pushed after the flag is
    // cleared - which only matters now that `Esc` arrives through the one entry point.
    b.open(2_500);
    b.curtain_done(2_600);
    b.press_action(Action::FocusColumnRight, 2_700);
    let down = b.feed(DomainEvent::Key {
        chord: esc,
        at_ms: 2_800,
    });
    assert_eq!(
        focus_targets(&down).len(),
        1,
        "the focus the session moved is the foreground on the way out: {down:?}"
    );

    // A whole chord, like every other row: `Shift+Esc` is a different chord.
    b.open(3_000);
    b.curtain_done(3_100);
    assert!(b
        .feed(DomainEvent::Key {
            chord: chord(SHIFT, VK_ESCAPE),
            at_ms: 4_000
        })
        .is_empty());
    assert!(b.layout.overview_open(), "the session is still up");
}

#[test]
fn entering_and_leaving_without_changes_costs_nothing() {
    let mut b = seeded();
    let up = b.open(1_000);
    assert_eq!(batches(&up), 0, "entering moves no real window");
    assert!(b.layout.overview_open());
    // Entering is one camera move of the surface and no desktop write: no curtain episode.
    assert!(
        up.iter().any(|i| matches!(i, PlacementIntent::OverviewOpen { monitor, .. } if *monitor == MON)),
        "the surface goes up and travels in: {up:?}"
    );
    assert!(raises(&up).is_empty(), "{up:?}");

    let down = b.close(2_000);
    assert!(!b.layout.overview_open());
    assert_eq!(batches(&down), 0, "nothing changed, so nothing is written");
    assert!(
        focus_targets(&down).is_empty(),
        "no foreground change either: {down:?}"
    );
    assert!(
        down.contains(&PlacementIntent::Overview {
            monitor: MON,
            up: false
        }),
        "and it comes down: {down:?}"
    );
}

#[test]
fn a_window_dying_inside_a_session_redraws_the_picture() {
    let mut b = seeded();
    b.open(1_000);
    b.curtain_done(1_100);
    assert_eq!(b.rows()[0].columns.len(), 3);

    // The one mutation inside a session the user did not make. `relayout` is silent
    // while overview is up, so without a redraw the overlay would keep a tile - and a
    // live thumbnail - for a window that is gone until the session was reopened.
    let out = b.feed(DomainEvent::WindowVanished {
        id: WindowId(2),
        at_ms: 1_200,
    });
    assert_eq!(batches(&out), 0, "overview still moves no real window");
    assert!(
        out.contains(&PlacementIntent::Overview {
            monitor: MON,
            up: true
        }),
        "the picture is asked for afresh: {out:?}"
    );
    assert_eq!(b.rows()[0].columns.len(), 2, "and it is a picture of two");

    // Closed, it says nothing at all: there is no overlay to redraw.
    b.close(1_300);
    let out = b.feed(DomainEvent::WindowVanished {
        id: WindowId(3),
        at_ms: 1_400,
    });
    assert!(
        !out.iter()
            .any(|i| matches!(i, PlacementIntent::Overview { .. })),
        "{out:?}"
    );
}

#[test]
fn any_sequence_of_drags_emits_zero_intents_and_exit_emits_exactly_one_episode() {
    let mut b = seeded();
    b.open(1_000);
    let rows = b.rows();
    let ws1 = row(&rows, MON, 1).rect;

    // Three drags in a row: a window to the next workspace, another merged into the
    // first column, and the third to a fresh seam.
    b.pick_up(3);
    assert!(
        desktop_writes(&b.drop_at(centre(ws1), 1_100)).is_empty(),
        "a drop writes nothing to the desktop"
    );
    let rows = b.rows();
    b.pick_up(2);
    assert!(desktop_writes(&b.drop_at(centre(tile(&rows, WindowId(1))), 1_200)).is_empty());
    let rows = b.rows();
    b.pick_up(2);
    let home = row(&rows, MON, 0).rect;
    assert!(desktop_writes(&b.drop_at((home.right() - 10.0, home.y + 10.0), 1_300)).is_empty());

    let down = b.close(2_000);
    assert_eq!(
        batches(&down),
        1,
        "everything three drags changed lands in one episode: {down:?}"
    );
    assert_eq!(
        focus_targets(&down).len(),
        1,
        "and the real foreground changes exactly once"
    );
}

#[test]
fn the_exit_episode_parks_before_it_places() {
    // The batch's order is a constraint, not a hint: a window leaving for a hidden
    // workspace goes out before the ones taking its place come in.
    let mut b = seeded();
    b.open(1_000);
    let ws1 = row(&b.rows(), MON, 1).rect;
    b.pick_up(1);
    b.drop_at(centre(ws1), 1_100);
    let down = b.close(2_000);
    let batch = down
        .iter()
        .find_map(|i| match i {
            PlacementIntent::Batch(b) => Some(b),
            _ => None,
        })
        .expect("one episode");
    let entries = batch.entries();
    let parking = entries
        .iter()
        .position(|e| !e.target.carries_size())
        .expect("the window that left is parked");
    let entering = entries.iter().position(|e| e.target.carries_size());
    if let Some(entering) = entering {
        assert!(
            parking < entering,
            "parking comes first: {:?}",
            entries.to_vec()
        );
    }
}

// ---------------------------------------------------------------------------------
// The four drop targets, driven through the model
// ---------------------------------------------------------------------------------

#[test]
fn a_seam_between_columns_opens_a_new_column() {
    let mut b = seeded();
    assert_eq!(rect_of(&b, 1).x, 0.0);
    assert_eq!(rect_of(&b, 3).x, 1600.0);
    b.open(1_000);
    let rows = b.rows();
    let first = tile(&rows, WindowId(1));
    // The left third of the leftmost column: a seam before it.
    b.pick_up(3);
    b.drop_at((first.x + first.w / 6.0, centre(first).1), 1_100);
    b.close(2_000);
    assert_eq!(rect_of(&b, 3).x, 0.0, "the dropped window took the head");
    assert_eq!(rect_of(&b, 1).x, 800.0);
    assert_eq!(
        rect_of(&b, 3).w,
        800.0,
        "a column of its own, at its own width - never merged"
    );
}

#[test]
fn a_column_body_merges_by_the_rule_of_thirds() {
    let mut b = seeded();
    b.open(1_000);
    let rows = b.rows();
    b.pick_up(2);
    b.drop_at(centre(tile(&rows, WindowId(1))), 1_100);
    b.close(2_000);
    let (one, two) = (rect_of(&b, 1), rect_of(&b, 2));
    assert_eq!(one.x, two.x, "one column, therefore one x");
    assert_eq!(one.w, two.w, "and one width");
    assert_eq!(one.h, 600.0, "the column's height, split in two");
    assert_eq!(two.y, one.y + 600.0, "and stacked under it");
    assert_eq!(rect_of(&b, 3).x, 800.0, "the strip closed up behind it");
}

#[test]
fn a_foreign_workspace_takes_the_window_and_parks_it() {
    let mut b = seeded();
    b.open(1_000);
    let ws1 = row(&b.rows(), MON, 1).rect;
    b.pick_up(3);
    b.drop_at(centre(ws1), 1_100);
    b.close(2_000);
    assert!(
        matches!(b.placed.get(&WindowId(3)), Some(Target::MoveOnly { .. })),
        "a workspace nobody is looking at is dead-parked: {:?}",
        b.placed.get(&WindowId(3))
    );
    assert_eq!(rect_of(&b, 1).x, 0.0);
    assert_eq!(rect_of(&b, 2).x, 800.0, "the strip it left closed up");
}

#[test]
fn a_foreign_monitor_takes_the_window() {
    let mut b = Bench::two_monitors();
    for (i, x) in [(1u64, 0.0), (2, 900.0)] {
        b.born(i, x, i * 10);
    }
    for i in 1..=2u64 {
        b.lands(i, 100 + i);
    }
    b.open(1_000);
    let rows = b.rows();
    assert!(
        rows.iter().any(|r| r.monitor == MON2),
        "overview is raised on every monitor, even one nothing was ever placed on"
    );
    let other = row(&rows, MON2, 0).rect;
    b.pick_up(2);
    b.drop_at(centre(other), 1_100);
    b.close(2_000);
    assert_eq!(
        rect_of(&b, 2).x,
        WORK2.x,
        "the window is on the other monitor's strip now"
    );
    assert_eq!(rect_of(&b, 1).x, 0.0);
}

#[test]
fn overview_is_raised_on_all_monitors_at_once() {
    let mut b = Bench::two_monitors();
    b.born(1, 0.0, 10);
    b.lands(1, 20);
    let up = b.open(1_000);
    // Both monitors hear the state change in the same turn, each with its own camera move.
    for m in [MON, MON2] {
        assert!(
            up.iter().any(|i| matches!(i, PlacementIntent::OverviewOpen { monitor, .. } if *monitor == m)),
            "{m:?} opens: {up:?}"
        );
    }
    assert!(raises(&up).is_empty(), "{up:?}");
    let down = b.close(2_000);
    for m in [MON, MON2] {
        assert!(down.contains(&PlacementIntent::Overview {
            monitor: m,
            up: false
        }));
    }
}

// ---------------------------------------------------------------------------------
// The gesture: windows only, and a list that stands still
// ---------------------------------------------------------------------------------

#[test]
fn a_drag_moves_a_window_and_never_its_column() {
    // Two windows in one column. Taking one takes exactly one.
    let mut b = seeded();
    b.open(1_000);
    let rows = b.rows();
    b.pick_up(2);
    b.drop_at(centre(tile(&rows, WindowId(1))), 1_100);
    b.close(2_000);
    assert_eq!(rect_of(&b, 1).x, rect_of(&b, 2).x, "1 and 2 share a column");

    b.open(3_000);
    let rows = b.rows();
    let ws1 = row(&rows, MON, 1).rect;
    b.pick_up(2);
    b.drop_at(centre(ws1), 3_100);
    b.close(4_000);
    assert!(
        matches!(b.placed.get(&WindowId(2)), Some(Target::MoveOnly { .. })),
        "the one window travelled"
    );
    assert_eq!(
        rect_of(&b, 1),
        Rect::new(0.0, 0.0, 800.0, 1200.0),
        "and the one left behind has the whole column back"
    );
}

#[test]
fn the_workspace_list_rearranges_only_on_the_drop() {
    let mut b = Bench::new();
    b.born(1, 0.0, 10);
    b.lands(1, 20);
    b.open(1_000);
    let before = b.rows().len();
    assert_eq!(before, 10, "the ten, the first of them occupied");

    // The lift empties workspace 0. The list must not move: the row the user is
    // aiming at cannot be allowed to vanish at the moment they aim. Since ADR 0003 this
    // holds trivially - nothing is born and nothing dies at all - but the assertion is
    // what would catch a future rearrangement, so it stays.
    b.pick_up(1);
    let during = b.rows();
    assert_eq!(during.len(), before, "no row is born and none dies mid-gesture");
    assert!(
        during[0].columns.is_empty(),
        "the emptied workspace stays a visible, empty row"
    );

    // And it is still a valid target: dropping back on it puts the window home.
    b.drop_at(centre(during[0].rect), 1_100);
    assert_eq!(b.rows().len(), 10);
    assert_eq!(b.rows()[0].columns.len(), 1, "the window came back");

    // Now drop it one row down. The list does **not** rearrange, before the drop or
    // after it: the row that took the window was already there and so was every row
    // below it.
    let rows = b.rows();
    b.pick_up(1);
    b.drop_at(centre(row(&rows, MON, 1).rect), 1_200);
    assert_eq!(
        b.rows().len(),
        10,
        "no workspace is born under the one that took the window"
    );
    assert_eq!(
        b.rows()[1].columns.len(),
        1,
        "and the window is on the row it was dropped on"
    );
    b.close(2_000);
}

#[test]
fn a_drop_on_nothing_puts_the_window_back_where_it_was_lifted_from() {
    let mut b = seeded();
    let before: BTreeMap<_, _> = b.placed.clone();
    b.open(1_000);
    b.pick_up(2);
    // Below every row there is nothing at all.
    b.drop_at((100.0, 5_000.0), 1_100);
    let down = b.close(2_000);
    assert_eq!(
        batches(&down),
        0,
        "an abandoned gesture leaves nothing to write: {down:?}"
    );
    assert_eq!(b.placed, before, "and the desktop is untouched");
}

#[test]
fn a_session_that_closes_with_a_window_in_hand_does_not_lose_it() {
    let mut b = seeded();
    let before = b.placed.clone();
    b.open(1_000);
    b.pick_up(2);
    let down = b.close(2_000);
    assert_eq!(batches(&down), 0);
    assert_eq!(b.placed, before, "the window is exactly where it was");
}

#[test]
fn keyboard_verbs_inside_overview_change_the_model_and_not_the_foreground() {
    // Overview draws the model; it does not drive it differently. The verbs work, but
    // the real Win32 foreground moves once, at closing, and never before.
    let mut b = seeded();
    b.open(1_000);
    for step in 0..2 {
        let out = b.feed(DomainEvent::Key {
            chord: niriwin::model::input::chord(
                niriwin::model::input::WIN,
                niriwin::model::input::VK_RIGHT,
            ),
            at_ms: 1_100 + step,
        });
        assert!(
            desktop_writes(&out).is_empty(),
            "not one intent but the picture's own redraw while open: {out:?}"
        );
    }
    let down = b.close(2_000);
    assert_eq!(batches(&down), 0, "focus moved nothing on the strip");
    assert_eq!(
        focus_targets(&down),
        // The first press claims the fallback column rather than stepping off it, so
        // two presses stand on the second - which is the ordinary rule, unchanged.
        vec![WindowId(2)],
        "one foreground change, and it is where the verbs walked to"
    );
}

// ---------------------------------------------------------------------------------
// Click, and the one foreground change
// ---------------------------------------------------------------------------------

#[test]
fn a_click_on_a_window_focuses_it_and_closes() {
    let mut b = seeded();
    b.open(1_000);
    let at = centre(tile(&b.rows(), WindowId(3)));
    let out = b.click_at(at, 1_100);
    assert!(!b.layout.overview_open(), "the click closed it");
    assert_eq!(
        focus_targets(&out),
        vec![WindowId(3)],
        "exactly one foreground target: {out:?}"
    );
    assert_eq!(batches(&out), 0, "nothing moved - only focus changed");
}

#[test]
fn a_click_on_the_empty_part_of_a_workspace_switches_to_it_and_closes() {
    let mut b = seeded();
    b.open(1_000);
    let ws1 = row(&b.rows(), MON, 1).rect;
    let out = b.click_at(centre(ws1), 1_100);
    let _ = &out;
    assert!(!b.layout.overview_open());
    for i in 1..=3u64 {
        assert!(
            matches!(b.placed.get(&WindowId(i)), Some(Target::MoveOnly { .. })),
            "workspace 1 is on screen now, so every window of 0 is dead-parked"
        );
    }
}

#[test]
fn a_click_outside_every_row_closes_with_no_changes() {
    let mut b = seeded();
    let before = b.placed.clone();
    b.open(1_000);
    let out = b.click_at((100.0, 5_000.0), 1_100);
    assert!(!b.layout.overview_open());
    assert_eq!(batches(&out), 0);
    assert!(focus_targets(&out).is_empty());
    assert_eq!(b.placed, before);
}

// ---------------------------------------------------------------------------------
// Mutual exclusion with the curtain
// ---------------------------------------------------------------------------------

#[test]
fn opening_overview_mid_scroll_lowers_the_curtain_first() {
    let mut b = seeded();
    // A scroll moves the strip, which raises the curtain on this monitor.
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Moved { x: 100.0, y: 100.0 },
        at_ms: 500,
    });
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Wheel { shift: false,
            horizontal: true,
            delta: 1,
        },
        at_ms: 510,
    });
    assert!(b.layout.curtain_up(MON), "the strip is in motion");

    let up = b.open(1_000);
    // The scroll's episode ends before overview's surface goes up: one monitor, one state.
    let lower = at(&up, |i| matches!(i, PlacementIntent::LowerCurtain { .. }));
    let open = at(&up, |i| matches!(i, PlacementIntent::OverviewOpen { .. }));
    assert!(lower < open && open.is_some(), "the scroll comes down before overview goes up: {up:?}");
    assert!(!b.layout.curtain_up(MON));
}

#[test]
fn no_curtain_is_raised_while_overview_is_up() {
    let mut b = seeded();
    b.open(1_000);
    // Once the arriving episode has landed, overview is up *at rest* - and at rest the
    // exclusion is the old one, whole: nothing here raises a curtain again.
    b.curtain_done(1_050);
    assert!(!b.layout.curtain_up(MON));
    let rows = b.rows();
    b.pick_up(3);
    let out = b.drop_at(centre(tile(&rows, WindowId(1))), 1_100);
    assert!(
        desktop_writes(&out).is_empty(),
        "not a curtain, not a batch, not a thing: {out:?}"
    );
    assert!(!b.layout.curtain_up(MON));
}

// ---------------------------------------------------------------------------------
// Arriving and leaving: the transition is a curtain episode (ticket 37)
// ---------------------------------------------------------------------------------

#[test]
fn opening_and_closing_overview_are_one_camera_move_each_not_episodes() {
    let mut b = seeded();
    let real = rect_of(&b, 1);
    let tile1 = tile(&b.rows(), WindowId(1));
    assert_ne!(
        real, tile1,
        "the picture is somewhere else, or there is no flight"
    );

    let up = b.open(1_000);
    assert!(raises(&up).is_empty(), "opening is the closing move backwards, not an episode: {up:?}");
    assert!(up.iter().any(|i| matches!(i, PlacementIntent::OverviewOpen { .. })));
    let _ = (real, tile1);

    let down = b.close(2_000);
    assert!(raises(&down).is_empty(), "closing is one camera move of the surface, not an episode: {down:?}");
    assert!(down.iter().any(|i| matches!(i, PlacementIntent::OverviewClose { .. })));
}

#[test]
fn the_overlay_is_spoken_of_last_arriving_and_first_leaving() {
    // Leaving, the surface goes last, and arriving there is nothing to wait for.
    let mut b = seeded();
    b.open(1_000);

    // Leaving, the surface goes last: it stays while the camera travels and comes down
    // once the move has arrived.
    let leaving = b.close_leaving(2_000);
    let down = |out: &[PlacementIntent]| out.iter().any(|i| matches!(i, PlacementIntent::Overview { up: false, .. }));
    assert!(!down(&leaving) && at(&leaving, |i| matches!(i, PlacementIntent::OverviewClose { .. })).is_some());
    let arrived = b.feed(DomainEvent::OverviewArrived { monitor: MON, at_ms: 2_300 });
    assert!(down(&arrived), "{arrived:?}");
}

#[test]
fn a_session_that_changed_something_lands_one_flight_and_not_two_pictures() {
    // The return flight starts at the tiles; the relayout that follows **retargets** it
    // to what the session actually changed. Both are episodes of this monitor, so the
    // shell keeps the stand-ins it has and aims them again - the desktop write is still
    // the single exit episode, and the picture is still one flight.
    let mut b = seeded();
    b.open(1_000);
    let rows = b.rows();
    b.pick_up(2);
    b.drop_at(centre(row(&rows, MON, 1).rect), 1_100);
    // Where the user last saw them: the picture as it stands after the drop, on the row
    // it was dropped onto - not the row it was lifted from.
    let (tile1, tile2) = (tile(&b.rows(), WindowId(1)), tile(&b.rows(), WindowId(2)));

    let down = b.close(2_000);
    assert_eq!(batches(&down), 1, "one desktop write: {down:?}");
    assert!(
        down.iter().any(|i| matches!(i, PlacementIntent::OverviewClose { monitor, .. } if *monitor == MON)),
        "the surface carries one camera move, no stand-ins fly for overview: {down:?}"
    );
    assert_eq!(
        raises(&down).iter().filter(|(_, _, m)| *m == Motion::Overview).count(),
        0,
        "going in is no curtain episode"
    );
    let _ = (tile1, tile2);
}

// ------------------------------------------------------------------- the drag marker
//
// Where the hint is drawn is the model's answer, not the overlay's: the strip's one hint function
// (tests in tests/overview_hint.rs) runs over the same drop `resolve` does, so the hint shown during
// a drag and the landing can never disagree. The overlay only turns the answer into a window.

fn marker_row(workspace: usize, columns: Vec<Cell>) -> Row {
    Row {
        monitor: MonitorId(1),
        workspace,
        number: workspace + 1,
        name: None,
        rect: Rect::new(0.0, workspace as f64 * 100.0, 600.0, 100.0),
        view: Rect::new(0.0, workspace as f64 * 100.0, 600.0, 100.0),
        columns,
        pan: 0.0,
        floats: Vec::new(),
        selected: false,
        focus: None,
    }
}

fn marker_cell(x: f64, w: f64) -> Cell {
    Cell {
        rect: Rect::new(x, 0.0, w, 100.0),
        tabs: 0,
        tiles: vec![Tile {
            id: WindowId(1),
            rect: Rect::new(x, 0.0, w, 100.0),
            full: Rect::new(x, 0.0, w, 100.0),
        }],
        plate: Rect::new(x, 0.0, w, PLATE_H),
        head: Some(WindowId(1)),
        name: None,
    }
}

/// The union of a monitor's rows is its work area - the number the overlay is sized
/// to, arrived at from the picture instead of asked of Win32 a second time.
#[test]
fn the_overlay_is_the_union_of_its_rows() {
    let rows = [marker_row(0, Vec::new()), marker_row(1, Vec::new()), marker_row(2, Vec::new())];
    assert_eq!(
        rows.iter().map(|r| r.rect).reduce(Rect::union),
        Some(Rect::new(0.0, 0.0, 600.0, 300.0))
    );
    assert_eq!([].iter().copied().reduce(Rect::union), None::<Rect>);
}

// ---------------------------------------------------------------------------------
// A tabbed column's tile: the count that makes a hidden tab visible somewhere
// ---------------------------------------------------------------------------------

#[test]
fn the_tile_of_a_tabbed_column_carries_its_tab_count() {
    let mut b = seeded();
    // Two windows into one column, and that column tabbed. Overview shows exactly the
    // visible tab, so without a count this picture would be a column of one.
    // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
    b.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 210 });
    b.press_action(Action::ConsumeOrExpelWindowLeft, 210);
    b.press_action(Action::ToggleTabbed, 220);
    for i in 1..=3u64 {
        b.lands(i, 300 + i);
    }

    let rows = b.rows();
    let home = rows.iter().find(|r| r.workspace == 0).expect("a home row");
    let tabbed = home
        .columns
        .iter()
        .find(|c| c.tabs > 0)
        .expect("the tabbed column names itself on its tile");
    assert_eq!(tabbed.tabs, 2, "the count is the whole column, not what it hides");
    assert_eq!(
        tabbed.tiles.len(),
        1,
        "and the picture is still what is on screen: one tab, one thumbnail"
    );
    assert!(
        home.columns.iter().filter(|c| c.tabs > 0).count() == 1
            && home.columns.iter().any(|c| c.tabs == 0),
        "a column that is not tabbed has no tabs, and says so with a zero"
    );
}

#[test]
fn the_tab_count_travels_through_the_scaling_untouched() {
    // A count is not a length: the rows scale by `1 / rows` and the tiles with them,
    // and the number of tabs is the same number at any scale.
    let column = |tabs: usize| StripColumn {
        x: 0.0,
        w: 300.0,
        windows: vec![(WindowId(1), 0.0, 600.0)],
        tabs,
        head: Some(WindowId(1)),
        name: None,
    };
    let rows = overview::rows(
        MON,
        Rect::new(0.0, 0.0, 900.0, 600.0),
        &[vec![column(3)], vec![column(0)]],
    );
    assert_eq!(rows[0].columns[0].tabs, 3);
    assert_eq!(rows[1].columns[0].tabs, 0);
    assert!(rows[0].columns[0].rect.h < 600.0, "the picture did scale");
}

// ---------------------------------------------------------------------------------
// The plate (ticket 1): a band the tiles never occupy, and the handle it hands to
// the column drag that follows.
// ---------------------------------------------------------------------------------

#[test]
fn every_cell_carries_a_plate_across_its_full_width_at_its_top() {
    let rows = one_column(300.0);
    let row = &rows[0];
    let cell = &row.columns[0];
    assert_eq!(cell.plate.x, cell.rect.x);
    assert_eq!(cell.plate.w, cell.rect.w);
    assert_eq!(cell.plate.y, row.rect.y);
    assert_eq!(cell.plate.h, PLATE_H);
}

#[test]
fn the_tiles_start_below_the_plate_and_never_under_it() {
    let rows = one_column(300.0);
    let row = &rows[0];
    let tile = &row.columns[0].tiles[0];
    assert_eq!(tile.rect.y, row.rect.y + PLATE_H, "the actual number, not the plate's own field");
}

#[test]
fn a_column_keeps_its_shape_when_the_plate_takes_its_band() {
    // A 2:1 column, drawn at two different row counts - the plate eats a different
    // slice of `row_h` each time, so this only holds if x and y still share one scale.
    let column = || StripColumn {
        x: 0.0,
        w: 200.0,
        windows: vec![(WindowId(1), 0.0, 100.0)],
        tabs: 0,
        head: Some(WindowId(1)),
        name: None,
    };
    let work = Rect::new(0.0, 0.0, 900.0, 600.0);
    let one_row = overview::rows(MON, work, &[vec![column()]]);
    let two_rows = overview::rows(MON, work, &[vec![column()], vec![column()]]);
    let aspect = |rows: &[Row]| {
        let t = rows[0].columns[0].tiles[0].rect;
        t.w / t.h
    };
    assert_eq!(aspect(&one_row), aspect(&two_rows));
}

#[test]
fn a_row_too_short_for_a_plate_draws_no_tiles_rather_than_negative_ones() {
    let rows = overview::rows(
        MON,
        Rect::new(0.0, 0.0, 900.0, 10.0),
        &[vec![StripColumn {
            x: 0.0,
            w: 300.0,
            windows: vec![(WindowId(1), 0.0, 10.0)],
            tabs: 0,
            head: Some(WindowId(1)),
            name: None,
        }]],
    );
    let cell = &rows[0].columns[0];
    assert!(
        cell.tiles.iter().all(|t| t.rect.h >= 0.0),
        "no tile drawn with a negative height: {:?}",
        cell.tiles
    );
}

#[test]
fn the_plate_names_the_columns_own_name_before_the_window_title() {
    let named = overview::rows(
        MON,
        Rect::new(0.0, 0.0, 900.0, 600.0),
        &[vec![StripColumn {
            x: 0.0,
            w: 300.0,
            windows: vec![(WindowId(1), 0.0, 600.0)],
            tabs: 0,
            head: Some(WindowId(1)),
            name: Some("Alpha".to_string()),
        }]],
    );
    assert_eq!(named[0].columns[0].name, Some("Alpha".to_string()));

    let anonymous = overview::rows(
        MON,
        Rect::new(0.0, 0.0, 900.0, 600.0),
        &[vec![StripColumn {
            x: 0.0,
            w: 300.0,
            windows: vec![(WindowId(2), 0.0, 600.0)],
            tabs: 0,
            head: Some(WindowId(2)),
            name: None,
        }]],
    );
    let cell = &anonymous[0].columns[0];
    assert_eq!(cell.name, None);
    assert_eq!(
        cell.head,
        Some(WindowId(2)),
        "with no name of its own, the shell resolves the title from the head"
    );
}

#[test]
fn a_point_on_a_plate_is_that_column_and_a_point_below_it_is_not() {
    let rows = one_column(300.0);
    let cell = &rows[0].columns[0];
    let x = cell.rect.x + cell.rect.w / 2.0;
    let on_plate = (x, cell.plate.y + PLATE_H / 2.0);
    assert_eq!(
        overview::plate_at(&rows, on_plate),
        Some((MON, 0, 0)),
        "a point in the band is that column's plate"
    );

    let below_plate = (x, cell.plate.y + PLATE_H);
    assert_eq!(
        overview::plate_at(&rows, below_plate),
        None,
        "one pixel below the band is not the plate"
    );
    assert_eq!(
        overview::window_at(&rows, below_plate),
        Some(WindowId(1)),
        "and it is the tile that answers there instead"
    );
}

// ---------------------------------------------------------------------------------
// The gesture machine (ticket 3): the threshold, the click, the drop
// ---------------------------------------------------------------------------------

#[test]
fn a_press_that_never_travels_past_the_threshold_is_a_click() {
    let mut b = seeded();
    b.open(1_000);
    let at = centre(tile(&b.rows(), WindowId(3)));

    b.overlay(PointerPhase::Down, at, 1_050);
    // Exactly the threshold is not past it: a hand resting on a button moves this far.
    let travelled = b.overlay(PointerPhase::Moved, (at.0 + DRAG_PX - 1.0, at.1), 1_060);
    assert!(
        travelled.is_empty(),
        "nothing is lifted below the threshold: {travelled:?}"
    );

    let out = b.overlay(PointerPhase::Up, at, 1_100);
    assert!(!b.layout.overview_open(), "so the release was a click");
    assert_eq!(focus_targets(&out), vec![WindowId(3)]);
}

#[test]
fn a_press_over_empty_space_lifts_nothing_however_far_it_travels() {
    let mut b = seeded();
    b.open(1_000);
    // The empty part of the second row: a workspace with nothing standing on it.
    let empty = centre(row(&b.rows(), MON, 1).rect);
    let before = b.rows();

    b.overlay(PointerPhase::Down, empty, 1_050);
    b.overlay(PointerPhase::Moved, (empty.0 + 400.0, empty.1), 1_060);
    assert_eq!(b.rows(), before, "nothing came out of its column, and an empty row has nothing to pan");

    // Travelling made it a pan (ticket 06): the release is no click, overview stays up.
    b.overlay(PointerPhase::Up, empty, 1_100);
    assert!(b.layout.overview_open());
}

#[test]
fn a_press_that_travels_lifts_the_window_it_came_down_on_and_the_drop_lands_it() {
    let mut b = seeded();
    b.open(1_000);
    let rows = b.rows();
    let at = centre(tile(&rows, WindowId(3)));
    let ws1 = centre(row(&rows, MON, 1).rect);

    b.overlay(PointerPhase::Down, at, 1_050);
    let lifted = b.overlay(PointerPhase::Moved, (at.0 + LIFT_PX + 1.0, at.1), 1_060);
    let _ = &lifted;
    assert!(
        tile_of(&b.rows(), WindowId(3)).is_none(),
        "the window is out of its column while it is in hand"
    );

    b.drop_at(ws1, 1_100);
    // It landed on the workspace it was dropped on, and the picture says so.
    let rows = b.rows();
    assert!(
        row(&rows, MON, 1)
            .columns
            .iter()
            .any(|c| c.tiles.iter().any(|t| t.id == WindowId(3))),
        "the drop landed the window in the row it was released over: {rows:?}"
    );
}

/// The tile of `id`, or `None` while it is in somebody's hand.
fn tile_of(rows: &[Row], id: WindowId) -> Option<Rect> {
    rows.iter()
        .flat_map(|r| r.columns.iter().flat_map(|c| c.tiles.iter()))
        .find(|t| t.id == id)
        .map(|t| t.rect)
}

// ---------------------------------------------------------------------------------
// A column has a handle too (ticket 3): the plate, whole, and the seam it lands at
// ---------------------------------------------------------------------------------

const TERM: &str = r"C:\Windows\System32\term.exe";
const NOTEPAD: &str = r"C:\Windows\notepad.exe";

/// A named column - two unrelated programs, one rule's name, and the only route to a
/// name a column ever has (ticket 23): a test never pokes one in directly.
const NAMED_WORK: &str = r#"
    [[column]]
    name = "work"

    [[window-rule]]
    open-in-column = "work"
    match = { exe-ends-with = "term.exe" }

    [[window-rule]]
    open-in-column = "work"
    match = { exe-ends-with = "notepad.exe" }
    "#;

fn ident(exe: &str) -> Identity {
    Identity {
        class: None,
        exe: Some(exe.to_string()),
        title: None,
    }
}

#[test]
fn a_press_on_a_plate_that_travels_takes_the_whole_column() {
    let mut b = seeded();
    b.open(1_000);
    b.pick_up_plate(1);
    let rows = b.rows();
    assert_eq!(
        row(&rows, MON, 0).columns.len(),
        2,
        "the column left its strip whole: {rows:?}"
    );
    assert!(
        tile_of(&rows, WindowId(1)).is_none(),
        "and its window left with it"
    );
}

#[test]
fn a_press_on_a_plate_that_does_not_travel_focuses_that_columns_window_and_closes() {
    // R-05: a click on a plate lands where a click on that column's own tile lands.
    let mut b = seeded();
    b.open(1_000);
    let at = centre(plate(&b.rows(), WindowId(1)));
    b.overlay(PointerPhase::Down, at, 1_050);
    let out = b.overlay(PointerPhase::Up, at, 1_100);
    assert!(!b.layout.overview_open(), "the click closed it");
    assert_eq!(
        focus_targets(&out),
        vec![WindowId(1)],
        "the column's own focused window, not the bare workspace: {out:?}"
    );
}

#[test]
fn a_column_dropped_at_a_seam_keeps_its_windows_their_order_its_width_and_its_name() {
    let mut b = Bench::new();
    b.configure(NAMED_WORK);
    b.born_as(10, 0.0, ident(TERM), 10);
    b.lands(10, 15);
    b.born_as(11, 900.0, ident(NOTEPAD), 20);
    b.lands(11, 25);
    // A distinct width, so the round trip proves something: a fresh column's default
    // would look unchanged whether or not it survived the drag at all. Set while the
    // named column is the focused one, which it is until a third window is born.
    b.press_action(Action::WidthWider, 26);
    // And a plain second column beside it, so the strip is not lending the named one
    // the whole width for being alone - a loan `width_when_alone` would hand back on
    // both sides of the drag, leaving the assertion below true and meaningless.
    b.born(12, 1800.0, 30);
    b.lands(12, 35);
    let before_w = rect_of(&b, 10).w;
    assert_eq!(rect_of(&b, 11).w, before_w, "one column, therefore one width");

    b.open(1_000);
    // By the plate, which names the column's *focused* window - window 11 here, since
    // opening it focused it. The handle belongs to the column, not to any one window.
    let head = row(&b.rows(), MON, 0).columns[0]
        .head
        .expect("a column with windows names one of them on its plate");
    // To the far end of its own row, past the plain column: the same strip, so the
    // landing is really placed and its width can be read off the desktop rather than
    // inferred from a picture.
    let home = row(&b.rows(), MON, 0);
    let far = (home.rect.right() - 1.0, home.rect.y + home.rect.h / 2.0);
    b.pick_up_plate(head.0);
    b.drop_at(far, 1_100);
    b.close(2_000);

    let landed = row(&b.rows(), MON, 0);
    let cell = landed
        .columns
        .iter()
        .find(|c| c.name.as_deref() == Some("work"))
        .unwrap_or_else(|| panic!("the named column survived the drag: {landed:?}"));
    assert_eq!(
        cell.tiles.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![WindowId(10), WindowId(11)],
        "the windows kept their order"
    );
    assert_eq!(rect_of(&b, 10).w, before_w, "and its width");
    assert_eq!(
        landed.columns.last().map(|c| c.name.as_deref()),
        Some(Some("work")),
        "and it went to the end of the strip, where it was dropped: {landed:?}"
    );
}

#[test]
fn a_tabbed_column_dragged_whole_is_still_tabbed_when_it_lands() {
    let mut b = seeded();
    // Windows 1 and 2 merge into one column and go tabbed; window 3 stands alone.
    // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
    b.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 210 });
    b.press_action(Action::ConsumeOrExpelWindowLeft, 210);
    b.press_action(Action::ToggleTabbed, 220);
    for i in 1..=3u64 {
        b.lands(i, 300 + i);
    }

    b.open(1_000);
    let head = row(&b.rows(), MON, 0).columns[0]
        .head
        .expect("a tabbed column names its visible tab on the plate");
    b.pick_up_plate(head.0);
    let ws1 = row(&b.rows(), MON, 1).rect;
    b.drop_at(centre(ws1), 1_100);
    b.close(2_000);

    let landed = row(&b.rows(), MON, 1);
    assert_eq!(landed.columns.len(), 1);
    assert_eq!(landed.columns[0].tabs, 2, "still tabbed, and the same depth: {landed:?}");
}

#[test]
fn a_column_can_be_dropped_on_another_workspace_of_the_same_monitor() {
    let mut b = seeded();
    b.open(1_000);
    let ws1 = row(&b.rows(), MON, 1).rect;
    b.pick_up_plate(3);
    b.drop_at(centre(ws1), 1_100);
    b.close(2_000);
    assert!(
        matches!(b.placed.get(&WindowId(3)), Some(Target::MoveOnly { .. })),
        "workspace 1 is not the one on screen"
    );
    let landed = row(&b.rows(), MON, 1);
    assert_eq!(landed.columns.len(), 1);
    assert_eq!(landed.columns[0].head, Some(WindowId(3)));
}

#[test]
fn a_column_can_be_dropped_on_another_monitor() {
    let mut b = Bench::two_monitors();
    for (i, x) in [(1u64, 0.0), (2, 900.0), (3, 1800.0)] {
        b.born(i, x, i * 10);
    }
    for i in 1..=3u64 {
        b.lands(i, 100 + i);
    }
    // A window on MON2's own active workspace, so a second, empty one exists below it -
    // the row the tab strip can never aim at, since it only ever draws the active one.
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(9, WS_THICKFRAME | WS_CAPTION),
        frame: Rect::new(2500.0, 100.0, 800.0, 600.0),
        minimized: false,
        monitor: MON2,
        at_ms: 5,
    });
    b.lands(9, 6);

    b.open(1_000);
    let target = row(&b.rows(), MON2, 1).rect;
    b.pick_up_plate(3);
    b.drop_at(centre(target), 1_100);
    b.close(2_000);

    assert_eq!(
        row(&b.rows(), MON2, 1).columns[0].head,
        Some(WindowId(3)),
        "landed on the row the strip could never have shown"
    );
    assert!(
        row(&b.rows(), MON, 0)
            .columns
            .iter()
            .all(|c| c.head != Some(WindowId(3))),
        "and it is not on the monitor it came from any more"
    );
    // No rectangle to check: workspace 1 is not the one MON2 is showing, so the window
    // it now belongs to is parked rather than placed. That it is parked *at all* is the
    // proof it crossed - a window on its own monitor's active workspace never is.
    assert!(
        matches!(b.placed.get(&WindowId(3)), Some(Target::MoveOnly { .. })),
        "parked on the foreign monitor's hidden workspace: {:?}",
        b.placed.get(&WindowId(3))
    );
}

#[test]
fn a_column_dropped_outside_every_row_goes_back_where_it_was_lifted_from() {
    let mut b = seeded();
    let before = b.placed.clone();
    b.open(1_000);
    b.pick_up_plate(2);
    // Below every row there is nothing at all.
    b.drop_at((100.0, 5_000.0), 1_100);
    let down = b.close(2_000);
    assert_eq!(
        batches(&down),
        0,
        "an abandoned column drag leaves nothing to write: {down:?}"
    );
    assert_eq!(b.placed, before, "and the desktop is untouched");
}

#[test]
fn a_session_that_closes_with_a_column_in_hand_puts_it_back() {
    let mut b = seeded();
    let before = b.placed.clone();
    b.open(1_000);
    b.pick_up_plate(2);
    let down = b.close(2_000);
    assert_eq!(batches(&down), 0);
    assert_eq!(b.placed, before, "the column is exactly where it was");
}

#[test]
fn esc_during_a_column_drag_cancels_it_and_leaves_overview_open() {
    let mut b = seeded();
    let before = b.placed.clone();
    b.open(1_000);
    b.pick_up_plate(2);
    assert!(
        row(&b.rows(), MON, 0).columns.iter().all(|c| c.head != Some(WindowId(2))),
        "in hand"
    );

    let out = b.feed(DomainEvent::Key {
        chord: chord(0, VK_ESCAPE),
        at_ms: 1_100,
    });
    assert!(b.layout.overview_open(), "the drag was cancelled, not the session");
    assert!(
        row(&b.rows(), MON, 0).columns.iter().any(|c| c.head == Some(WindowId(2))),
        "and the column is back: {:?}",
        b.rows()
    );
    assert_eq!(b.placed, before, "nothing reached the desktop");
    let _ = out;
}

#[test]
fn esc_with_nothing_in_hand_still_closes_overview() {
    let mut b = seeded();
    b.open(1_000);
    assert!(b.layout.overview_open());
    b.feed(DomainEvent::Key {
        chord: chord(0, VK_ESCAPE),
        at_ms: 1_100,
    });
    assert!(
        !b.layout.overview_open(),
        "with nothing to give back, Esc still closes the session"
    );
}

#[test]
fn the_release_after_an_escape_does_nothing_at_all() {
    // R-12a: `Esc` cancels the drag while the button is still down, so the release
    // that eventually arrives is neither a drop nor a click - it answers a press that
    // has already been dealt with.
    let mut b = seeded();
    b.open(1_000);
    b.pick_up_plate(2);
    b.feed(DomainEvent::Key {
        chord: chord(0, VK_ESCAPE),
        at_ms: 1_100,
    });
    assert!(b.layout.overview_open());
    assert!(row(&b.rows(), MON, 0).columns.iter().any(|c| c.head == Some(WindowId(2))));

    // **The move that used to hide the defect.** The button is still down and the
    // cursor is already far past the threshold, so a gesture that merely stopped
    // holding walks into the lift branch again here and picks the column up with no
    // press at all. Sending nothing between `Esc` and the release is the one ordering
    // under which that is invisible.
    let at = centre(row(&b.rows(), MON, 0).rect);
    b.overlay(PointerPhase::Moved, at, 1_120);
    assert!(
        row(&b.rows(), MON, 0).columns.iter().any(|c| c.head == Some(WindowId(2))),
        "a spent press lifts nothing, however far the pointer travels afterwards"
    );
    let up = b.overlay(PointerPhase::Up, at, 1_150);
    assert!(b.layout.overview_open(), "the stray release did not close it");
    assert!(focus_targets(&up).is_empty(), "and named no focus: {up:?}");
    assert!(
        row(&b.rows(), MON, 0).columns.iter().any(|c| c.head == Some(WindowId(2))),
        "the column is still exactly where Esc put it back"
    );
}

/// Two candidates of very different width - the case a midpoint rule gets wrong, and
/// the nearest-landing rule does not.
fn two_columns(narrow: f64, wide: f64) -> Vec<Row> {
    vec![marker_row(
        0,
        vec![marker_cell(0.0, narrow), marker_cell(narrow, wide)],
    )]
}

#[test]
fn the_seam_is_the_nearest_landing_and_not_the_nearest_boundary() {
    // Candidates: 0 (seam 0), 100 (seam 1), 600 (seam 2, the wide column's own right
    // edge). A midpoint rule over 100 and 500-wide columns would put its one boundary
    // at 350, nowhere near either real candidate; the nearest-landing rule always
    // answers with whichever candidate the point is actually closest to.
    let rows = two_columns(100.0, 500.0);
    assert_eq!(overview::seam_for_column(&rows, MonitorId(1), 0, 40.0), Some(0));
    assert_eq!(overview::seam_for_column(&rows, MonitorId(1), 0, 60.0), Some(1));
    assert_eq!(overview::seam_for_column(&rows, MonitorId(1), 0, 340.0), Some(1));
    assert_eq!(overview::seam_for_column(&rows, MonitorId(1), 0, 360.0), Some(2));
}

#[test]
fn the_seam_holds_until_the_pointer_has_travelled_the_threshold() {
    // **Written to be able to fail.** The first version moved `MOVE_PX - 1` from the
    // press and asserted the answer had not changed - which it could not have, since
    // the nearest candidate cannot change over fifteen pixels when columns are hundreds
    // of pixels wide. It passed with the whole threshold deleted.
    //
    // This one finds the boundary first: walk right until the hole moves, which is the
    // moment a new seam is accepted. One pixel back is on the *other* side of that
    // boundary, so a rule with no memory of where it last answered would answer the old
    // seam again at once. It must not - and past `HOLD_PX` (map decision 10: a column carry holds like a window's) it must.
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (home.rect.x + 1.0, y), 1_050);
    let before = seam_at(&b);

    let mut boundary = None;
    for i in 1..=2_000u64 {
        b.overlay(PointerPhase::Moved, (i as f64, y), 1_100 + i);
        if seam_at(&b) != before {
            boundary = Some(i as f64);
            break;
        }
    }
    let x = boundary.expect("walking right moves the hole at some point");
    let accepted = seam_at(&b);
    assert_ne!(accepted, before, "the walk really did change the answer");

    b.overlay(PointerPhase::Moved, (x - 1.0, y), 5_000);
    assert_eq!(
        seam_at(&b),
        accepted,
        "one pixel back over the boundary is not a new answer - the seam was earned \
         right here, and the threshold is travel since that, not distance to an edge"
    );

    b.overlay(PointerPhase::Moved, (x - overview::HOLD_PX - 2.0, y), 5_100);
    assert_eq!(
        seam_at(&b),
        before,
        "and past the threshold it answers again"
    );
}

#[test]
fn entering_a_new_row_answers_at_once_and_does_not_wait_for_the_threshold() {
    // R-08's reset. A threshold earned in one row must not hold the answer back at the
    // door of the next, or crossing into a workspace would need a shove to register.
    let mut b = seeded();
    b.open(1_000);
    let press = centre(plate(&b.rows(), WindowId(1)));
    b.overlay(PointerPhase::Down, press, 1_000);
    b.overlay(PointerPhase::Moved, (press.0 + DRAG_PX + 1.0, press.1), 1_010);
    assert!(
        row(&b.rows(), MON, 1).columns.is_empty(),
        "the row below starts empty"
    );

    // One pixel into the row below - far less than the threshold - and it answers.
    let below = row(&b.rows(), MON, 1).rect;
    b.overlay(PointerPhase::Moved, (press.0, below.y + 1.0), 1_020);
    b.overlay(PointerPhase::Up, (press.0, below.y + 1.0), 1_030);
    b.close(2_000);
    assert_eq!(
        row(&b.rows(), MON, 1).columns.len(),
        1,
        "the column went to the row the pointer had only just entered"
    );
}

#[test]
fn no_placement_intent_leaves_the_model_however_many_columns_are_dragged() {
    // R-19, extending `any_sequence_of_drags_emits_zero_intents_and_exit_emits_exactly_one_episode`
    // with a column among the drags rather than windows only.
    let mut b = seeded();
    b.open(1_000);
    let ws1 = row(&b.rows(), MON, 1).rect;

    b.pick_up(3);
    assert!(
        desktop_writes(&b.drop_at(centre(ws1), 1_100)).is_empty(),
        "a window drop writes nothing to the desktop"
    );
    let home = row(&b.rows(), MON, 0).rect;
    b.pick_up_plate(1);
    assert!(
        desktop_writes(&b.drop_at((home.right() - 10.0, home.y + 10.0), 1_200)).is_empty(),
        "and neither does a column drop"
    );

    let down = b.close(2_000);
    assert_eq!(
        batches(&down),
        1,
        "everything the two drags changed lands in one episode: {down:?}"
    );
    assert_eq!(
        focus_targets(&down).len(),
        1,
        "and the real foreground changes exactly once"
    );
}

// ---------------------------------------------------------------------------------
// The gap the others make (ticket 4)
// ---------------------------------------------------------------------------------

/// **Which seam the drag is aimed at**, read off the published insert hint: the number of
/// columns standing left of the hint's left edge (map decision 5: the hint is the new column's own
/// rectangle, not a bar centred on the gap). The hint is the only thing that shows it.
fn seam_at(b: &Bench) -> Option<usize> {
    let hint = b.hint?;
    Some(row(&b.rows(), MON, 0).columns.iter().filter(|c| c.rect.x < hint.x - 0.5).count())
}

/// The width the picture drew a column at, before anything was lifted out of it.
fn drawn_width(b: &Bench, id: u64) -> f64 {
    plate(&b.rows(), WindowId(id)).w
}

#[test]
fn the_gap_never_reaches_the_rule_that_decides_where_the_gap_goes() {
    // The feedback loop every reorder implementation eventually hits: the hole moves
    // the columns, the moved columns decide where the hole goes, and the answer
    // oscillates on a boundary. It cannot happen here, because the rule is resolved
    // against the strip *without* the hole - and the proof is that sweeping the cursor
    // one way only ever moves the seam one way.
    let mut b = seeded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let (y, x0, x1) = (
        home.rect.y + home.rect.h / 2.0,
        home.rect.x + 1.0,
        home.rect.right() - 1.0,
    );
    b.pick_up_plate(2);

    let mut seen = Vec::new();
    let steps = 120;
    for i in 0..=steps {
        let x = x0 + (x1 - x0) * (i as f64 / steps as f64);
        b.overlay(PointerPhase::Moved, (x, y), 1_100 + i as u64);
        // Only while the hole is one the picture can point at: past the last column it
        // moves nobody, and reading a number out of that would be reading the helper's
        // own silence.
        match seam_at(&b) {
            Some(k) => seen.push(k),
            None => break,
        }
    }
    assert!(
        seen.windows(2).all(|p| p[1] >= p[0]),
        "the seam only ever travels the way the cursor does: {seen:?}"
    );
    assert!(
        seen.first() < seen.last(),
        "and it really did travel, or the assertion above proves nothing: {seen:?}"
    );
}

/// Window 1 seated alone on workspace 1, window 2 picked up from workspace 0.
fn window_in_hand_over_a_seeded_second_row() -> (Bench, Row, f64) {
    let mut b = seeded();
    b.open(1_000);
    let ws1 = row(&b.rows(), MON, 1);
    b.pick_up(1);
    b.drop_at(centre(ws1.rect), 1_100);
    let w = drawn_width(&b, 2);
    b.pick_up(2);
    let ws1 = row(&b.rows(), MON, 1);
    (b, ws1, w)
}

#[test]
fn a_window_over_another_workspaces_seam_parts_nobody() {
    let (mut b, ws1, w) = window_in_hand_over_a_seeded_second_row();
    let before = ws1.columns[0].rect.x;
    let _ = w;
    let out = b.overlay(PointerPhase::Moved, (ws1.rect.x + 1.0, centre(ws1.rect).1), 1_200);

    let after = row(&b.rows(), MON, 1);
    assert_eq!(after.columns[0].rect.x, before, "neighbours stay where they are");
    assert!(marker_rect(&out).is_some(), "the seam shows the insert hint: {out:?}");
}

#[test]
fn a_window_over_a_column_body_merges_with_no_gap() {
    let mut b = seeded();
    b.open(1_000);
    b.pick_up(1);
    let rows = b.rows();
    let target = centre(row(&rows, MON, 0).columns[0].rect);
    // Map decision 10: the lift already holds this join, so a move within the hold repeats the marker
    // and publishes nothing; come from a seam to see the join published.
    b.overlay(PointerPhase::Moved, (row(&rows, MON, 0).rect.x + 1.0, target.1), 1_150);
    let out = b.overlay(PointerPhase::Moved, target, 1_200);

    assert!(marker_rect(&out).is_some(), "a join shows the insert hint: {out:?}");
}

// ---------------------------------------------------------------------------------
// The column in the hand (ticket 4)
// ---------------------------------------------------------------------------------

/// The column thumbnail a turn published, if any: `(from, w, h, grip, opacity, parts)`.
/// Map decision 16: a column in hand is the strip's drag thumbnail in the overlay hint list.
fn thumb_of(out: &[PlacementIntent]) -> Option<(Rect, f64, f64, (f64, f64), f64, usize)> {
    out.iter().find_map(|i| match i {
        PlacementIntent::Overlay { hints, .. } => hints.iter().find_map(|h| match h {
            OverlayHint::DragThumbnail { from, w, h, grip, opacity, parts, .. } => Some((*from, *w, *h, *grip, *opacity, parts.len())),
            _ => None,
        }),
        _ => None,
    })
}

/// Lift the column of window 2 by `press` and return what the lift published.
fn lift_column_at(b: &mut Bench, press: (f64, f64)) -> Vec<PlacementIntent> {
    b.overlay(PointerPhase::Down, press, 1_000);
    b.overlay(PointerPhase::Moved, (press.0 + LIFT_PX + 1.0, press.1), 1_010)
}

#[test]
fn the_tile_in_hand_is_published_at_nine_tenths_opacity() {
    // Map decision 16: the column's thumbnail wears the strip's drag opacity, not the old 0.75.
    let mut b = seeded();
    b.open(1_000);
    let cell = plate(&b.rows(), WindowId(2));
    let out = lift_column_at(&mut b, centre(cell));
    assert_eq!(thumb_of(&out).expect("a column in hand is drawn").4, 0.9);
}

#[test]
fn the_thumbnail_keeps_the_grabbed_point_under_the_cursor() {
    // Map decision 16 (was R-13): the grip is the press point on the column's box, so a column grabbed by
    // its right-hand end does not leap under the pointer the moment it lifts.
    let mut b = seeded();
    b.open(1_000);
    let cell = plate(&b.rows(), WindowId(2));
    let press = (cell.right() - 2.0, cell.y + cell.h / 2.0);
    let out = lift_column_at(&mut b, press);
    let (from, _, _, grip, ..) = thumb_of(&out).expect("a column in hand is drawn");
    let want = (press.0 - from.x) / from.w;
    assert!((grip.0 - want).abs() < 0.005, "held at the pressed fraction: {grip:?} vs {want}");
    assert!(grip.0 > 0.95, "near the right-hand end: {grip:?}");
}

#[test]
fn the_thumbnail_carries_the_whole_column_and_not_just_its_focused_window() {
    let mut b = seeded();
    // Windows 1 and 2 into one column, so there is a whole to carry.
    // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
    b.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 210 });
    b.press_action(Action::ConsumeOrExpelWindowLeft, 210);
    for i in 1..=3u64 {
        b.lands(i, 300 + i);
    }
    b.open(1_000);
    let head = row(&b.rows(), MON, 0).columns[0]
        .head
        .expect("a column names one of its windows");
    let press = centre(plate(&b.rows(), head));
    let out = lift_column_at(&mut b, press);
    // Map decision 16: both windows are named, with their places inside the picture.
    assert_eq!(thumb_of(&out).expect("a column in hand is drawn").5, 2, "both of its windows travel with it");
}

#[test]
fn the_thumbnail_is_gone_the_moment_the_column_lands() {
    let mut b = seeded();
    b.open(1_000);
    let press = centre(plate(&b.rows(), WindowId(2)));
    let carried = lift_column_at(&mut b, press);
    assert!(thumb_of(&carried).is_some(), "carried");

    // Map decision 16: the drop withdraws the thumbnail (it becomes the flight) by the same line that clears the hint.
    let out = b.drop_at((900.0, 300.0), 1_100);
    assert!(thumb_of(&out).is_none(), "{out:?}");
}

#[test]
fn the_seam_is_resolved_against_the_rectangle_the_user_can_see() {
    // R-14a, map decision 16. The thumbnail is held by its grip, so its left edge is not where an
    // unscaled column's would be. Grab a column near its right end - where the two anchors are furthest
    // apart - and walk the pointer until the hole moves. At the moment it moves, it is the *drawn* edge
    // that has just reached a seam, and the full-size one is still tens of pixels away.
    let mut b = seeded();
    b.open(1_000);
    let cell = plate(&b.rows(), WindowId(2));
    let press = (cell.right() - 2.0, cell.y + cell.h / 2.0);
    let grab_x = press.0 - cell.x;
    let out = lift_column_at(&mut b, press);
    let (_, thumb_w, _, grip, ..) = thumb_of(&out).expect("a column in hand is drawn");
    // Well to the left first, so the walk below crosses a seam going right.
    b.overlay(PointerPhase::Moved, (0.0, press.1), 1_020);
    let before = seam_at(&b);

    let mut crossed = None;
    for i in 1..=3_000u64 {
        let x = i as f64;
        b.overlay(PointerPhase::Moved, (x, press.1), 1_030 + i);
        if seam_at(&b) != before {
            crossed = Some(x);
            break;
        }
    }
    let x = crossed.expect("walking right eventually moves the hole");
    let r = row(&b.rows(), MON, 0);
    let k = seam_at(&b).expect("the hole is still one the picture can point at");
    // The left edges of the two candidate seams the walk just passed between.
    let (lo, hi) = (r.columns[k - 1].rect.x, r.columns[k].rect.x);
    let mid = (lo + hi) / 2.0;
    let drawn = x - grip.0 * thumb_w;
    let unscaled = x - grab_x;
    // The switch lands between the halfway mark and one `MOVE_PX` past it: halfway is
    // where the nearer candidate changes, and the threshold is what holds the answer
    // for the pixels after that (R-08). The *drawn* edge is inside that band and the
    // full-size one is not, which is the whole of R-14a.
    let band = overview::MOVE_PX + 1.5;
    assert!(
        (drawn - mid).abs() <= band,
        "it is the drawn edge that just passed the halfway mark between two seams: \
         drawn {drawn}, halfway {mid}"
    );
    assert!(
        (unscaled - mid).abs() > band,
        "and the full-size edge is nowhere near it, so the two rules really do differ \
         here: unscaled {unscaled}, halfway {mid}"
    );
}

#[test]
fn on_an_ordinary_monitor_the_drawn_edge_rule_decides_again() {
    // The other half of R-14a. The drawn and full-size edges are `grip * (box width - thumbnail width)`
    // apart; on the bench every other test here uses that is above the move threshold.
    let mut b = seeded();
    b.open(1_000);
    let cell = plate(&b.rows(), WindowId(2));
    let press = (cell.right() - 2.0, cell.y + cell.h / 2.0);
    let out = lift_column_at(&mut b, press);
    let (from, w, _, grip, ..) = thumb_of(&out).expect("a column in hand is drawn");
    let apart = grip.0 * (from.w - w);
    let band = overview::MOVE_PX + 1.5;
    assert!(
        apart > band,
        "the drawn and full-size edges are further apart than the move threshold, so          R-14a decides again: {apart} px apart, threshold {band} px"
    );
}

/// A strip long enough to overrun its own row, which is the only case a pan is for.
///
/// **Ten columns.** ADR 0003's ten equal rows drew a third-of-a-monitor column 65 px wide
/// and needed fifty to overrun a 2400 px row. With the empty rows folded to strips the
/// one occupied row is most of the screen, the same column draws ~640 px, and ten come to
/// ~6.4 k px - an overrun with room to spare that the pan tests can still cross in the
/// frames they tick.
fn crowded() -> Bench {
    let mut b = Bench::new();
    for i in 1..=10u64 {
        b.born(i, (i as f64 - 1.0) * 300.0, i * 10);
    }
    for i in 1..=10u64 {
        b.lands(i, 200 + i);
    }
    // Focus at the head of the strip, so the selected row stands at its origin and a
    // drag's pan starts from zero - which is what every test of the pan measures from.
    b.press_action(Action::FocusColumnFirst, 900);
    b
}

#[test]
fn the_last_seam_of_a_full_row_is_reachable() {
    // R-18a. The tail seam is out of reach exactly when the columns *left standing*
    // already fill the row: the last candidate then sits at or past the row's own right
    // edge, and no cursor inside the row is nearest to it. The room to get there is the
    // room the drag's own hole opened, which is why this needs the pan.
    //
    // Asked of the **landing**, not of the hole. A hole at the far end moves nobody, so
    // the picture cannot show it - an earlier version asserted `gap_index == len`, which
    // was also that helper's answer for "no hole at all", and it would have passed with
    // the feature deleted.
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    let carried = WindowId(1);
    b.pick_up_plate(carried.0);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 1.0, y), 1_100);

    let r = row(&b.rows(), MON, 0);
    assert!(
        r.columns.last().is_some_and(|c| c.rect.right() > r.rect.right()),
        "the columns left standing overrun the row, which is the case at issue: {r:?}"
    );

    for i in 0..200u64 {
        b.pan_tick(1_200 + i * 20);
    }
    assert!(row(&b.rows(), MON, 0).pan > 0.0, "the row gave ground");

    b.drop_at((home.rect.right() - 1.0, y), 6_000);
    b.close(7_000);
    let landed = row(&b.rows(), MON, 0);
    assert_eq!(
        landed.columns.last().map(|c| c.head),
        Some(Some(carried)),
        "and the column landed at the far end of the strip: {landed:?}"
    );
}

#[test]
fn a_drag_at_the_edge_pans_that_row_after_the_delay_and_not_before() {
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let (y, edge) = (home.rect.y + home.rect.h / 2.0, home.rect.right() - 2.0);
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (edge, y), 1_100);

    // Inside the pause, nothing moves however many frames arrive.
    for i in 0..5u64 {
        b.pan_tick(1_100 + i * 10);
    }
    assert_eq!(row(&b.rows(), MON, 0).pan, 0.0, "the pause is waited out first");

    b.pan_tick(1_250);
    b.pan_tick(1_300);
    assert!(
        row(&b.rows(), MON, 0).pan > 0.0,
        "and then the row gives ground: {:?}",
        row(&b.rows(), MON, 0).pan
    );
}

#[test]
fn a_drag_in_the_middle_of_a_row_pans_nothing() {
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let mid = (home.rect.x + home.rect.w / 2.0, home.rect.y + home.rect.h / 2.0);
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, mid, 1_100);
    for i in 0..40u64 {
        b.pan_tick(1_200 + i * 20);
    }
    assert_eq!(
        row(&b.rows(), MON, 0).pan,
        0.0,
        "nowhere near an edge, so nothing to scroll"
    );
}

#[test]
fn the_pan_is_faster_the_deeper_into_the_band_the_cursor_is() {
    let far = |x_from_right: f64| {
        let mut b = crowded();
        b.open(1_000);
        let home = row(&b.rows(), MON, 0);
        let y = home.rect.y + home.rect.h / 2.0;
        b.pick_up_plate(1);
        b.overlay(PointerPhase::Moved, (home.rect.right() - x_from_right, y), 1_100);
        for i in 0..20u64 {
            b.pan_tick(1_250 + i * 20);
        }
        row(&b.rows(), MON, 0).pan
    };
    let deep = far(1.0);
    let shallow = far(niriwin::model::edge_scroll::VIEW.band - 2.0);
    assert!(
        deep > shallow * 2.0,
        "the ramp is real, not a switch: deep {deep}, shallow {shallow}"
    );
    assert!(shallow > 0.0, "and the shallow end still moves at all");
}

#[test]
fn the_row_pan_band_is_the_configured_dnd_edge_view_scroll() {
    let mut b = crowded();
    b.configure("[dnd-edge-view-scroll]
trigger-width = 200
delay-ms = 0
");
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 150.0, y), 1_100);
    for i in 0..20u64 {
        b.pan_tick(1_150 + i * 20);
    }
    assert!(row(&b.rows(), MON, 0).pan > 0.0, "150 px in is inside a 200 px band");
}

#[test]
fn a_row_cannot_pan_past_the_end_of_its_own_strip() {
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 1.0, y), 1_100);
    // Far more frames than the strip has room for.
    for i in 0..600u64 {
        b.pan_tick(1_200 + i * 20);
    }
    let r = row(&b.rows(), MON, 0);
    assert!(
        overview::pan_room(&r) < 0.5,
        "it stops when the strip runs out, and not before: pan {}, room {}",
        r.pan,
        overview::pan_room(&r)
    );
    assert!(
        r.columns.last().map_or(false, |c| c.rect.right() <= r.rect.right() + 0.5),
        "the far end of the strip is on screen and no further: {r:?}"
    );
}

#[test]
fn a_panned_row_resolves_the_seam_against_what_it_now_shows() {
    // The test that fails if anyone ever pans the picture without panning the rule.
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 1.0, y), 1_100);
    let before = seam_at(&b).expect("a hole to start from");
    for i in 0..60u64 {
        b.pan_tick(1_200 + i * 20);
    }
    let r = row(&b.rows(), MON, 0);
    assert!(r.pan > 0.0, "the row moved under a cursor that did not");
    let now = seam_at(&b);
    assert!(
        now.is_none_or(|k| k > before),
        "and the seam answered again, against the columns as they now stand: \
         was {before}, now {now:?}"
    );
}

#[test]
fn the_seam_keeps_answering_while_the_row_pans_under_a_still_cursor() {
    // R-08 measured along the strip rather than across the screen. A threshold counted
    // in screen pixels would never advance here - the pointer does not move - and the
    // answer would freeze for exactly as long as the pan lasted.
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 1.0, y), 1_100);
    let mut seen = Vec::new();
    for i in 0..60u64 {
        b.pan_tick(1_200 + i * 20);
        match seam_at(&b) {
            Some(k) => seen.push(k),
            None => break,
        }
    }
    assert!(
        seen.first() < seen.last(),
        "the seam travelled with the strip, not with the pointer: {seen:?}"
    );
    assert!(
        seen.windows(2).all(|p| p[1] >= p[0]),
        "and only ever one way: {seen:?}"
    );
}

#[test]
fn the_drag_pan_gives_way_to_the_strip_s_own_scroll_when_the_drag_ends() {
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 1.0, y), 1_100);
    for i in 0..40u64 {
        b.pan_tick(1_200 + i * 20);
    }
    assert!(row(&b.rows(), MON, 0).pan > 0.0, "panned while carried");

    b.drop_at((home.rect.right() - 1.0, y), 2_000);
    // The drag's scroll is over; what the row stands at now is the workspace's own,
    // which followed the dropped column the way it follows every focus move - so the
    // frame is whole inside the copy of the screen.
    let r = row(&b.rows(), MON, 0);
    assert_eq!(r.pan, 0.0);
    let c = r.columns[r.focus.expect("framed")].rect;
    assert!(
        c.x >= r.view.x - 0.5 && c.right() <= r.view.right() + 0.5,
        "the framed column is whole inside the copy: {c:?} in {:?}",
        r.view
    );
}

#[test]
fn a_pan_tick_with_nothing_in_hand_pans_nothing() {
    let mut b = crowded();
    b.open(1_000);
    for i in 0..40u64 {
        let out = b.pan_tick(1_200 + i * 20);
        assert!(out.is_empty(), "a tick outside a drag says nothing: {out:?}");
    }
    assert_eq!(row(&b.rows(), MON, 0).pan, 0.0, "and moves nothing");
}

// ---------------------------------------------------------------------------------
// Empty rows fold up, and the keyboard walks the picture with a frame
// ---------------------------------------------------------------------------------

fn strip_col(w: f64) -> StripColumn {
    StripColumn {
        x: 0.0,
        w,
        windows: vec![(WindowId(1), 0.0, 600.0)],
        tabs: 0,
        head: Some(WindowId(1)),
        name: None,
    }
}

/// A bare key, the way the hook queues it.
fn bare(b: &mut Bench, vk: u32, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::Key {
        chord: chord(0, vk),
        at_ms,
    })
}

fn selected(rows: &[Row]) -> Vec<(MonitorId, usize, Option<usize>)> {
    rows.iter()
        .filter(|r| r.selected)
        .map(|r| (r.monitor, r.workspace, r.focus))
        .collect()
}

fn repictured(out: &[PlacementIntent]) -> bool {
    out.iter()
        .any(|i| matches!(i, PlacementIntent::Overview { up: true, .. } | PlacementIntent::OverviewCamera { .. }))
}

#[test]
fn an_empty_workspace_is_an_empty_copy_of_the_screen() {
    // niri's picture (`.scratch/niri-overview/spec.md`): no row folds, every workspace
    // is the screen at the canvas zoom.
    let work = Rect::new(0.0, 0.0, 900.0, 1000.0);
    let rows = overview::rows(
        MON,
        work,
        &[vec![strip_col(300.0)], vec![], vec![], vec![strip_col(300.0)]],
    );
    for r in &rows {
        assert_eq!((r.view.w, r.view.h), (450.0, 500.0));
    }
    for w in rows.windows(2) {
        assert!(w[1].view.y > w[0].view.bottom(), "stacked, a gap between");
    }
}

#[test]
fn all_ten_are_rows_and_the_shown_one_stands_at_the_centre_at_the_opening_zoom() {
    let mut b = seeded();
    b.open(1_000);
    let rows = b.rows();
    assert_eq!(rows.iter().filter(|r| r.monitor == MON).count(), 10, "all ten are still rows");
    let home = row(&rows, MON, 0);
    assert_eq!(centre(home.view), centre(WORK));
    assert_eq!(home.view.w, WORK.w * overview::ZOOM);
}

#[test]
fn the_opening_zoom_is_the_setting() {
    // Against the same file at 50: loading any file also sets its gap and margin.
    let width_at = |zoom: u32| {
        let mut b = seeded();
        b.configure(&format!("[layout]\noverview-zoom = {zoom}\n"));
        b.open(1_000);
        row(&b.rows(), MON, 0).view.w
    };
    assert_eq!(width_at(25), width_at(50) / 2.0);
    // Below the lowest zoom loads without a word and draws at the lowest zoom.
    assert_eq!(width_at(5), width_at(1));
}

/// The span of all ten rows, plate of the first to foot of the last.
fn ten_rows_span(rows: &[Row]) -> f64 {
    row(rows, MON, 9).view.bottom() - (row(rows, MON, 0).view.y - overview::PLATE_H)
}

#[test]
fn the_lowest_zoom_fits_all_ten_rows_for_two_monitor_heights() {
    for h in [1200.0, 700.0] {
        let work = Rect::new(0.0, 0.0, 1600.0, h);
        let spaces: Vec<Vec<StripColumn>> = vec![Vec::new(); 10];
        let canvas = overview::Canvas { zoom: 0.0, shown: 0, shift: 0.0, offsets: &[] };
        let rows = overview::picture(MON, work, &spaces, canvas, None, None);
        let span = ten_rows_span(&rows);
        assert!((span - h).abs() < 1e-6, "h={h}: ten rows span {span}, the area is {h}");
    }
}

#[test]
fn the_zoom_keys_and_ctrl_wheel_stop_at_the_lowest_zoom() {
    let mut b = seeded();
    b.open(1_000);
    for i in 0..20 {
        bare(&mut b, VK_OEM_MINUS, 1_100 + i);
    }
    for i in 0..20 {
        pointer(&mut b, PointerInput::Zoom { delta: -(niriwin::model::pointer::NOTCH as i32) }, 1_200 + i);
    }
    assert!(ten_rows_span(&b.rows()) <= WORK.h + 1e-6);
    assert_eq!(row(&b.rows(), MON, 0).view.w, WORK.w * overview::zoom_min(WORK.h));
}

#[test]
fn the_zoom_keys_step_the_canvas_and_the_last_step_in_lands_on_the_strip() {
    let mut b = seeded();
    b.open(1_000);
    b.curtain_done(1_050);
    let out = bare(&mut b, VK_OEM_MINUS, 1_100);
    assert!(repictured(&out), "a zoom step redraws: {out:?}");
    assert_eq!(desktop_writes(&out), Vec::<&PlacementIntent>::new(), "and touches no desktop");
    assert_eq!(row(&b.rows(), MON, 0).view.w, WORK.w * 0.4);
    // Back to 0.5, then 0.625, 0.78 - and the next step would pass 0.9.
    for at in [1_200, 1_300, 1_400] {
        bare(&mut b, VK_OEM_PLUS, at);
        assert!(b.layout.overview_open());
    }
    let out = bare(&mut b, VK_OEM_PLUS, 1_500);
    assert!(!b.layout.overview_open(), "zoomed all the way in is the strip");
    assert!(raises(&out).is_empty(), "no flight back: {out:?}");
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::OverviewClose { .. })), "one camera move: {out:?}");
}

#[test]
fn zooming_out_stops_at_the_floor() {
    let mut b = seeded();
    b.open(1_000);
    for i in 0..20 {
        bare(&mut b, VK_OEM_MINUS, 1_100 + i);
    }
    assert!(b.layout.overview_open());
    assert_eq!(row(&b.rows(), MON, 0).view.w, WORK.w * overview::zoom_min(WORK.h));
}

fn pointer(b: &mut Bench, input: PointerInput, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::Pointer { input, at_ms })
}

#[test]
fn a_zoom_out_on_the_strip_opens_overview_and_a_zoom_in_does_nothing_there() {
    let mut b = seeded();
    assert_eq!(pointer(&mut b, PointerInput::Zoom { delta: 120 }, 900), Vec::new());
    assert!(!b.layout.overview_open());
    let out = pointer(&mut b, PointerInput::Zoom { delta: -120 }, 1_000);
    assert!(b.layout.overview_open());
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::OverviewOpen { .. })), "one camera move in: {out:?}");
}

#[test]
fn ctrl_wheel_zooms_the_canvas_and_a_pinch_zooms_it_by_as_much_as_it_travelled() {
    let mut b = seeded();
    b.open(1_000);
    let out = pointer(&mut b, PointerInput::Zoom { delta: -120 }, 1_100);
    assert!(repictured(&out));
    assert_eq!(row(&b.rows(), MON, 0).view.w, WORK.w * 0.4);
    // A touchpad reports small deltas: half a notch is half a step.
    pointer(&mut b, PointerInput::Zoom { delta: 60 }, 1_200);
    let w = row(&b.rows(), MON, 0).view.w;
    assert!((w - WORK.w * 0.4 * overview::ZOOM_STEP.sqrt()).abs() < 1e-9, "{w}");
}

#[test]
fn inside_overview_the_wheel_walks_workspaces_without_mod() {
    let mut b = seeded();
    b.open(1_000);
    pointer(&mut b, PointerInput::Moved { x: 1200.0, y: 600.0 }, 1_090);
    let wheel = |delta| PointerInput::Wheel { horizontal: false, delta, shift: false };
    let out = pointer(&mut b, wheel(-120), 1_100);
    assert!(repictured(&out), "the picture follows: {out:?}");
    assert_eq!(desktop_writes(&out), Vec::<&PlacementIntent>::new());
    assert_eq!(selected(&b.rows())[0].1, 1);
    // The workspace it walked to is the one at the centre now.
    assert_eq!(centre(row(&b.rows(), MON, 1).view), centre(WORK));
    pointer(&mut b, wheel(120), 1_200);
    assert_eq!(selected(&b.rows())[0].1, 0);
}

#[test]
fn a_touchpad_scroll_follows_the_fingers_and_rests_on_a_workspace_when_they_lift() {
    let mut b = seeded();
    b.open(1_000);
    pointer(&mut b, PointerInput::Moved { x: 1200.0, y: 600.0 }, 1_090);
    let wheel = PointerInput::Wheel { horizontal: false, delta: -1, shift: false };
    for i in 0..400 {
        pointer(&mut b, wheel, 1_100 + i * 50);
    }
    assert_eq!(selected(&b.rows())[0].1, 0, "following: nothing has snapped yet");
    b.feed(DomainEvent::PanTick { at_ms: 1_100 + 400 * 50 + 500 });
    assert_eq!(selected(&b.rows())[0].1, 1, "400 px of a 680 px pitch rests on the next workspace");
}

#[test]
fn the_row_a_drag_emptied_stays_where_it_is_until_the_drop() {
    // Workspace 1 holds one window; lifting it empties the row, and a row that moved
    // mid-gesture would leave from under the cursor (issue 19).
    let mut b = seeded();
    b.press_action(Action::MoveColumnToWorkspaceDown, 500);
    b.open(1_000);
    let before = row(&b.rows(), MON, 1).rect;
    let id = row(&b.rows(), MON, 1).columns[0].tiles[0].id;
    b.pick_up(id.0);
    assert_eq!(row(&b.rows(), MON, 1).rect, before);
}

#[test]
fn opening_overview_frames_the_focused_workspace_and_its_focused_column() {
    let mut b = seeded();
    b.open(1_000);
    let sel = selected(&b.rows());
    assert_eq!(sel.len(), 1, "one frame in the whole picture: {sel:?}");
    let (mon, ws, focus) = sel[0];
    assert_eq!((mon, ws), (MON, 0));
    let focus = focus.expect("a workspace with columns frames one of them");
    assert!(focus < row(&b.rows(), MON, 0).columns.len());
}

#[test]
fn the_bare_arrows_walk_the_frame_and_the_picture_is_redrawn() {
    let mut b = seeded();
    b.press_action(Action::FocusColumnLast, 500);
    b.open(1_000);
    let (_, _, start) = selected(&b.rows())[0];
    let start = start.unwrap();
    let left = bare(&mut b, VK_LEFT, 1_100);
    assert!(repictured(&left), "a verb inside overview redraws: {left:?}");
    assert_eq!(desktop_writes(&left), Vec::<&PlacementIntent>::new(), "and touches no desktop");
    assert_eq!(selected(&b.rows())[0].2, Some(start - 1));
    bare(&mut b, VK_RIGHT, 1_200);
    assert_eq!(selected(&b.rows())[0].2, Some(start));

    let down = bare(&mut b, VK_DOWN, 1_300);
    assert!(repictured(&down));
    assert_eq!(desktop_writes(&down), Vec::<&PlacementIntent>::new());
    assert_eq!(selected(&b.rows()), vec![(MON, 1, None)], "an empty workspace is a stop too");
    // Along an empty workspace there is nowhere to go, and the frame stays put.
    bare(&mut b, VK_LEFT, 1_400);
    assert_eq!(selected(&b.rows()), vec![(MON, 1, None)]);
    bare(&mut b, VK_UP, 1_500);
    assert_eq!(selected(&b.rows()), vec![(MON, 0, Some(start))], "and back to where it was");
}

#[test]
fn enter_leaves_overview_on_the_workspace_the_frame_is_on() {
    let mut b = seeded();
    b.open(1_000);
    bare(&mut b, VK_DOWN, 1_100);
    bare(&mut b, VK_RETURN, 1_200);
    assert!(!b.layout.overview_open());
    b.open(2_000);
    assert_eq!(selected(&b.rows())[0].1, 1, "the switch was real");
}

#[test]
fn a_column_verb_inside_overview_changes_the_picture_and_not_the_desktop() {
    let mut b = seeded();
    b.open(1_000);
    let (_, _, focus) = selected(&b.rows())[0];
    let before = row(&b.rows(), MON, 0).columns[focus.unwrap()].rect.w;
    let out = b.feed(DomainEvent::Key {
        chord: chord(WIN, VK_T),
        at_ms: 1_100,
    });
    assert!(repictured(&out));
    assert_eq!(desktop_writes(&out), Vec::<&PlacementIntent>::new());
    let after = row(&b.rows(), MON, 0).columns[focus.unwrap()].rect.w;
    assert!(after > before, "the width cycle stepped the framed column: {before} -> {after}");
}

#[test]
fn the_bare_keys_are_swallowed_only_while_overview_is_up() {
    let b = Bindings::new();
    let up = Gate {
        overview_open: true,
        ..Gate::default()
    };
    for vk in [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN, VK_RETURN, VK_ESCAPE] {
        assert!(b.lookup(chord(0, vk), up).swallow, "{vk:#x} is overview's while it is up");
        assert!(!b.lookup(chord(0, vk), Gate::default()).swallow, "{vk:#x} is the app's otherwise");
    }
}

#[test]
fn the_frame_never_stands_off_the_edge_of_the_screen() {
    let mut b = crowded();
    b.press_action(Action::FocusColumnLast, 500);
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let cell = &home.columns[home.focus.expect("framed")];
    assert!(
        cell.rect.x >= home.rect.x && cell.rect.right() <= home.rect.right() + 0.5,
        "the focused column is scrolled into view: {:?} in {:?}",
        cell.rect,
        home.rect
    );
}

/// Which movement the redraw said it was, if it said.
fn overview_motion(out: &[PlacementIntent]) -> Option<Motion> {
    out.iter().find_map(|i| match i {
        PlacementIntent::OverviewMotion(m) => Some(*m),
        _ => None,
    })
}

#[test]
fn a_verb_inside_overview_animates_as_the_movement_it_is_outside() {
    // The mirror rule: the picture moves with the knobs of the movement that caused it.
    // A width step is the strip's, a workspace step is the workspace's - the same two
    // the desktop would have ridden with overview down.
    let mut b = seeded();
    b.open(1_000);
    let width = b.feed(DomainEvent::Key {
        chord: chord(WIN, VK_T),
        at_ms: 1_100,
    });
    assert_eq!(overview_motion(&width), Some(Motion::Strip));
    let down = bare(&mut b, VK_DOWN, 1_200);
    assert!(
        matches!(overview_motion(&down), Some(Motion::Workspace { .. })),
        "{down:?}"
    );
    // Said before the redraw it describes, so the shell has it when the picture lands.
    let said = at(&down, |i| matches!(i, PlacementIntent::OverviewMotion(_)));
    let drawn = at(&down, |i| matches!(i, PlacementIntent::Overview { up: true, .. }));
    assert!(said < drawn);
}

// ---------------------------------------------------------------------------------
// The bar follows overview, and the arrows cross monitors
// ---------------------------------------------------------------------------------

/// Two monitors: three columns on MON (1, 2, 3), two on MON2 (8, 9).
fn two_seeded() -> Bench {
    let mut b = Bench::two_monitors();
    for (i, x) in [(1u64, 0.0), (2, 900.0), (3, 1800.0)] {
        b.born(i, x, i * 10);
    }
    for (i, x) in [(8u64, 2500.0), (9, 3400.0)] {
        b.feed(DomainEvent::WindowObserved {
            attrs: attrs(i, WS_THICKFRAME | WS_CAPTION),
            frame: Rect::new(x, 100.0, 800.0, 600.0),
            minimized: false,
            monitor: MON2,
            at_ms: i * 10,
        });
    }
    for i in [1u64, 2, 3, 8, 9] {
        b.lands(i, 200 + i);
    }
    b
}

/// The active pill of one monitor's latest bar snapshot in a turn.
fn active_pill(out: &[PlacementIntent], mon: MonitorId) -> Option<usize> {
    out.iter().rev().find_map(|i| match i {
        PlacementIntent::Bar(s) if s.monitor == mon => s.pills.iter().position(|p| p.active),
        _ => None,
    })
}

#[test]
fn the_bar_follows_a_workspace_step_inside_overview() {
    let mut b = seeded();
    b.open(1_000);
    let down = bare(&mut b, VK_DOWN, 1_100);
    assert_eq!(active_pill(&down, MON), Some(1), "the pill moved with the frame: {down:?}");
}

#[test]
fn the_bar_follows_a_carry_inside_overview() {
    let mut b = seeded();
    b.open(1_000);
    let out = b.feed(DomainEvent::Key {
        chord: chord(WIN | SHIFT, VK_DOWN),
        at_ms: 1_100,
    });
    let snap = out
        .iter()
        .find_map(|i| match i {
            PlacementIntent::Bar(s) if s.monitor == MON => Some(s.clone()),
            _ => None,
        })
        .expect("the bar hears the column leave");
    assert_eq!(snap.pills[1].columns.len(), 1, "and arrive: {snap:?}");
}

#[test]
fn right_past_the_last_column_crosses_to_the_next_monitor_and_back() {
    let mut b = two_seeded();
    b.press_action(Action::FocusColumnLast, 500);
    b.open(1_000);
    assert_eq!(selected(&b.rows()), vec![(MON, 0, Some(2))]);
    bare(&mut b, VK_RIGHT, 1_100);
    assert_eq!(
        selected(&b.rows()),
        vec![(MON2, 0, Some(0))],
        "entered from the left, the frame stands on the monitor's first column"
    );
    bare(&mut b, VK_LEFT, 1_200);
    assert_eq!(
        selected(&b.rows()),
        vec![(MON, 0, Some(2))],
        "and entered from the right, on the last"
    );
}

#[test]
fn the_arrows_do_not_wrap_past_the_outermost_monitor() {
    let mut b = two_seeded();
    b.press_action(Action::FocusColumnFirst, 500);
    b.open(1_000);
    bare(&mut b, VK_LEFT, 1_100);
    assert_eq!(selected(&b.rows()), vec![(MON, 0, Some(0))]);
}

#[test]
fn left_and_right_on_an_empty_workspace_cross_monitors() {
    let mut b = two_seeded();
    b.open(1_000);
    bare(&mut b, VK_DOWN, 1_100);
    assert_eq!(selected(&b.rows()), vec![(MON, 1, None)]);
    bare(&mut b, VK_RIGHT, 1_200);
    assert_eq!(selected(&b.rows()), vec![(MON2, 0, Some(0))]);
}

#[test]
fn rows_carry_the_workspace_number_and_name_the_bar_shows() {
    let mut b = seeded();
    b.layout.name_workspace(MON, 1, "mail");
    let rows = b.rows();
    assert_eq!(rows[0].number, 1);
    assert_eq!(rows[0].name, None, "unnamed");
    assert_eq!((rows[1].number, rows[1].name.as_deref()), (2, Some("mail")));
}

// ---------------------------------------------------------------------------------
// Bindings in overview (overview-drag 10)
// ---------------------------------------------------------------------------------

#[test]
fn a_bound_chord_in_overview_is_queued_and_the_picture_follows_it() {
    let table = Bindings::new();
    let up = Gate { overview_open: true, ..Gate::default() };
    let verdict = table.lookup(chord(WIN, VK_T), up);
    assert!(verdict.swallow && verdict.queue && verdict.mask, "the table answers as outside: {verdict:?}");
    let mut b = seeded();
    b.open(1_000);
    let out = b.feed(DomainEvent::Key { chord: chord(WIN, VK_T), at_ms: 1_100 });
    assert!(repictured(&out), "the verb ran and the picture was redrawn: {out:?}");
}

#[test]
fn the_overview_toggle_binding_closes_overview() {
    let mut b = seeded();
    b.open(1_000);
    b.feed(DomainEvent::Key { chord: chord(WIN, VK_A), at_ms: 1_100 });
    assert!(!b.layout.overview_open());
}

#[test]
fn keys_that_are_no_binding_are_swallowed_while_overview_is_up_and_only_then() {
    let table = Bindings::new();
    let up = Gate { overview_open: true, ..Gate::default() };
    // A letter, a modified letter: nothing bound, nothing for a hidden window to receive.
    for c in [chord(0, VK_T), chord(SHIFT, VK_T), chord(ALT, VK_P + 1)] {
        let v = table.lookup(c, up);
        assert!(v.swallow && !v.queue, "{c:?} is eaten and runs nothing: {v:?}");
        assert!(!table.lookup(c, Gate::default()).swallow, "{c:?} is the app's otherwise");
    }
    // An Alt chord that is eaten needs the mask or the window's menu bar opens.
    assert!(table.lookup(chord(ALT, VK_P + 1), up).mask);
    // A Win chord the table does not hold (Win+E) stays the shell's.
    assert!(!table.lookup(chord(WIN, 0x45), up).swallow);
}

// ---------------------------------------------------------------------------------
// Overview covers the monitor below the bar, the taskbar included
// ---------------------------------------------------------------------------------

/// A 1200-tall monitor whose taskbar eats the bottom 40 px of the work area.
fn taskbar_monitor() -> MonitorDesc {
    MonitorDesc {
        work_area: Rect::new(0.0, 0.0, 2400.0, 1160.0),
        ..monitor(MON, WORK, true)
    }
}

#[test]
fn the_canvas_is_the_work_area_whatever_the_layout() {
    // Every edge that is on is an appbar, so the work area already lacks a left band and a
    // bottom rim; the canvas is that work area, the taskbar's strip included only when it is hidden.
    let m = MonitorDesc { work_area: Rect::new(60.0, 40.0, 2330.0, 1150.0), ..monitor(MON, WORK, true) };
    let mut b = Bench::with_monitors(vec![m], WORK);
    b.configure("[bar]\nheight = 40\n");
    b.born(1, 100.0, 10);
    b.open(20);
    let union = b.rows().iter().map(|r| r.rect).reduce(Rect::union).unwrap();
    assert_eq!((union.x, union.right(), union.bottom()), (68.0, 2382.0, 1182.0));
    assert!(b.rows().iter().all(|r| r.rect.y >= 48.0));
}

#[test]
fn inside_the_frame_shell_the_canvas_is_the_frames_hole() {
    // The Frame shell sets the work area to the desktop inside its bands (ADR 0009 §7).
    let framed = MonitorDesc { work_area: Rect::new(60.0, 40.0, 2330.0, 1150.0), ..monitor(MON, WORK, true) };
    let mut b = Bench::with_monitors(vec![framed], WORK);
    b.configure("[bar]\nheight = 40\n[shell]\nkind = \"frame\"\n");
    b.born(1, 100.0, 10);
    b.open(20);
    let union = b.rows().iter().map(|r| r.rect).reduce(Rect::union).unwrap();
    assert_eq!((union.x, union.right(), union.bottom()), (68.0, 2382.0, 1182.0));
    assert!(b.rows().iter().all(|r| r.rect.y >= 48.0));
}

#[test]
fn a_row_lays_out_into_the_larger_area() {
    let mut b = Bench::with_monitors(vec![taskbar_monitor()], WORK);
    b.configure("[bar]\nheight = 40\n");
    b.born(1, 100.0, 10);
    b.open(20);
    let rows = b.rows();
    let r = row(&rows, MON, 0);
    let t = tile(&rows, WindowId(1));
    assert!((t.h - r.view.h).abs() < 1e-6, "the tile fills the row: {t:?} in {:?}", r.view);
}

// ---- ticket 04: the screen's four edges scroll an overview drag ----

/// The bottom of the overview rectangle: the clipped rows reach it, and nothing else does.
fn area_bottom(b: &Bench) -> f64 {
    b.rows().iter().map(|r| r.rect.bottom()).fold(0.0, f64::max)
}

#[test]
fn a_window_held_in_the_right_band_scrolls_its_row_to_the_strips_end() {
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up(1);
    b.overlay(PointerPhase::Moved, (home.rect.right() - 2.0, y), 1_100);
    for i in 0..8u64 {
        b.pan_tick(1_250 + i * 20);
    }
    let early = row(&b.rows(), MON, 0).pan;
    assert!(early > 0.0, "a window drag pans its row too: {early}");
    for i in 0..400u64 {
        b.pan_tick(2_000 + i * 20);
    }
    let end = row(&b.rows(), MON, 0);
    assert!(end.pan > early, "and it kept going");
    assert!(overview::pan_room(&end) < 0.5, "until the strip's end: {end:?}");
}

/// How far the canvas has been carried, in workspaces: the first row's rise over the pitch.
fn carried(b: &Bench, first_y: f64) -> f64 {
    let rows = b.rows();
    (first_y - row(&rows, MON, 0).view.y) / (row(&rows, MON, 1).view.y - row(&rows, MON, 0).view.y)
}

#[test]
fn a_drag_held_in_the_bottom_band_moves_the_shown_workspace_and_stops_at_the_last() {
    let mut b = crowded();
    b.open(1_000);
    let first_y = row(&b.rows(), MON, 0).view.y;
    let x = row(&b.rows(), MON, 0).rect.x + 600.0;
    b.pick_up(1);
    b.overlay(PointerPhase::Moved, (x, area_bottom(&b) - 2.0), 1_100);
    for i in 0..30u64 {
        b.pan_tick(1_250 + i * 20);
    }
    assert!(carried(&b, first_y) > 0.0, "the canvas moves toward the last workspace");
    for i in 0..2_000u64 {
        b.pan_tick(2_000 + i * 20);
    }
    let last = b.rows().len() - 1;
    assert!(
        (row(&b.rows(), MON, last).view.y - first_y).abs() < 0.5,
        "clamped with the last workspace where the first one began"
    );
}

#[test]
fn crossing_a_band_faster_than_the_pause_scrolls_nothing() {
    let mut b = crowded();
    b.open(1_000);
    let first_y = row(&b.rows(), MON, 0).view.y;
    let x = row(&b.rows(), MON, 0).rect.x + 600.0;
    b.pick_up(1);
    b.overlay(PointerPhase::Moved, (x, area_bottom(&b) - 2.0), 1_100);
    b.pan_tick(1_130);
    b.overlay(PointerPhase::Moved, (x, 600.0), 1_150);
    for i in 0..30u64 {
        b.pan_tick(1_200 + i * 20);
    }
    assert_eq!(carried(&b, first_y), 0.0);
}

#[test]
fn releasing_settles_the_canvas_on_the_nearest_workspace() {
    let mut b = crowded();
    b.open(1_000);
    let first_y = row(&b.rows(), MON, 0).view.y;
    let at = (row(&b.rows(), MON, 0).rect.x + 600.0, area_bottom(&b) - 2.0);
    b.pick_up(1);
    b.overlay(PointerPhase::Moved, at, 1_100);
    let mut t = 1_250;
    while carried(&b, first_y) < 1.6 {
        b.pan_tick(t);
        t += 20;
    }
    b.overlay(PointerPhase::Up, at, t);
    let rows = b.rows();
    assert!(
        carried(&b, first_y) == 2.0 && row(&rows, MON, 2).selected,
        "1.6 workspaces in is nearest the third: {}",
        carried(&b, first_y)
    );
}

// ---- ticket 06: grab empty space to pan ----

/// A press on bare overview space: left of the shown row's picture, no tile, no plate.
const EMPTY: (f64, f64) = (100.0, 600.0);

fn tile_x(b: &Bench, id: u64) -> f64 {
    tile(&b.rows(), WindowId(id)).x
}

#[test]
fn grabbing_empty_space_and_going_sideways_moves_that_row_one_to_one() {
    let mut b = crowded();
    b.open(1_000);
    assert!(overview::pan_room(&row(&b.rows(), MON, 0)) > 60.0, "the row has room to scroll");
    let (first, other) = (tile_x(&b, 1), tile(&b.rows(), WindowId(1)).y);
    let other_row = b.rows().iter().find(|r| r.workspace == 1).map(|r| r.pan);
    b.overlay(PointerPhase::Down, EMPTY, 1_100);
    b.overlay(PointerPhase::Moved, (EMPTY.0 - 20.0, EMPTY.1), 1_110);
    b.overlay(PointerPhase::Moved, (EMPTY.0 - 60.0, EMPTY.1), 1_120);
    assert!((tile_x(&b, 1) - (first - 60.0)).abs() < 1e-6, "1:1 with the pointer");
    assert_eq!(tile(&b.rows(), WindowId(1)).y, other, "the canvas stays");
    assert_eq!(b.rows().iter().find(|r| r.workspace == 1).map(|r| r.pan), other_row);
    b.overlay(PointerPhase::Up, (EMPTY.0 - 60.0, EMPTY.1), 1_400);
    assert!((tile_x(&b, 1) - first).abs() < 1e-6, "let go without speed, the row rests on the nearest edge: home");
    assert!(b.layout.overview_open(), "a pan is not a click");
}

#[test]
fn grabbing_empty_space_and_going_vertically_moves_the_canvas_and_settles_on_release() {
    let mut b = crowded();
    b.open(1_000);
    let first_y = row(&b.rows(), MON, 0).view.y;
    let pitch = row(&b.rows(), MON, 1).view.y - first_y;
    b.overlay(PointerPhase::Down, (100.0, 800.0), 1_100);
    b.overlay(PointerPhase::Moved, (100.0, 700.0), 1_110);
    b.overlay(PointerPhase::Moved, (100.0, 300.0), 1_120);
    assert!((row(&b.rows(), MON, 0).view.y - (first_y - 500.0)).abs() < 1e-6, "1:1 with the pointer");
    assert!(500.0 / pitch > 0.5);
    b.overlay(PointerPhase::Up, (100.0, 300.0), 1_400);
    let rows = b.rows();
    assert!(row(&rows, MON, 1).selected, "nearest workspace is the second");
    assert!((row(&rows, MON, 1).view.y - first_y).abs() < 1e-6, "and it is centred");
    assert!(b.layout.overview_open());
}

#[test]
fn a_sideways_pan_ignores_vertical_jitter() {
    let mut b = crowded();
    b.open(1_000);
    let first_y = row(&b.rows(), MON, 0).view.y;
    b.overlay(PointerPhase::Down, EMPTY, 1_100);
    b.overlay(PointerPhase::Moved, (EMPTY.0 - 20.0, EMPTY.1 + 2.0), 1_110);
    b.overlay(PointerPhase::Moved, (EMPTY.0 - 60.0, EMPTY.1 + 30.0), 1_120);
    assert_eq!(row(&b.rows(), MON, 0).view.y, first_y);
}

#[test]
fn a_press_and_release_without_movement_is_the_click_it_was() {
    let mut a = crowded();
    a.open(1_000);
    let mut b = crowded();
    b.open(1_000);
    let by_click = a.click_at(EMPTY, 1_100);
    b.overlay(PointerPhase::Down, EMPTY, 1_100);
    b.overlay(PointerPhase::Moved, (EMPTY.0 + 3.0, EMPTY.1 + 3.0), 1_105);
    assert_eq!(b.overlay(PointerPhase::Up, EMPTY, 1_100), by_click);
    assert_eq!(b.layout.overview_open(), a.layout.overview_open());
}

// ---- fix pass: the bands reach the screen's own edge, margin or not ----

#[test]
fn the_outermost_pixel_of_the_screen_scrolls_the_canvas() {
    let mut b = crowded();
    b.configure("[layout]
margin = 40
");
    b.open(1_000);
    let first_y = row(&b.rows(), MON, 0).view.y;
    let x = row(&b.rows(), MON, 0).rect.x + 600.0;
    b.pick_up(1);
    b.overlay(PointerPhase::Moved, (x, WORK.bottom() - 0.5), 1_100);
    for i in 0..30u64 {
        b.pan_tick(1_250 + i * 20);
    }
    assert!(carried(&b, first_y) > 0.0, "the margin strip is part of the band");
}

#[test]
fn the_outermost_pixel_of_the_screen_pans_the_row() {
    let mut b = crowded();
    b.configure("[layout]
margin = 40
");
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let y = home.rect.y + home.rect.h / 2.0;
    b.pick_up(1);
    b.overlay(PointerPhase::Moved, (WORK.right() - 0.5, y), 1_100);
    for i in 0..30u64 {
        b.pan_tick(1_250 + i * 20);
    }
    assert!(row(&b.rows(), MON, 0).pan > 0.0, "the margin strip is part of the band");
}

#[test]
fn settling_the_canvas_moves_focus_to_the_settled_workspace() {
    let mut b = crowded();
    b.press_action(Action::MoveColumnToWorkspaceDown, 950);
    b.press_action(Action::WorkspaceUp, 960);
    b.open(1_000);
    b.overlay(PointerPhase::Down, (100.0, 800.0), 1_100);
    b.overlay(PointerPhase::Moved, (100.0, 700.0), 1_110);
    b.overlay(PointerPhase::Moved, (100.0, 300.0), 1_120);
    b.overlay(PointerPhase::Up, (100.0, 300.0), 1_400);
    assert_eq!(selected(&b.rows()), vec![(MON, 1, Some(0))], "the frame is on the settled workspace's window");
    let closed = b.close(1_200);
    assert_eq!(focus_targets(&closed), vec![WindowId(1)], "focus followed the canvas to workspace 1");
}

// ---------------------------------------------------------------------------------
// Live defects of the overview input (fix/overview-input)
// ---------------------------------------------------------------------------------

#[test]
fn a_pan_tick_under_a_held_column_moves_the_camera_and_not_the_picture() {
    // The row scrolling under a held drag is a frame of motion, a hundred a second: it is the
    // camera that moved, and re-raising the whole picture for it re-read every monitor.
    let mut b = crowded();
    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let (y, edge) = (home.rect.y + home.rect.h / 2.0, home.rect.right() - 2.0);
    b.pick_up_plate(1);
    b.overlay(PointerPhase::Moved, (edge, y), 1_100);
    b.pan_tick(1_250);
    let out = b.pan_tick(1_300);
    assert!(row(&b.rows(), MON, 0).pan > 0.0, "the row gave ground");
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::OverviewCamera { .. })), "{out:?}");
    assert!(!out.iter().any(|i| matches!(i, PlacementIntent::Overview { up: true, .. })), "{out:?}");
}

#[test]
fn a_grab_follows_the_pointer_one_to_one() {
    // Bare space dragged: the picture is under the hand, so the shell draws it where the
    // camera says and springs nothing after it.
    let mut b = crowded();
    b.open(1_000);
    let at = (5.0, WORK.h - 30.0);
    b.overlay(PointerPhase::Down, at, 2_000);
    let out = b.overlay(PointerPhase::Moved, (at.0, at.1 - 3.0 * DRAG_PX), 2_010);
    let follows: Vec<bool> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::OverviewCamera { follow, .. } => Some(*follow),
            _ => None,
        })
        .collect();
    assert!(!follows.is_empty() && follows.iter().all(|f| *f), "{out:?}");
}

#[test]
fn a_request_to_reality_inside_overview_addresses_the_framed_window() {
    // Overview holds the foreground itself, so "the window the person is looking at" is the
    // one the frame is on - not the overlay, which nobody means to close.
    let mut b = seeded();
    assert_eq!(b.layout.overview_target(), None, "outside overview the foreground is the target");
    b.open(1_000);
    let (_, _, focus) = selected(&b.rows())[0];
    let framed = row(&b.rows(), MON, 0).columns[focus.expect("framed")].head;
    assert_eq!(b.layout.overview_target(), framed);
    bare(&mut b, VK_RIGHT, 1_100);
    let (_, _, focus) = selected(&b.rows())[0];
    assert_eq!(b.layout.overview_target(), row(&b.rows(), MON, 0).columns[focus.unwrap()].head);
}

#[test]
fn overview_s_own_window_runs_what_the_table_binds_and_drops_the_rest() {
    let table = Bindings::new();
    assert!(overview_takes(&table, chord(0, VK_LEFT)), "a bare overview key");
    assert!(overview_takes(&table, chord(WIN, VK_T)), "a bound chord the hook let through");
    assert!(overview_takes(&table, chord(WIN | SHIFT, VK_LEFT)));
    assert!(!overview_takes(&table, chord(0, VK_T)), "a letter is nobody's");
    assert!(!overview_takes(&table, chord(WIN, VK_P + 1)), "nor an unbound chord");
    assert!(!overview_takes(&table, chord(WIN, table.mask_vk)), "nor the masking key");
}

// ---- corners-edges 08: right-drag and Mod+middle-drag pan ----

impl Bench {
    fn pan_button(&mut self, button: MouseButton, phase: PointerPhase, at: (f64, f64), at_ms: u64) {
        self.feed(DomainEvent::OverviewPan { button, phase, at, at_ms });
    }
}

#[test]
fn a_right_drag_over_a_window_pans_the_row_and_never_the_workspace() {
    let mut b = crowded();
    b.open(1_000);
    let over = centre(tile(&b.rows(), WindowId(1)));
    let (first, y) = (tile_x(&b, 1), tile(&b.rows(), WindowId(1)).y);
    b.pan_button(MouseButton::Right, PointerPhase::Down, over, 1_100);
    b.pan_button(MouseButton::Right, PointerPhase::Moved, (over.0 - 3.0, over.1), 1_110);
    assert!((tile_x(&b, 1) - (first - 3.0)).abs() < 1e-6, "at once, 1:1, below the click threshold");
    b.pan_button(MouseButton::Right, PointerPhase::Moved, (over.0 - 60.0, over.1 + 200.0), 1_120);
    assert!((tile_x(&b, 1) - (first - 60.0)).abs() < 1e-6);
    assert_eq!(tile(&b.rows(), WindowId(1)).y, y, "the canvas stays");
    b.pan_button(MouseButton::Right, PointerPhase::Up, (over.0 - 60.0, over.1 + 200.0), 1_400);
    assert!(b.layout.overview_open(), "no click came of it");
    assert!(row(&b.rows(), MON, 0).selected, "the workspace did not change");
    assert!(!b.layout.overview_carrying(), "nothing was picked up");
}

#[test]
fn mod_middle_locks_to_the_dominant_axis_after_eight_pixels() {
    let mut b = crowded();
    b.open(1_000);
    let (first, y) = (tile_x(&b, 1), row(&b.rows(), MON, 0).view.y);
    b.pan_button(MouseButton::Middle, PointerPhase::Down, EMPTY, 1_100);
    b.pan_button(MouseButton::Middle, PointerPhase::Moved, (EMPTY.0 - 7.0, EMPTY.1), 1_110);
    assert_eq!(tile_x(&b, 1), first, "still recognising");
    b.pan_button(MouseButton::Middle, PointerPhase::Moved, (EMPTY.0 - 40.0, EMPTY.1 + 10.0), 1_120);
    assert!((tile_x(&b, 1) - (first - 40.0)).abs() < 1e-6, "sideways won: the row");
    assert_eq!(row(&b.rows(), MON, 0).view.y, y);
    b.pan_button(MouseButton::Middle, PointerPhase::Up, EMPTY, 1_400);

    let mut b = crowded();
    b.open(1_000);
    let (first, y) = (tile_x(&b, 1), row(&b.rows(), MON, 0).view.y);
    let over = centre(tile(&b.rows(), WindowId(1)));
    b.pan_button(MouseButton::Middle, PointerPhase::Down, over, 1_100);
    b.pan_button(MouseButton::Middle, PointerPhase::Moved, (over.0 + 10.0, over.1 - 40.0), 1_120);
    assert_eq!(tile_x(&b, 1), first, "vertical won: the row stays");
    assert!((row(&b.rows(), MON, 0).view.y - (y - 40.0)).abs() < 1e-6, "the list follows");
}

// ---------------------------------------------------------------------------------
// The insert hint is the strip's own, seen through the camera (one-scene-3, ticket 02)
// ---------------------------------------------------------------------------------
//
// Map decisions 4 and 5: the hint is the monitor's overlay hint, at the rectangle the drop fills,
// seen at the row's zoom. Everything is measured in screen coordinates against the row's own picture.

/// The hint each monitor's list carries after `out`, `None` for a list without one.
fn hints_in(out: &[PlacementIntent]) -> Vec<(MonitorId, Option<Rect>)> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::Overlay { monitor, hints } => Some((*monitor, hint_rect(hints))),
            _ => None,
        })
        .collect()
}

/// The last hint published on `monitor` in `out`.
fn hint_on(out: &[PlacementIntent], monitor: MonitorId) -> Option<Rect> {
    hints_in(out).into_iter().rev().find(|(m, _)| *m == monitor).and_then(|(_, r)| r)
}

/// A hint in the row's own units: relative to its view's corner and to its view's width (the zoom, up to a constant).
fn per_row(row: &Row, h: Rect) -> [f64; 4] {
    let w = row.view.w;
    [(h.x - row.view.x) / w, (h.y - row.view.y) / w, h.w / w, h.h / w]
}

fn near_by(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() < tol
}

fn three_columns() -> Bench {
    let mut b = seeded();
    b.open(1_000);
    b
}

#[test]
fn a_seam_hint_is_the_strips_seam_bar_scaled_by_the_zoom_and_moved_to_the_row() {
    // Map decision 5: the same drop at two zooms is the same rectangle in the row's own units; next
    // to a column it is a bar centred in the gap before the column after the seam (owner, 2026-11-28).
    let mut seen = Vec::new();
    for config in ["", "[layout]\noverview-zoom = 30\n"] {
        let mut b = seeded();
        b.configure(config);
        b.open(1_000);
        b.pick_up(3);
        let home = row(&b.rows(), MON, 0);
        let (prev, col) = (home.columns[0].rect, home.columns[1].rect);
        let out = b.overlay(PointerPhase::Moved, (col.x + 1.0, centre(home.rect).1), 1_050);
        let hint = hint_on(&out, MON).expect("a seam hint");
        let gap_mid = (prev.right() + col.x) / 2.0;
        assert!(near_by(hint.x + hint.w / 2.0, gap_mid, 1.0) && hint.w < col.w / 10.0, "a bar in the gap, not the neighbour: {hint:?} vs {col:?}");
        // The bar spans the lane the neighbour stands in, at the row's zoom.
        let lane = home.columns[1].tiles[0].rect;
        assert!(near_by(hint.y, lane.y, 0.5) && near_by(hint.h, lane.h, 0.5), "the lane's own top and height: {hint:?} vs {lane:?}");
        seen.push(per_row(&home, hint));
    }
    assert!(seen[0].iter().zip(seen[1]).all(|(a, b)| near_by(*a, b, 2e-3)), "scaled by the zoom: {seen:?}");
}

/// The strip's own hint for window 3 carried to `at` on the shown workspace (overview closed).
fn strip_hint(config: &str, at: (f64, f64)) -> Rect {
    let mut b = seeded_with(config);
    b.feed(DomainEvent::DragStarted { id: WindowId(3), at_ms: 2_000 });
    b.feed(DomainEvent::Pointer { input: PointerInput::Moved { x: at.0, y: at.1 }, at_ms: 2_001 });
    let out = b.feed(DomainEvent::WindowObserved {
        attrs: attrs(3, WS_THICKFRAME | WS_CAPTION),
        frame: Rect::new(60.0, 100.0, 800.0, 600.0),
        minimized: false,
        monitor: MON,
        at_ms: 2_002,
    });
    out.iter()
        .rev()
        .find_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hint_rect(hints),
            _ => None,
        })
        .expect("the strip's hint")
}

#[test]
fn the_overview_hint_is_the_strips_for_the_same_drop_scaled_by_the_zoom_and_moved_to_the_row() {
    for zoom_config in ["", "[layout]\noverview-zoom = 30\n"] {
        // Over the left third of column 2 (a seam) and over the lower part of column 1 (a join).
        for join in [false, true] {
            let mut b = seeded_with(zoom_config);
            b.open(1_000);
            b.pick_up(3);
            let home = row(&b.rows(), MON, 0);
            // The row's zoom and offset, read off a window both pictures hold: window 1 on the strip and its tile.
            let (on_strip, t1) = (rect_of(&b, 1), tile(&b.rows(), WindowId(1)));
            let z = t1.w / on_strip.w;
            let (ox, oy) = (t1.x - z * on_strip.x, t1.y - z * on_strip.y);
            assert!(near_by(z, t1.h / on_strip.h, 1e-3), "one zoom both ways: {on_strip:?} {t1:?}");
            let c = if join { home.columns[0].tiles[0].rect } else { home.columns[1].rect };
            let q = if join { (c.x + c.w / 2.0, c.y + c.h * 0.9) } else { (c.x + 1.0, centre(home.rect).1) };
            let out = b.overlay(PointerPhase::Moved, q, 1_050);
            let seen = hint_on(&out, MON).expect("an overview hint");
            // The same point on the strip at zoom 1: the row's inverse.
            let strip = strip_hint(zoom_config, ((q.0 - ox) / z, (q.1 - oy) / z));
            let want = Rect::new(ox + strip.x * z, oy + strip.y * z, strip.w * z, strip.h * z);
            assert!(
                near_by(seen.x, want.x, 1.5) && near_by(seen.y, want.y, 1.5) && near_by(seen.w, want.w, 1.5) && near_by(seen.h, want.h, 1.5),
                "{zoom_config:?} join={join}: overview {seen:?} vs the strip's {strip:?} mapped to {want:?}"
            );
        }
    }
}

#[test]
fn a_join_hint_is_the_tile_the_window_gets() {
    let mut b = three_columns();
    b.pick_up(3);
    let home = row(&b.rows(), MON, 0);
    let c = home.columns[0].rect;
    // The middle third of a one-window column, the lower half: the window joins below, and the two share the height.
    let out = b.overlay(PointerPhase::Moved, (c.x + c.w / 2.0, c.y + c.h * 0.9), 1_050);
    let hint = hint_on(&out, MON).expect("a join hint");
    assert!(near_by(hint.x, c.x, 1.5) && near_by(hint.w, c.w, 1.5), "across the column: {hint:?} vs {c:?}");
    assert!(near_by(hint.h, home.view.h / 2.0, 3.0), "half of the lane: {hint:?} {:?}", home.view);
    assert!(near_by(hint.bottom(), home.view.bottom(), 6.0), "the lower half: {hint:?} {:?}", home.view);
}

#[test]
fn a_join_onto_a_tabbed_column_is_its_visible_tab() {
    let mut b = seeded();
    // Window 2 joins window 1's column, focused: the user looks at it, then sends it left.
    b.feed(DomainEvent::FocusObserved { id: WindowId(2), monitor: MON, has_owner: false, at_ms: 210 });
    b.press_action(Action::ConsumeOrExpelWindowLeft, 210);
    b.press_action(Action::ToggleTabbed, 220);
    for i in 1..=3u64 {
        b.lands(i, 300 + i);
    }
    b.open(1_000);
    b.pick_up(3);
    let home = row(&b.rows(), MON, 0);
    let c = &home.columns[0];
    assert!(c.tabs > 1, "a tabbed column: {c:?}");
    let out = b.overlay(PointerPhase::Moved, centre(c.rect), 1_050);
    let hint = hint_on(&out, MON).expect("a join hint");
    let tab = c.tiles[0].rect;
    assert!(
        near_by(hint.x, tab.x, 1.5) && near_by(hint.y, tab.y, 1.5) && near_by(hint.w, tab.w, 1.5) && near_by(hint.h, tab.h, 1.5),
        "the visible tab alone: {hint:?} vs {tab:?}"
    );
}

#[test]
fn an_empty_workspace_gets_the_new_column_at_its_own_row() {
    let mut b = three_columns();
    b.pick_up(3);
    let empty = row(&b.rows(), MON, 1);
    let out = b.overlay(PointerPhase::Moved, centre(empty.rect), 1_050);
    let hint = hint_on(&out, MON).expect("a seam hint");
    assert!(near_by(hint.x, empty.view.x, 1.5), "the column will stand at the strip's start: {hint:?} in {:?}", empty.view);
    // The default width: the same fraction of the row as on the row of the first workspace.
    let home = row(&b.rows(), MON, 0);
    let lane = home.columns[0].tiles[0].rect;
    let z = empty.view.w / home.view.w;
    assert!(near_by(hint.y - empty.view.y, (lane.y - home.view.y) * z, 0.5) && near_by(hint.h, lane.h * z, 0.5), "the lane at this row's place and zoom: {hint:?} in {:?}", empty.view);
    // No neighbour to cover, so the hint is the new column itself: on the home row a seam is now a
    // bar, so the yardstick is a default-width column standing there.
    let first = home.columns[0].rect;
    assert!(near_by(per_row(&empty, hint)[2], per_row(&home, first)[2], 2e-3), "a default-width column: {hint:?} {first:?}");
}

#[test]
fn a_lone_column_fills_the_view_when_the_strip_is_empty_and_the_rule_is_on() {
    let mut b = seeded();
    b.configure("[window]\nfull-width-when-alone = true\n");
    b.open(1_000);
    b.pick_up(3);
    let empty = row(&b.rows(), MON, 1);
    let out = b.overlay(PointerPhase::Moved, centre(empty.rect), 1_050);
    let hint = hint_on(&out, MON).expect("a seam hint");
    assert!(near_by(hint.w, empty.view.w, 10.0) && near_by(hint.x, empty.view.x, 1.5), "the whole of the strip: {hint:?} vs {:?}", empty.view);
}

#[test]
fn a_hint_on_another_workspaces_row_is_that_rows_own() {
    let mut b = three_columns();
    let ws1 = row(&b.rows(), MON, 1);
    b.pick_up(1);
    b.drop_at(centre(ws1.rect), 1_100);
    b.pick_up(2);
    let ws1 = row(&b.rows(), MON, 1);
    // Over the left third of the one column on workspace 1: the seam before it, at the strip's start.
    let c = ws1.columns[0].rect;
    let out = b.overlay(PointerPhase::Moved, (c.x + 1.0, centre(ws1.rect).1), 1_200);
    let hint = hint_on(&out, MON).expect("a seam hint");
    assert!(near_by(hint.x, c.x, 1.5), "{hint:?} vs {c:?}");
    let lane = ws1.columns[0].tiles[0].rect;
    assert!(near_by(hint.y, lane.y, 0.5) && near_by(hint.h, lane.h, 0.5), "workspace 1's own lane, not the shown one's: {hint:?} vs {lane:?}");
}

#[test]
fn over_nowhere_there_is_no_hint() {
    let mut b = three_columns();
    b.pick_up(3);
    let home = row(&b.rows(), MON, 0);
    let out = b.overlay(PointerPhase::Moved, (home.columns[0].rect.x + 1.0, centre(home.rect).1), 1_050);
    assert!(hint_on(&out, MON).is_some());
    // Well outside every row (past the hold): the list is published again, without it.
    let out = b.overlay(PointerPhase::Moved, (-500.0, -500.0), 1_060);
    assert!(hints_in(&out).iter().any(|(m, h)| *m == MON && h.is_none()), "withdrawn: {out:?}");
    assert!(b.hint.is_none());
}

#[test]
fn the_hint_is_published_on_the_monitor_of_its_row() {
    let mut b = Bench::two_monitors();
    for (i, x) in [(1u64, 0.0), (2, 900.0)] {
        b.born(i, x, i * 10);
    }
    for i in 1..=2u64 {
        b.lands(i, 100 + i);
    }
    b.open(1_000);
    b.pick_up(2);
    let other = row(&b.rows(), MON2, 0);
    let out = b.overlay(PointerPhase::Moved, centre(other.rect), 1_050);
    let hint = hint_on(&out, MON2).expect("on the other monitor");
    assert!(other.rect.holds((hint.x + 1.0, hint.y + 1.0)), "inside its own row: {hint:?} {:?}", other.rect);
    assert!(hint_on(&out, MON).is_none(), "and not on the first: {out:?}");
}

#[test]
fn a_column_seam_hint_is_the_columns_width_as_the_row_resolves_it() {
    // The second monitor is narrower, so a third of its work area is not a third of the first's.
    let narrow = Rect::new(2400.0, 0.0, 1200.0, 900.0);
    let mut b = Bench::with_monitors(vec![monitor(MON, WORK, true), monitor(MON2, narrow, false)], Rect::new(0.0, 0.0, 3600.0, 1200.0));
    for (i, x) in [(1u64, 0.0), (2, 900.0)] {
        b.born(i, x, i * 10);
    }
    for i in 1..=2u64 {
        b.lands(i, 100 + i);
    }
    b.open(1_000);
    // A column is a third of its monitor's strip, on either row: the second column of the first.
    let home = row(&b.rows(), MON, 0);
    let third = home.columns[1].rect.w / home.view.w;
    b.pick_up_plate(1);
    let other = row(&b.rows(), MON2, 0);
    let out = b.overlay(PointerPhase::Moved, centre(other.rect), 1_050);
    let hint = hint_on(&out, MON2).expect("a seam hint on the narrow monitor");
    assert!(near_by(hint.w / other.view.w, third, 0.02), "a third of the narrow row, not of the wide one: {hint:?} vs {third}");
    assert!(near_by(hint.h, other.view.h, other.view.h * 0.05), "the row's lane height: {hint:?} {:?}", other.view);
}

// A fullscreen column is an ordinary column in the picture (fullscreen-strip, ticket 08).

#[test]
fn a_fullscreen_column_is_monitor_wide_in_overview_and_drags_like_any_column() {
    let mut b = seeded_with("[layout]\nmargin = 40\n");
    // Window 1, borderless over the whole monitor: the application's own fullscreen.
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(1, 0),
        frame: WORK,
        minimized: false,
        monitor: MON,
        at_ms: 200,
    });
    b.lands(1, 210);

    b.open(1_000);
    let home = row(&b.rows(), MON, 0);
    let wide = &home.columns[0];
    assert_eq!(wide.head, Some(WindowId(1)));
    assert!(
        home.columns[1..].iter().all(|c| c.rect.w < wide.rect.w),
        "monitor-wide among its neighbours: {home:?}"
    );
    // And as tall as the monitor, as the real window is: no margin or bar band inside it.
    let height = |c: &Cell| c.tiles[0].rect.h + c.plate.h;
    assert!(
        home.columns[1..].iter().all(|c| height(c) < height(wide)),
        "full height among its neighbours: {home:?}"
    );

    let far = (home.rect.right() - 1.0, home.rect.y + home.rect.h / 2.0);
    b.pick_up_plate(1);
    b.drop_at(far, 1_100);
    b.close(2_000);

    let landed = row(&b.rows(), MON, 0);
    assert_eq!(landed.columns.last().and_then(|c| c.head), Some(WindowId(1)), "{landed:?}");
}
