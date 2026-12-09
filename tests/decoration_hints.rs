//! Decoration at the seam: **domain events in, overlay hints out**.
//!
//! The subject is the focus ring's *life table* - the one rule "we do not draw around
//! what cannot be seen", asserted hint by hint - and beside it, case for case, the tab
//! strip's, which is that table word for word plus the one rule of its own: the focused
//! column is tabbed. Nothing here knows a window region, a class brush, a corner radius
//! or an icon exists; the pixels of both are pinned by live observation, exactly as the
//! spec says of everything below the seam.
//!
//! The overlay is read as **state, not as a delta**: a hint list is the whole of what
//! one monitor draws, so the bench replays every list it is handed and every assertion
//! is about the picture that stands. That is also what makes "a pass that moved nothing
//! says nothing" a real assertion rather than a tautology.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::Config;
use niriwin::model::events::{
    Chord, DomainEvent, DragEndCause, MonitorDesc, OverlayEvent, OverlaySurface, PointerInput, PointerPhase,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::{Layout, DRAG_PX};
use niriwin::model::tabbed;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
/// No air at all, so every rectangle below is the plain arithmetic and a window that
/// covers the layout area covers the work area too. `toggle-full-width` ships with no
/// default chord, so the file gives it one - which is the ordinary way a user reaches
/// it too.
///
/// It ends inside `[appearance]`, and the two sizes are spelled by every bench that uses
/// it: the tab strip's height floors the **top edge of the layout area** whether or not
/// anything is tabbed, so a bench that left it at the default would be asserting
/// rectangles in geometry it had not stated.
const NO_AIR: &str = "[layout]\ngap = 0\nmargin = 0\n\
                      [bindings]\ntoggle-full-width = \"Alt+M\"\n\
                      switch-focus-between-floating-and-tiling = \"Win+B\"\n[appearance]\n";
const RING: f64 = 4.0;
/// The tab strip's default height, and the whole of the top edge's floor at a margin of
/// zero: the layout area starts at 24 and the strip stands in the band above it.
const STRIP: f64 = 24.0;
/// One third of a 1200 px layout area with no gap.
const THIRD: f64 = 400.0;

fn monitors() -> Vec<MonitorDesc> {
    vec![MonitorDesc {
        id: MON,
        bounds: Rect::new(0.0, 0.0, 1200.0, 940.0),
        work_area: WORK,
        scale: 1.0,
        primary: true,
        key: None,
    }]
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
    /// What each monitor's overlay is showing right now, replayed from the lists the
    /// model published. The model speaks only when a list moved, so the standing
    /// picture is exactly this and never the last intent seen.
    overlays: BTreeMap<MonitorId, Vec<OverlayHint>>,
    /// Whether the last event published an overlay list at all - the one thing a memo
    /// of the standing picture cannot answer.
    spoke: bool,
    /// Whether the left button is down on the tab strip. The bench's own, not the
    /// model's: it is here so that a test says `drag_to` once rather than spelling a
    /// press out every time.
    pressed: bool,
}

impl Bench {
    fn with(text: &str) -> Bench {
        let cfg = Config::parse(text);
        let mut layout = Layout::new(64);
        layout.configure(&cfg, &[]);
        let mut b = Bench {
            layout,
            placed: BTreeMap::new(),
            overlays: BTreeMap::new(),
            spoke: false,
            pressed: false,
        };
        b.feed(DomainEvent::Topology {
            monitors: monitors(),
            desktop: DESKTOP,
            at_ms: 0,
        });
        b
    }

    /// The ring on out of the box: four logical pixels, and no air to clip it against.
    /// The strip is off here, and not because it would fail - because it would move the
    /// top edge of every rectangle the ring's own cases assert.
    fn new() -> Bench {
        Bench::with(&format!("{NO_AIR}ring = {}\ntab-strip = 0\n", RING as i64))
    }

    /// The other way round: the strip at its default height and the ring off, so a hint
    /// list of one is the strip's and nothing has to be filtered out of it.
    fn strip_bench() -> Bench {
        Bench::with(&format!("{NO_AIR}ring = 0\ntab-strip = {}\n", STRIP as i64))
    }

    /// Two windows in one column, that column tabbed, everything at rest. The column is
    /// the first third of the layout area, which is where the strip stands over it.
    fn tabbed() -> Bench {
        let mut b = Bench::strip_bench();
        b.born(1, 0.0, 1);
        b.born(2, 500.0, 2);
        b.focus(1, 10);
        // The right-hand neighbour joins this column, focused: one step right, then sent left.
        b.press(Action::FocusColumnRight, 20);
        b.press(Action::ConsumeOrExpelWindowLeft, 20);
        // Consuming makes the taken window the column's focus, so this puts it back on
        // the first tab - which is only so that the assertions below name tab 0 and
        // window 1 as the same thing.
        b.press(Action::FocusWindowUp, 25);
        b.press(Action::ToggleTabbed, 30);
        b.settle(100);
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.absorb(&out);
        out
    }

    /// The same bookkeeping, split out so that the constructors below can run it over
    /// intents they assembled themselves.
    fn absorb(&mut self, out: &[PlacementIntent]) {
        self.spoke = false;
        for i in out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::Overlay { monitor, hints } => {
                    self.spoke = true;
                    self.overlays.insert(*monitor, hints.clone());
                }
                _ => {}
            }
        }
    }

    fn born(&mut self, id: u64, x: f64, at_ms: u64) {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
            frame: Rect::new(x, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        });
    }

    /// Everything arrives where it was asked to, so the desktop is at rest.
    fn settle(&mut self, at_ms: u64) {
        let ids: Vec<WindowId> = self.placed.keys().copied().collect();
        for id in ids {
            let frame = match self.placed[&id] {
                Target::MoveAndSize(r) => r,
                Target::MoveOnly { x, y } => Rect::new(x, y, 400.0, 600.0),
            };
            self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
        }
    }

    fn focus(&mut self, id: u64, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: MON,
            has_owner: false,
            at_ms,
        });
    }

    fn chord_for(&self, action: Action) -> Chord {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let c = Chord { vk, modifiers };
                if self.layout.bindings().action(c) == Some(action) {
                    return c;
                }
            }
        }
        panic!("{action} is not in the default table");
    }

    fn press(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        let chord = self.chord_for(action);
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    /// **The ring, as one fact about the whole program.** There is exactly one focus, so
    /// there is at most one ring: this panics rather than returning a list, because a
    /// second one anywhere is the failure and not a detail of a caller's assertion.
    fn ring(&self) -> Option<(MonitorId, Rect, f64)> {
        let mut found: Vec<(MonitorId, Rect, f64)> = Vec::new();
        for (mon, hints) in &self.overlays {
            for h in hints {
                if let OverlayHint::FocusRing { rect, thickness, .. } = h {
                    found.push((*mon, *rect, *thickness));
                }
            }
        }
        assert!(
            found.len() < 2,
            "more than one ring in the program: {found:?}"
        );
        found.pop()
    }

    fn ringed(&self) -> Option<Rect> {
        self.ring().map(|(_, rect, _)| rect)
    }

    /// Every published strip: monitor, rectangle, tabs, active index, focused.
    fn strips(&self) -> Vec<(MonitorId, Rect, Vec<WindowId>, usize, bool)> {
        let mut found = Vec::new();
        for (mon, hints) in &self.overlays {
            for h in hints {
                if let OverlayHint::TabStrip { rect, tabs, active, focused, .. } = h {
                    found.push((*mon, *rect, tabs.clone(), *active, *focused));
                }
            }
        }
        found
    }

    /// **The focused column's tab strip**: there is one focus, so a second `focused`
    /// strip anywhere on the desktop is the failure itself. Unfocused strips are
    /// [`Bench::strips`]'s.
    fn strip(&self) -> Option<(MonitorId, Rect, Vec<WindowId>, usize)> {
        let mut found: Vec<_> = self.strips().into_iter().filter(|s| s.4).map(|(m, r, t, a, _)| (m, r, t, a)).collect();
        assert!(found.len() < 2, "more than one focused tab strip in the program: {found:?}");
        found.pop()
    }

    fn striped(&self) -> Option<Rect> {
        self.strip().map(|(_, rect, _, _)| rect)
    }

    /// One pointer message on the tab strip, through the one entry point.
    fn overlay(&mut self, phase: PointerPhase, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Overlay {
            event: OverlayEvent {
                surface: OverlaySurface::TabStrip,
                phase,
                at,
            },
            at_ms,
        })
    }

    /// A press and a release on the same spot: a click, whatever is under it. The
    /// threshold is never crossed, so this can only ever be a click (ticket 3).
    fn click(&mut self, at: (f64, f64), at_ms: u64) -> Vec<PlacementIntent> {
        self.overlay(PointerPhase::Down, at, at_ms);
        self.pressed = false;
        self.overlay(PointerPhase::Up, at, at_ms)
    }

    /// The cursor at `x` while the strip is being dragged, in the band the strip stands
    /// in. The first call presses just short of `x` and travels past the threshold -
    /// which is the model's, not this bench's.
    fn drag_to(&mut self, x: f64) -> Vec<PlacementIntent> {
        if !self.pressed {
            self.pressed = true;
            self.overlay(PointerPhase::Down, (x - DRAG_PX - 1.0, STRIP / 2.0), 0);
        }
        self.overlay(PointerPhase::Moved, (x, STRIP / 2.0), 0)
    }

    /// The button released at `x`, which is where the column lands.
    fn drop_at(&mut self, x: f64, at_ms: u64) -> Vec<PlacementIntent> {
        self.pressed = false;
        self.overlay(PointerPhase::Up, (x, STRIP / 2.0), at_ms)
    }

    /// Where the insertion seam is standing, if it is standing anywhere. One seam for
    /// the same reason there is one ring: one hand, one gesture.
    fn seam(&self) -> Option<f64> {
        let mut found: Vec<f64> = Vec::new();
        for hints in self.overlays.values() {
            for h in hints {
                if let OverlayHint::InsertionSeam { rect } = h {
                    found.push(rect.x);
                }
            }
        }
        assert!(found.len() < 2, "more than one seam in the program: {found:?}");
        found.pop()
    }

    /// The tabbed column of [`Bench::tabbed`] with a plain column of one window beside
    /// it, focus back on the tabbed one. Two columns is the smallest strip a column can
    /// be dragged *along*.
    fn tabbed_and_one() -> Bench {
        let mut b = Bench::tabbed();
        b.born(3, 900.0, 200);
        b.focus(1, 210);
        b.settle(300);
        b
    }

    /// A left click in the middle of tab `i`, in screen coordinates - the only thing the
    /// overlay ever knows about a click, and the only thing it hands the model.
    fn click_tab(&mut self, i: usize, at_ms: u64) -> Vec<PlacementIntent> {
        let (_, rect, tabs, _) = self.strip().expect("a strip to click on");
        let slot = rect.w / tabs.len() as f64;
        let at = (rect.x + slot * i as f64 + slot / 2.0, rect.y + rect.h / 2.0);
        self.click(at, at_ms)
    }

    fn target(&self, id: u64) -> Rect {
        match self.placed[&WindowId(id)] {
            Target::MoveAndSize(r) => r,
            Target::MoveOnly { x, y } => Rect::new(x, y, 0.0, 0.0),
        }
    }

    /// Two windows, the first focused, everything at rest.
    fn two() -> Bench {
        let mut b = Bench::new();
        b.born(1, 0.0, 1);
        b.born(2, 500.0, 2);
        b.focus(1, 10);
        b.settle(100);
        b
    }
}

fn raised_focus(out: &[PlacementIntent]) -> Vec<Option<WindowId>> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain { focused, .. } => Some(*focused),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// The ring exists, once, around the model's focus
// ---------------------------------------------------------------------------------------

#[test]
fn one_ring_in_the_program_around_the_models_focused_window() {
    let b = Bench::two();
    assert_eq!(
        b.ring(),
        Some((MON, b.target(1), RING)),
        "the ring is the focused window's own rectangle and the thickness drawn outside it"
    );
    assert_eq!(
        b.target(1),
        Rect::new(0.0, 0.0, THIRD, WORK.h),
        "and that rectangle is the window's, not a decoration's own geometry"
    );
}

#[test]
fn the_ring_follows_focus_and_never_leaves_a_second_one_behind() {
    let mut b = Bench::two();
    assert_eq!(b.ringed(), Some(b.target(1)));
    b.press(Action::FocusColumnRight, 200);
    b.settle(300);
    // `ring()` itself refuses more than one, so reaching this line is half the assertion.
    assert_eq!(
        b.ringed(),
        Some(b.target(2)),
        "decoration follows focus, and the window it left is unmarked"
    );
}

#[test]
fn a_foreign_foreground_does_not_put_the_ring_out() {
    let mut b = Bench::two();
    let before = b.ringed();
    // A window the program does not manage takes the foreground. The next NiriWin key
    // still goes to the model's focused window, so the ring still tells the truth.
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(999),
        monitor: MON,
        has_owner: false,
        at_ms: 200,
    });
    assert_eq!(b.ringed(), before);
    assert!(!b.spoke, "nothing moved, so nothing was published");
}

// ---------------------------------------------------------------------------------------
// The one rule: we do not draw around what cannot be seen
// ---------------------------------------------------------------------------------------

#[test]
fn overview_puts_the_ring_out_and_closing_it_brings_the_ring_back() {
    let mut b = Bench::two();
    let before = b.ringed();
    assert!(before.is_some());

    b.press(Action::ToggleOverview, 200);
    assert_eq!(b.ringed(), None, "behind overview there is nothing to ring");

    b.press(Action::ToggleOverview, 300);
    b.settle(400);
    assert_eq!(b.ringed(), before, "and it comes back where it was");
}

#[test]
fn no_ring_around_a_window_on_a_workspace_nobody_is_looking_at() {
    let mut b = Bench::two();
    // Send the focused window one workspace down; the viewport follows it there, so
    // window 2 is now on a workspace nobody is looking at.
    b.press(Action::MoveWindowToWorkspaceDown, 200);
    b.settle(300);
    assert_eq!(
        b.ringed(),
        Some(b.target(1)),
        "the ring is around the window the user is looking at"
    );

    // Back up: the arriving workspace's own focus takes the ring, and the window left
    // behind - which had one a moment ago - has none.
    b.press(Action::WorkspaceUp, 400);
    b.settle(500);
    assert_eq!(b.ringed(), Some(b.target(2)));
}

#[test]
fn no_ring_around_a_float_of_a_sunken_layer_and_raising_it_brings_the_ring_back() {
    let mut b = Bench::two();
    // Sink this monitor's layer first, while nothing on it is focused: the gesture then
    // moves no focus, so what follows is about the ring and not about the foreground.
    b.press(Action::ToggleFloatingLayer, 200);
    b.settle(250);
    assert_eq!(
        b.ringed(),
        Some(b.target(1)),
        "a strip window is not under the layer that just went below it"
    );

    // Now the focused window itself joins that layer. It is still where the next
    // NiriWin key goes, and it is behind every window of the strip.
    b.press(Action::ToggleWindowFloating, 300);
    b.settle(350);
    assert_eq!(
        b.ringed(),
        None,
        "a ring around nothing is worse than no ring"
    );

    b.press(Action::ToggleFloatingLayer, 400);
    b.settle(450);
    assert!(
        b.ringed().is_some(),
        "the layer came back up and so did the ring"
    );
}

#[test]
fn a_float_gets_its_ring_back_when_focus_returns_to_it() {
    let mut b = Bench::two();
    b.press(Action::ToggleWindowFloating, 200);
    b.settle(250);
    let float = b.ringed();
    assert!(float.is_some(), "the fresh float wears the ring");

    b.press(Action::SwitchFocusBetweenFloatingAndTiling, 300);
    b.settle(350);
    assert_eq!(b.ringed(), Some(b.target(2)), "the column took the ring");

    b.press(Action::SwitchFocusBetweenFloatingAndTiling, 400);
    b.settle(450);
    assert_eq!(b.ringed(), float, "back by key, the ring comes back");

    b.focus(2, 500);
    b.settle(550);
    b.focus(1, 600);
    b.settle(650);
    assert_eq!(b.ringed(), float, "back by click, the ring comes back");
}

#[test]
fn no_ring_around_a_window_covering_the_whole_work_area() {
    let mut b = Bench::two();
    assert!(b.ringed().is_some());
    // Stated geometrically: the ring lives outside the frame bounds, and outside a
    // rectangle that fills the work area there is nowhere left to live. No notion of
    // "fullscreen" is invented anywhere. This bench has no margin at all, which is what
    // makes the layout area the work area here - with one, the test below is the case.
    b.press(Action::ToggleFullWidth, 200);
    b.settle(300);
    assert_eq!(
        b.target(1),
        Rect::new(0.0, 0.0, WORK.w, WORK.h),
        "the column is the layout area exactly"
    );
    assert_eq!(b.ringed(), None);

    b.press(Action::ToggleFullWidth, 400);
    b.settle(500);
    assert_eq!(b.ringed(), Some(b.target(1)));
}

#[test]
fn a_full_width_column_keeps_its_ring_when_there_is_a_margin_to_draw_it_in() {
    // The other side of the case above, and the one the user actually has: the margin
    // is what the ring lives in (`Config::margin`), so a column filling the layout area
    // has a whole margin band left to be ringed in. The layout area was the older
    // reader here, and it made the widest column on the strip the one column drawn
    // without a focus ring.
    const MARGIN: f64 = 8.0;
    let mut b = Bench::with(&format!(
        "[layout]
gap = 0
margin = {}
[bindings]
toggle-full-width = \"Alt+M\"
switch-focus-between-floating-and-tiling = \"Win+B\"
         [appearance]
ring = {}
tab-strip = 0
",
        MARGIN as i64, RING as i64
    ));
    b.born(1, 0.0, 1);
    b.focus(1, 10);
    b.settle(100);

    b.press(Action::ToggleFullWidth, 200);
    b.settle(300);
    let area = Rect::new(MARGIN, MARGIN, WORK.w - 2.0 * MARGIN, WORK.h - 2.0 * MARGIN);
    assert_eq!(b.target(1), area, "the column is the layout area exactly");
    assert_eq!(b.ringed(), Some(area), "and it is still ringed");
    // Where the ring is drawn is the margin band, and the whole of it is on the screen:
    // the default margin is wider than the default ring precisely so that it is.
    assert!(RING <= MARGIN);
}

#[test]
fn thickness_zero_is_the_only_switch_the_ring_has() {
    let mut b = Bench::with(&format!("{NO_AIR}ring = 0\ntab-strip = 0\n"));
    b.born(1, 0.0, 1);
    b.focus(1, 10);
    b.settle(100);
    assert_eq!(
        b.ringed(),
        None,
        "a ring nobody can see and a ring that does not exist are the same picture"
    );
    assert!(
        b.overlays.values().all(|h| h.is_empty()),
        "and no empty ring is published either: {:?}",
        b.overlays
    );
}

// ---------------------------------------------------------------------------------------
// The second publisher, and the silence of a pass that moved nothing
// ---------------------------------------------------------------------------------------

#[test]
fn a_raised_curtain_carries_the_participant_the_ring_travels_with() {
    let mut b = Bench::two();
    // Swapping the two columns moves both rectangles, so a curtain goes up - and focus
    // stays exactly where it was, which is what makes the assertion about the ring.
    let out = b.press(Action::MoveColumnRight, 200);
    assert_eq!(
        raised_focus(&out),
        vec![Some(WindowId(1))],
        "the render thread interpolates the ring from this stand-in, not from a tracker"
    );
}

#[test]
fn with_the_ring_off_the_curtain_carries_nobody_to_ring() {
    let mut b = Bench::with(&format!("{NO_AIR}ring = 0\ntab-strip = 0\n"));
    b.born(1, 0.0, 1);
    b.born(2, 500.0, 2);
    b.focus(1, 10);
    b.settle(100);
    let out = b.press(Action::MoveColumnRight, 200);
    assert_eq!(
        raised_focus(&out),
        vec![None],
        "one life table, two publishers - and both of them are silent here"
    );
}

#[test]
fn the_seam_and_the_ring_share_one_list_and_the_seam_is_the_one_that_dies() {
    let mut b = Bench::two();
    b.feed(DomainEvent::DragStarted {
        id: WindowId(2),
        at_ms: 200,
    });
    // The dragged window reports itself somewhere new - the only position stream a
    // native title-bar drag has.
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(2, WS_THICKFRAME | WS_CAPTION),
        frame: Rect::new(700.0, 0.0, THIRD, WORK.h),
        minimized: false,
        monitor: MON,
        at_ms: 210,
    });
    let hints = b.overlays[&MON].clone();
    assert!(
        hints
            .iter()
            .any(|h| matches!(h, OverlayHint::InsertionSeam { .. })),
        "{hints:?}"
    );
    assert!(
        hints
            .iter()
            .any(|h| matches!(h, OverlayHint::FocusRing { .. })),
        "a hint list is the whole of what the monitor draws, so the ring is in it too: \
         {hints:?}"
    );

    b.feed(DomainEvent::DragEnded {
        id: WindowId(2),
        cause: DragEndCause::MoveSizeEnd,
        drop_point: (700.0, 300.0),
        at_ms: 220,
    });
    let hints = b.overlays[&MON].clone();
    assert!(
        !hints
            .iter()
            .any(|h| matches!(h, OverlayHint::InsertionSeam { .. })),
        "the seam dies with the gesture that needed it: {hints:?}"
    );
    assert!(
        b.ringed().is_some(),
        "and the ring, which the same list carries, is not taken down with it"
    );
}

#[test]
fn a_pass_that_moved_nothing_republishes_nothing() {
    let mut b = Bench::two();
    assert!(b.ringed().is_some());
    // The same frame reported twice is not a second arrival. The ring is recomputed on
    // every pass by construction, so without a memo this is where it would speak again.
    let frame = b.target(1);
    b.feed(DomainEvent::WindowMoved {
        id: WindowId(1),
        frame,
        at_ms: 200,
    });
    assert!(!b.spoke, "the ring had not moved");
    b.feed(DomainEvent::Tick { at_ms: 300 });
    assert!(!b.spoke, "and a tick is not a change of picture either");
}

// ---------------------------------------------------------------------------------------
// The tab strip: the same table, case for case
// ---------------------------------------------------------------------------------------

#[test]
fn one_strip_in_the_program_above_the_focused_tabbed_column() {
    let b = Bench::tabbed();
    // The strip is as wide as the column it belongs to and stands in the band the
    // layout area's top edge was floored to leave - at a margin of zero that band's
    // top is the work area's own edge.
    assert_eq!(
        b.strip(),
        Some((MON, Rect::new(0.0, 0.0, THIRD, STRIP), vec![WindowId(1), WindowId(2)], 0)),
        "one strip, above the focused column, carrying its tabs in column order"
    );
    // Content is the tabs themselves, and the active one is the visible tab - which is
    // the column's focused window and not a second notion of selection.
    assert_eq!(
        b.target(1),
        Rect::new(0.0, STRIP, THIRD, WORK.h - STRIP),
        "the visible tab has the column, whole"
    );
}

#[test]
fn the_strip_takes_its_height_from_the_tabbed_column_and_from_no_other() {
    // The same two windows in the same column, one bench tabbed and one not. The band
    // the strip stands in is taken out of the column that has a strip over it, so this
    // is exactly where the two are meant to differ.
    let tabbed = Bench::tabbed();
    let mut plain = Bench::strip_bench();
    plain.born(1, 0.0, 1);
    plain.born(2, 500.0, 2);
    plain.focus(1, 10);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    plain.press(Action::FocusColumnRight, 20);
    plain.press(Action::ConsumeOrExpelWindowLeft, 20);
    plain.settle(100);

    assert_eq!(
        tabbed.target(1).h,
        WORK.h - STRIP,
        "the visible tab gives up the band its own strip stands in"
    );
    assert_eq!(
        plain.target(1).h + plain.target(2).h,
        WORK.h,
        "and the untabbed column pays nothing for a strip it does not have"
    );
    assert_eq!(plain.target(1).y, WORK.y, "its top edge is the area's own");
    assert_eq!(
        tabbed.target(1).y,
        WORK.y + STRIP,
        "and the tabbed one starts one strip lower - the only edge that moved"
    );
}

#[test]
fn no_strip_above_a_non_tabbed_column_of_many_windows() {
    let mut b = Bench::strip_bench();
    b.born(1, 0.0, 1);
    b.born(2, 500.0, 2);
    b.focus(1, 10);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, 20);
    b.press(Action::ConsumeOrExpelWindowLeft, 20);
    b.settle(100);
    assert_eq!(
        b.striped(),
        None,
        "a deep column is not a tabbed column: the mode is the user's, never a count"
    );
}

#[test]
fn no_strip_above_a_tabbed_column_of_one_window() {
    let mut b = Bench::strip_bench();
    b.born(1, 0.0, 1);
    b.focus(1, 10);
    b.press(Action::ToggleTabbed, 20);
    b.settle(100);
    assert_eq!(
        b.striped(),
        None,
        "one tab is nothing to switch between, and a strip is the switch"
    );
    assert_eq!(
        b.target(1),
        Rect::new(0.0, WORK.y, THIRD, WORK.h),
        "and the band goes back to the column with the strip that stood in it"
    );
}

/// **The picture follows the count; the mode still follows nobody but the user.**
/// Expelling one of a tabbed pair leaves a column of one, which is a column and not a
/// stack - and consuming a window back in finds the mode exactly where the expel left
/// it, because nothing here flipped it.
#[test]
fn expelling_the_last_neighbour_out_of_a_tabbed_column_takes_the_strip_with_it() {
    let mut b = Bench::tabbed();
    assert!(b.striped().is_some(), "two tabs, one strip");

    // The focused tab leaves; the other one stays behind, alone, in a column whose mode
    // is still tabbed. Focus travels with the expelled window, so this is the user
    // looking back at what was left.
    b.press(Action::ExpelWindowToRight, 200);
    b.settle(210);
    b.focus(2, 220);
    b.settle(230);
    assert_eq!(
        b.striped(),
        None,
        "a column of one is a column, not a stack: {:?}",
        b.overlays
    );
    assert_eq!(
        b.target(2).y,
        WORK.y,
        "and it takes its band back with the strip"
    );

    // Back to two, off the very mode the expel left standing.
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, 240);
    b.press(Action::ConsumeOrExpelWindowLeft, 240);
    b.settle(250);
    assert!(
        b.striped().is_some(),
        "the mode was never flipped, so the pair is tabbed again without a verb"
    );
}

#[test]
fn height_zero_is_the_only_switch_the_strip_has() {
    let mut b = Bench::with(&format!("{NO_AIR}ring = 0\ntab-strip = 0\n"));
    b.born(1, 0.0, 1);
    b.focus(1, 10);
    b.press(Action::ToggleTabbed, 20);
    b.settle(100);
    assert_eq!(b.striped(), None, "a strip nobody can see does not exist");
    assert!(
        b.overlays.values().all(|h| h.is_empty()),
        "and no empty strip is published either: {:?}",
        b.overlays
    );
    assert_eq!(
        b.target(1).y,
        0.0,
        "the top edge is floored at the strip's height, and that height is zero"
    );
}

// ---------------------------------------------------------------------------------------
// ...and the one rule, inherited word for word: we do not draw above what cannot be seen
// ---------------------------------------------------------------------------------------

#[test]
fn the_strip_follows_focus_off_a_tabbed_column_and_back_onto_it() {
    let mut b = Bench::tabbed();
    b.born(3, 900.0, 200);
    b.focus(3, 210);
    b.settle(300);
    assert_eq!(
        b.striped(),
        None,
        "focus moved to a column that is not tabbed, so there is nothing to draw tabs of"
    );

    b.press(Action::FocusColumnLeft, 400);
    b.settle(500);
    assert_eq!(
        b.striped(),
        Some(Rect::new(0.0, 0.0, THIRD, STRIP)),
        "and it comes back where it was: the strip is a property of focus"
    );
}

#[test]
fn overview_puts_the_strip_out_and_closing_it_brings_the_strip_back() {
    let mut b = Bench::tabbed();
    let before = b.striped();
    assert!(before.is_some());

    b.press(Action::ToggleOverview, 200);
    assert_eq!(
        b.striped(),
        None,
        "overview draws the model, and a tabbed column says so there with its spines"
    );

    b.press(Action::ToggleOverview, 300);
    b.settle(400);
    assert_eq!(b.striped(), before);
}

#[test]
fn no_strip_above_a_column_on_a_workspace_nobody_is_looking_at() {
    let mut b = Bench::tabbed();
    // A third window in a column of its own, focused, and sent one workspace down. The
    // viewport follows it there, so the tabbed column is now on a workspace nobody is
    // looking at - and a column that cannot be seen is not decorated.
    b.born(3, 900.0, 200);
    b.focus(3, 210);
    b.press(Action::MoveWindowToWorkspaceDown, 220);
    b.settle(300);
    assert_eq!(b.striped(), None);

    // Back up: the workspace's own remembered focus is the tabbed column again.
    b.press(Action::WorkspaceUp, 400);
    b.settle(500);
    assert_eq!(b.striped(), Some(Rect::new(0.0, 0.0, THIRD, STRIP)));
}

#[test]
fn a_full_width_tabbed_column_still_has_its_strip() {
    let mut b = Bench::tabbed();
    assert!(b.striped().is_some());
    // The ring's rule does **not** carry over one edge. The ring lives outside the
    // window, so a window filling the area leaves it nowhere to go; the strip lives in
    // the band the column itself handed back, so a tabbed column never fills the area
    // and the case cannot arise.
    b.press(Action::ToggleFullWidth, 200);
    b.settle(300);
    assert_eq!(
        b.target(1),
        Rect::new(0.0, STRIP, WORK.w, WORK.h - STRIP),
        "the column is the layout area less its own strip's band"
    );
    assert_eq!(
        b.striped(),
        Some(Rect::new(0.0, 0.0, WORK.w, STRIP)),
        "and the strip is as wide as the column it belongs to"
    );

    b.press(Action::ToggleFullWidth, 400);
    b.settle(500);
    assert!(b.striped().is_some());
}

#[test]
fn no_strip_when_focus_leaves_the_strip_for_the_floating_layer() {
    let mut b = Bench::tabbed();
    assert!(b.striped().is_some());
    // A float has no column, so there is no column to have tabs. Nothing about the
    // floating layer is asked: the strip simply never reaches the branch.
    b.press(Action::ToggleWindowFloating, 200);
    b.settle(300);
    assert_eq!(b.striped(), None);
}

#[test]
fn a_foreign_foreground_does_not_put_the_strip_out() {
    let mut b = Bench::tabbed();
    let before = b.striped();
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(999),
        monitor: MON,
        has_owner: false,
        at_ms: 200,
    });
    assert_eq!(
        b.striped(),
        before,
        "the next NiriWin key still goes to the model's focused window"
    );
    assert!(!b.spoke, "nothing moved, so nothing was published");
}

#[test]
fn the_ring_and_the_strip_are_two_tenants_of_one_list() {
    let mut b = Bench::with(&format!("{NO_AIR}ring = {}\ntab-strip = {}\n", RING as i64, STRIP as i64));
    b.born(1, 0.0, 1);
    b.born(2, 500.0, 2);
    b.focus(1, 10);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, 20);
    b.press(Action::ConsumeOrExpelWindowLeft, 20);
    b.press(Action::FocusWindowUp, 25);
    b.press(Action::ToggleTabbed, 30);
    b.settle(100);
    let hints = b.overlays[&MON].clone();
    assert!(
        hints
            .iter()
            .any(|h| matches!(h, OverlayHint::FocusRing { .. })),
        "{hints:?}"
    );
    assert!(
        hints.iter().any(|h| matches!(h, OverlayHint::TabStrip { .. })),
        "a hint list is the whole of what the monitor draws, so both are in it: {hints:?}"
    );
    assert_eq!(b.ringed(), Some(b.target(1)));
}

// ---------------------------------------------------------------------------------------
// A click on a tab is the verb the keyboard already has
// ---------------------------------------------------------------------------------------

#[test]
fn a_click_on_a_tab_switches_to_that_window_and_is_the_existing_focus_verb() {
    let mut b = Bench::tabbed();
    let out = b.click_tab(1, 200);
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(2))),
        "the click landed the focus: {out:?}"
    );
    b.settle(300);
    assert_eq!(
        b.target(2),
        Rect::new(0.0, STRIP, THIRD, WORK.h - STRIP),
        "the clicked tab is the visible one, at the column's geometry"
    );
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(1));

    // The same picture the keyboard's own verb produces, which is the whole of "no new
    // verb is added": switching a tab *is* moving the column's focus.
    let mut keyboard = Bench::tabbed();
    keyboard.press(Action::FocusWindowDown, 200);
    keyboard.settle(300);
    assert_eq!(b.placed, keyboard.placed);
    assert_eq!(b.overlays, keyboard.overlays);
}

#[test]
fn a_click_that_lands_beside_the_strip_moves_nothing() {
    let mut b = Bench::tabbed();
    let before = b.placed.clone();
    // Below the strip is the window itself, and to the right of the column is the next
    // column's business. Neither is a tab, and the model says nothing about either.
    for at in [(THIRD / 2.0, STRIP + 1.0), (THIRD + 1.0, STRIP / 2.0)] {
        assert!(b.click(at, 200).is_empty(), "clicked at {at:?}");
    }
    assert_eq!(b.placed, before);
}

// ---------------------------------------------------------------------------------------
// The strip as the column's handle
// ---------------------------------------------------------------------------------------

#[test]
fn dragging_the_strip_shows_the_seam_and_moves_nothing_until_the_drop() {
    let mut b = Bench::tabbed_and_one();
    let standing = b.placed.clone();
    let strip = b.striped();
    assert_eq!(strip, Some(Rect::new(0.0, 0.0, THIRD, STRIP)));

    // Past the second column's midpoint, so a drop here would land beyond it: the seam
    // stands at the far end of the strip.
    b.drag_to(2.0 * THIRD - 100.0);
    assert_eq!(
        b.seam(),
        Some(2.0 * THIRD - 8.0),
        "the seam is the near edge of the column the drop has not yet passed - here, \
         the end of the strip, marked by an 8 px bar just inside it"
    );
    assert_eq!(
        b.placed, standing,
        "the column stays exactly where it is: what moves during the drag is the seam"
    );
    assert_eq!(
        b.striped(),
        strip,
        "and the strip stands still with it - it is the handle, not the thing carried"
    );

    // Back to the left of that midpoint and the seam follows the cursor, still without
    // anything having moved.
    b.drag_to(THIRD + 10.0);
    // Between two columns (no gap here) the bar is centred on the line they share.
    assert_eq!(b.seam(), Some(THIRD - 4.0));
    assert_eq!(b.placed, standing);
}

#[test]
fn the_drop_lands_the_column_in_the_seam_that_was_showing() {
    let mut b = Bench::tabbed_and_one();
    b.drag_to(2.0 * THIRD - 100.0);
    let seam = b.seam().expect("a seam to drop into");

    b.drop_at(2.0 * THIRD - 100.0, 400);
    b.settle(500);
    assert_eq!(b.seam(), None, "the seam dies with the gesture that needed it");
    // The column that was first is now second, and it landed where the seam was: the
    // hint and the landing come out of one rule and cannot disagree. Window 3's column
    // is untabbed, so it keeps the whole area's height: the band comes out of the
    // tabbed column beside it and out of nothing else.
    assert_eq!(b.target(3), Rect::new(0.0, 0.0, THIRD, WORK.h));
    assert_eq!(
        b.target(1),
        Rect::new(THIRD, STRIP, THIRD, WORK.h - STRIP),
        "the dragged column's visible tab sits at the seam, {seam} being its right edge"
    );
    assert_eq!(
        b.striped(),
        Some(Rect::new(THIRD, 0.0, THIRD, STRIP)),
        "and the strip travelled with the column it belongs to"
    );
    assert_eq!(
        b.strip().map(|(_, _, tabs, _)| tabs),
        Some(vec![WindowId(1), WindowId(2)]),
        "a column moved whole: both its tabs went with it"
    );
}

#[test]
fn a_column_has_no_handle_while_overview_is_up() {
    let mut b = Bench::tabbed_and_one();
    assert!(b.striped().is_some());
    b.press(Action::ToggleOverview, 400);
    // The strip is the column's only handle and overview takes it away, so there is
    // nothing on screen to start a drag from. That is the whole of "the strip stands
    // still there": no rule about dragging had to be written to make it true.
    assert_eq!(b.striped(), None);
    assert_eq!(b.seam(), None);
}

// ---------------------------------------------------------------------------------------
// The gesture machine and the slots (ticket 3)
// ---------------------------------------------------------------------------------------

#[test]
fn a_press_on_the_strip_that_never_travels_past_the_threshold_is_a_tab_click() {
    let mut b = Bench::tabbed_and_one();
    let (_, rect, tabs, _) = b.strip().expect("a strip to press on");
    assert!(tabs.len() >= 2, "two tabs to tell apart: {tabs:?}");
    let second = rect.x + rect.w * 0.75;

    b.overlay(PointerPhase::Down, (second, STRIP / 2.0), 400);
    // Exactly the threshold is not past it.
    b.overlay(PointerPhase::Moved, (second + DRAG_PX - 1.0, STRIP / 2.0), 410);
    assert_eq!(b.seam(), None, "no seam: this is still a click");

    b.overlay(PointerPhase::Up, (second, STRIP / 2.0), 420);
    assert_eq!(b.seam(), None, "and the release did not drop a column");
    let (_, _, tabs, active) = b.strip().expect("still a strip");
    assert_eq!(tabs[active], WindowId(2), "the second tab took the focus");
}

#[test]
fn one_more_pixel_than_the_threshold_makes_it_a_drag_of_the_column() {
    let mut b = Bench::tabbed_and_one();
    let start = THIRD / 2.0;
    b.overlay(PointerPhase::Down, (start, STRIP / 2.0), 400);
    b.overlay(
        PointerPhase::Moved,
        (start + DRAG_PX + 1.0, STRIP / 2.0),
        410,
    );
    assert!(
        b.seam().is_some(),
        "past the threshold the same press is the column's handle"
    );
}

#[test]
fn every_tab_slot_answers_for_its_own_first_and_last_pixel() {
    let mut b = Bench::tabbed_and_one();
    let (_, rect, tabs, _) = b.strip().expect("a strip to click on");
    let n = tabs.len();
    for i in 0..n {
        // The very edges of the slot the icons are drawn in - the one place where an
        // integer division on one side of the seam and a floating-point one on the
        // other used to be able to disagree.
        let first = rect.x + tabbed::slot_edge(rect.w, n, i);
        let last = rect.x + tabbed::slot_edge(rect.w, n, i + 1) - 1.0;
        for at in [first, last] {
            b.click((at, rect.y + rect.h / 2.0), 500);
            let (_, _, tabs, active) = b.strip().expect("still a strip");
            assert_eq!(
                active, i,
                "x = {at} is in slot {i}, and the tab that took the focus is {active}"
            );
            assert_eq!(tabs.len(), n, "the column is unchanged by a tab click");
        }
    }
}

/// **A monitor that leaves takes its memo with it** (the phantom-ring defect). A
/// `MonitorId` is an `HMONITOR`, and Windows hands those values out again - a display
/// switched off and back on can return as the very same id. A memo that outlived the
/// monitor would then match the list the *new* one is owed and swallow it, leaving the
/// shell showing whatever the dead monitor's ring last stood at.
#[test]
fn a_monitor_that_left_is_spoken_to_again_when_its_id_comes_back() {
    let mut b = Bench::two();
    assert!(b.ringed().is_some(), "a ring stands on the monitor to begin with");
    let elsewhere = vec![MonitorDesc {
        id: MonitorId(2),
        bounds: Rect::new(2000.0, 0.0, 1200.0, 940.0),
        work_area: Rect::new(2000.0, 0.0, 1200.0, 900.0),
        scale: 1.0,
        primary: true,
        key: None,
    }];
    b.feed(DomainEvent::Topology {
        monitors: elsewhere,
        desktop: Rect::new(2000.0, 0.0, 1200.0, 940.0),
        at_ms: 400,
    });
    b.feed(DomainEvent::Topology {
        monitors: monitors(),
        desktop: DESKTOP,
        at_ms: 500,
    });
    assert!(
        b.spoke,
        "the monitor that came back was told afresh what to draw"
    );
}

// ------------------------------------------------- a named column filled by its rules

/// Two rules naming one tabbed column: the second window joins as the visible tab while
/// focus still names the first, now hidden one. The strip belongs to the focused
/// *column*, so it must stand at once - not after the user clicks into the column.
#[test]
fn a_window_a_rule_stacks_into_the_focused_column_shows_the_strip_at_once() {
    use niriwin::model::attrs::Identity;
    let rules = "[[column]]\nname = \"work\"\ndisplay = \"tabbed\"\n\
                 [[window-rule]]\nopen-in-column = \"work\"\nmatch = { exe-ends-with = \"term.exe\" }\n";
    let mut b = Bench::with(&format!("{NO_AIR}ring = 0\ntab-strip = {}\n{rules}", STRIP as i64));
    let term = |id: u64| {
        let mut a = attrs(id, WS_THICKFRAME | WS_CAPTION);
        a.identity = Identity {
            class: Some("ConsoleWindowClass".into()),
            exe: Some(r"C:\Windows\System32\term.exe".into()),
            title: Some("bash".into()),
        };
        DomainEvent::WindowObserved {
            attrs: a,
            frame: Rect::new(0.0, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms: id,
        }
    };
    b.feed(term(1));
    b.focus(1, 5);
    b.feed(term(2));
    b.settle(50);
    let (_, _, tabs, active) = b.strip().expect("the stacked, focused column wears its strip");
    assert_eq!(tabs, vec![WindowId(1), WindowId(2)]);
    assert_eq!(active, 1, "the arrival is the visible tab");
}

// Ticket drag-feedback fix pass: the picture is asked for before its window is hidden, and the window
// is shown before the picture goes, so neither order leaves the eye an empty frame.
#[test]
fn a_window_is_hidden_after_its_picture_is_asked_for_and_shown_before_it_goes() {
    use niriwin::model::intents::{picture_first, DragLevel};
    let op = |level| PlacementIntent::DragOpacity { id: WindowId(7), level };
    let overlay = || PlacementIntent::Overlay { monitor: MON, hints: Vec::new() };
    assert_eq!(picture_first(vec![op(DragLevel::Hidden), overlay()]), vec![overlay(), op(DragLevel::Hidden)]);
    assert_eq!(picture_first(vec![overlay(), op(DragLevel::Normal)]), vec![op(DragLevel::Normal), overlay()]);
    let alone = vec![op(DragLevel::Hidden)];
    assert_eq!(picture_first(alone.clone()), alone, "no picture to wait for: untouched");
}

// ------------------------------------------- a minimized window's tab (spec minimized-tab)

impl Bench {
    /// Reality's report that window `id` was minimized or restored.
    fn minimized(&mut self, id: u64, minimized: bool, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::MinimizedChanged { id: WindowId(id), minimized, at_ms })
    }

    /// Which tabs the standing strip marks as minimized, in tab order.
    fn dimmed(&self) -> Vec<bool> {
        self.overlays
            .values()
            .flatten()
            .find_map(|h| match h {
                OverlayHint::TabStrip { minimized, .. } => Some(minimized.clone()),
                _ => None,
            })
            .expect("a strip standing")
    }

    /// Three windows in one tabbed column, the first one visible and focused.
    fn tabbed_three() -> Bench {
        let mut b = Bench::strip_bench();
        b.born(1, 0.0, 1);
        b.born(2, 500.0, 2);
        b.born(3, 900.0, 3);
        b.focus(1, 10);
        // The right-hand neighbour joins this column, focused: one step right, then sent left.
        b.press(Action::FocusColumnRight, 20);
        b.press(Action::ConsumeOrExpelWindowLeft, 20);
        // The right-hand neighbour joins this column, focused: one step right, then sent left.
        b.press(Action::FocusColumnRight, 21);
        b.press(Action::ConsumeOrExpelWindowLeft, 21);
        b.press(Action::FocusWindowUp, 25);
        b.press(Action::FocusWindowUp, 26);
        b.press(Action::ToggleTabbed, 30);
        b.settle(100);
        b
    }
}

fn restored(out: &[PlacementIntent]) -> Vec<WindowId> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::PlacementRestore { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

#[test]
fn the_strip_marks_exactly_the_minimized_tabs() {
    let mut b = Bench::tabbed();
    assert_eq!(b.dimmed(), vec![false, false]);
    b.minimized(2, true, 200);
    assert_eq!(b.dimmed(), vec![false, true]);
}

#[test]
fn a_click_on_a_minimized_tab_restores_it_as_the_visible_tab_and_reality_undims_it() {
    let mut b = Bench::tabbed();
    b.minimized(2, true, 200);
    let out = b.click_tab(1, 300);
    assert_eq!(restored(&out), vec![WindowId(2)], "one placement-restore for the clicked window: {out:?}");
    let rect = out.iter().find_map(|i| match i {
        PlacementIntent::PlacementRestore { rect, .. } => Some(*rect),
        _ => None,
    });
    assert_eq!(rect, Some(Rect::new(0.0, STRIP, THIRD, WORK.h - STRIP)), "at the visible tab's rectangle");
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(1));
    assert_eq!(b.dimmed(), vec![false, true], "still dimmed until reality reports the restore");
    b.minimized(2, false, 400);
    assert_eq!(b.dimmed(), vec![false, false]);
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(1));
}

#[test]
fn a_click_on_a_tab_that_is_on_the_desktop_restores_nothing() {
    let mut b = Bench::tabbed();
    assert!(restored(&b.click_tab(1, 200)).is_empty());
}

#[test]
fn minimizing_the_visible_tab_of_an_unfocused_column_shows_another_tab() {
    let mut b = Bench::tabbed_and_one();
    b.focus(3, 400);
    b.minimized(1, true, 500);
    b.press(Action::FocusColumnLeft, 600);
    b.settle(700);
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(1), "window 2 shows, not the minimized 1");
    assert_eq!(b.target(2), Rect::new(0.0, STRIP, THIRD, WORK.h - STRIP));
}

#[test]
fn a_window_adopted_minimized_into_a_tabbed_column_is_not_the_visible_tab() {
    use niriwin::model::attrs::Identity;
    let rules = "[[column]]\nname = \"work\"\ndisplay = \"tabbed\"\n\
                 [[window-rule]]\nopen-in-column = \"work\"\nmatch = { exe-ends-with = \"steam.exe\" }\n";
    let mut b = Bench::with(&format!("{NO_AIR}ring = 0\ntab-strip = {}\n{rules}", STRIP as i64));
    let steam = |id: u64, minimized: bool| {
        let mut a = attrs(id, WS_THICKFRAME | WS_CAPTION);
        a.identity = Identity {
            class: Some("SDL_app".into()),
            exe: Some(r"C:\Steam\steam.exe".into()),
            title: Some("Steam".into()),
        };
        DomainEvent::WindowObserved {
            attrs: a,
            frame: if minimized { Rect::new(-32000.0, -32000.0, 160.0, 28.0) } else { Rect::new(0.0, 100.0, 400.0, 600.0) },
            minimized,
            monitor: MON,
            at_ms: id,
        }
    };
    b.feed(steam(1, false));
    b.focus(1, 5);
    b.feed(steam(2, true));
    b.settle(50);
    let (_, _, tabs, active) = b.strip().expect("the stacked, focused column wears its strip");
    assert_eq!(tabs, vec![WindowId(1), WindowId(2)]);
    assert_eq!(active, 0, "the launcher stays the visible tab");
    assert_eq!(b.dimmed(), vec![false, true]);
}

#[test]
fn keyboard_tab_steps_skip_a_minimized_tab_and_restore_nothing() {
    let mut b = Bench::tabbed_three();
    b.minimized(2, true, 200);
    let out = b.press(Action::FocusWindowDown, 300);
    assert!(restored(&out).is_empty());
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(2), "down steps over 2 to 3");
    let out = b.press(Action::FocusWindowUp, 400);
    assert!(restored(&out).is_empty());
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(0), "up steps over 2 to 1");
}

#[test]
fn a_keyboard_step_with_only_minimized_tabs_ahead_is_a_step_past_the_end() {
    let mut b = Bench::tabbed();
    b.minimized(2, true, 200);
    let out = b.press(Action::FocusWindowDown, 300);
    assert!(restored(&out).is_empty());
    assert_eq!(b.strip().map(|(_, _, _, active)| active), Some(0));
}

#[test]
fn a_tabbed_column_of_only_minimized_windows_stays_collapsed() {
    let mut b = Bench::tabbed_and_one();
    b.minimized(2, true, 400);
    b.minimized(1, true, 500);
    b.settle(600);
    assert_eq!(b.strip(), None, "no strip over a collapsed column");
    assert_eq!(b.target(3).x, 0.0, "the plain column closed over the collapsed one");
}

// ---------------------------------------------------------------------------------------
// Every tabbed column shows its strip, focused or not (spec tab-strip-every-column)
// ---------------------------------------------------------------------------------------

impl Bench {
    /// Two tabbed columns of two windows each (1+2, 3+4); focus ends in the second.
    fn two_tabbed() -> Bench {
        let mut b = Bench::tabbed();
        b.born(3, 900.0, 200);
        b.born(4, 1300.0, 201);
        b.focus(3, 210);
        b.press(Action::FocusColumnRight, 220);
        b.press(Action::ConsumeOrExpelWindowLeft, 220);
        b.press(Action::FocusWindowUp, 225);
        b.press(Action::ToggleTabbed, 230);
        b.settle(300);
        b
    }

    /// The `focused` flag of every strip, by the first tab it carries.
    fn flags(&self) -> Vec<(WindowId, bool)> {
        let mut f: Vec<_> = self.strips().into_iter().map(|(_, _, t, _, foc)| (t[0], foc)).collect();
        f.sort();
        f
    }

    fn strip_of(&self, first: u64) -> (Rect, Vec<WindowId>) {
        let (_, r, t, _, _) = self.strips().into_iter().find(|s| s.2[0] == WindowId(first)).expect("that column's strip");
        (r, t)
    }
}

#[test]
fn both_tabbed_columns_publish_a_strip_and_exactly_the_focused_ones_is_flagged() {
    let mut b = Bench::two_tabbed();
    assert_eq!(b.flags(), vec![(WindowId(1), false), (WindowId(3), true)]);
    b.focus(1, 400);
    b.settle(500);
    assert_eq!(b.flags(), vec![(WindowId(1), true), (WindowId(3), false)], "the flags flip, no strip goes");
}

#[test]
fn a_click_on_an_unfocused_strips_tab_focuses_that_window_and_column() {
    let mut b = Bench::two_tabbed();
    let (rect, _) = b.strip_of(1);
    let out = b.click((rect.x + rect.w * 0.75, rect.y + rect.h / 2.0), 400);
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(2))), "{out:?}");
    b.settle(500);
    assert_eq!(b.flags(), vec![(WindowId(1), true), (WindowId(3), false)]);
}

#[test]
fn a_drag_of_an_unfocused_strip_drags_its_own_column() {
    let mut b = Bench::two_tabbed();
    let (rect, _) = b.strip_of(1);
    let y = rect.y + rect.h / 2.0;
    b.overlay(PointerPhase::Down, (rect.x + 10.0, y), 400);
    b.overlay(PointerPhase::Moved, (rect.x + 10.0 + DRAG_PX + 1.0, y), 410);
    assert!(b.seam().is_some(), "past the threshold the press is the column's handle");
    // Drop past the second column: column 1 moves behind column 3.
    let (r3, _) = b.strip_of(3);
    b.overlay(PointerPhase::Up, (r3.x + r3.w + 5.0, y), 420);
    b.settle(600);
    assert!(b.target(1).x > b.target(3).x, "the dragged column is now to the right of the other");
}

#[test]
fn an_unfocused_strip_publishes_its_minimized_flags_and_a_click_on_a_dimmed_tab_restores() {
    let mut b = Bench::two_tabbed();
    b.minimized(2, true, 400);
    b.settle(500);
    let dimmed: Vec<Vec<bool>> = b
        .overlays
        .values()
        .flatten()
        .filter_map(|h| match h {
            OverlayHint::TabStrip { minimized, column, .. } if *column == WindowId(1) => Some(minimized.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(dimmed, vec![vec![false, true]]);
    let (rect, _) = b.strip_of(1);
    let out = b.click((rect.x + rect.w * 0.75, rect.y + rect.h / 2.0), 600);
    assert_eq!(restored(&out), vec![WindowId(2)], "{out:?}");
}

#[test]
fn the_curtain_keys_strip_windows_by_monitor_and_column() {
    use niriwin::shell::tab_strip::strip_plan;
    let (a, b) = (MonitorId(1), MonitorId(2));
    let w = |n| WindowId(n);
    let held = [(a, w(1)), (a, w(3)), (b, w(7))];
    // Column 1 kept, 5 appears, 3 is gone; the other monitor's strip is not this call's.
    assert_eq!(strip_plan(&held, a, &[w(1), w(5)]), vec![w(3)]);
    // The same column on another monitor is another window.
    assert_eq!(strip_plan(&held, b, &[w(1), w(7)]), vec![]);
    // A monitor that publishes nothing loses all its own.
    assert_eq!(strip_plan(&held, a, &[]), vec![w(1), w(3)]);
}

const SECOND: MonitorId = MonitorId(2);

impl Bench {
    /// A second monitor beside the first: `left` puts it across the left seam, else the right.
    fn neighbour(&mut self, left: bool, at_ms: u64) {
        let x = if left { -1200.0 } else { 1200.0 };
        let mut all = monitors();
        all.push(MonitorDesc {
            id: SECOND,
            bounds: Rect::new(x, 0.0, 1200.0, 940.0),
            work_area: Rect::new(x, 0.0, 1200.0, 900.0),
            scale: 1.0,
            primary: false,
            key: None,
        });
        let desktop = Rect::new(x.min(0.0), 0.0, 2400.0, 940.0);
        self.feed(DomainEvent::Topology { monitors: all, desktop, at_ms });
    }

    /// Two windows stacked into one tabbed column on the second (right-hand) monitor.
    fn tabbed_on_second(&mut self, at_ms: u64) {
        for id in [11u64, 12] {
            self.feed(DomainEvent::WindowObserved {
                attrs: attrs(id, WS_THICKFRAME | WS_CAPTION),
                frame: Rect::new(1200.0 + (id - 11) as f64 * 500.0, 100.0, 400.0, 600.0),
                minimized: false,
                monitor: SECOND,
                at_ms: at_ms + id,
            });
        }
        self.feed(DomainEvent::FocusObserved { id: WindowId(11), monitor: SECOND, has_owner: false, at_ms: at_ms + 20 });
        self.press(Action::FocusColumnRight, at_ms + 21);
        self.press(Action::ConsumeOrExpelWindowLeft, at_ms + 22);
        self.press(Action::FocusWindowUp, at_ms + 23);
        self.press(Action::ToggleTabbed, at_ms + 24);
        self.settle(at_ms + 30);
    }
}

#[test]
fn a_fullscreen_column_loses_its_strip_and_its_neighbours_keep_theirs() {
    let mut b = Bench::two_tabbed();
    b.focus(1, 400);
    b.press(Action::FullscreenWindow, 410);
    b.settle(600);
    // The fullscreen column fills the viewport, so its neighbour is scrolled out and has none
    // either; the gate is per column, which the two-column test above shows.
    assert!(b.flags().iter().all(|(c, _)| *c != WindowId(1)), "{:?}", b.flags());

    // A tabbed column on another monitor is another viewport: it keeps its strip.
    let mut b = Bench::tabbed();
    b.neighbour(false, 100);
    b.tabbed_on_second(200);
    assert!(b.flags().iter().any(|f| f.0 == WindowId(11)), "{:?}", b.flags());
    b.focus(1, 400);
    b.press(Action::FullscreenWindow, 410);
    b.settle(600);
    assert_eq!(b.flags().iter().map(|f| f.0).collect::<Vec<_>>(), vec![WindowId(11)], "{:?}", b.flags());
}

#[test]
fn an_unfocused_column_has_no_strip_on_an_inactive_workspace_scrolled_out_or_in_overview() {
    // Another workspace nobody is looking at.
    let mut b = Bench::two_tabbed();
    b.born(5, 1700.0, 400);
    b.focus(5, 410);
    b.press(Action::MoveWindowToWorkspaceDown, 420);
    b.settle(500);
    assert!(b.strips().is_empty(), "{:?}", b.strips());
    b.press(Action::WorkspaceUp, 600);
    b.settle(700);
    assert_eq!(b.flags().len(), 2, "back up, both columns show theirs again");

    // Scrolled fully out of the viewport: the focused column takes the whole area.
    let mut b = Bench::two_tabbed();
    b.press(Action::ToggleFullWidth, 400);
    b.settle(500);
    assert_eq!(b.flags(), vec![(WindowId(3), true)], "the unfocused neighbour is out of sight: {:?}", b.flags());

    // Overview draws the model, spines and all, and no strip.
    let mut b = Bench::two_tabbed();
    b.press(Action::ToggleOverview, 400);
    assert!(b.strips().is_empty(), "{:?}", b.strips());
}

#[test]
fn a_column_peeking_over_an_inner_seam_has_its_strip_cut_where_the_ring_is() {
    let mut b = Bench::two_tabbed();
    b.neighbour(true, 400);
    // Two plain columns more, so the strip of columns is wider than the viewport, then the
    // wheel: the tabbed columns slide left over the seam, a little at a time.
    b.born(5, 1700.0, 410);
    b.born(6, 2100.0, 411);
    b.settle(450);
    for (i, at_ms) in (500..).step_by(10).take(5).enumerate() {
        let input = if i == 0 {
            PointerInput::Moved { x: 600.0, y: 400.0 }
        } else {
            PointerInput::Wheel { shift: false, horizontal: true, delta: 50 }
        };
        b.feed(DomainEvent::Pointer { input, at_ms });
    }
    b.settle(600);
    let over: Vec<_> = b.strips().into_iter().filter(|s| s.1.x < 0.0 || s.1.right() > 1200.0).collect();
    assert!(over.is_empty(), "no strip hangs over the neighbouring monitor: {over:?}");
    let edge: Vec<_> = b.strips().into_iter().filter(|s| s.1.x == 0.0 && s.1.w < THIRD).collect();
    assert_eq!(edge.len(), 1, "a peeking column wears the visible part of its strip: {:?}", b.strips());
}
