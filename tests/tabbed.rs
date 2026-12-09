//! Tabbed columns, at the seam: **chords in, placement intents out**.
//!
//! One window of the column at the column's geometry, every other one dead-parked by
//! the third presence reason and still perfectly alive, tabs switched by the keyboard,
//! and a display mode that never changes unless the user asks for it. No Win32, no
//! sleeping, no private field: the tests know the model only through the two enums that
//! cross the seam, plus the one public call ticket 28's mouse gesture makes.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::height::AssignedHeight;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{
    Bindings, Gate, Verdict, WIN, SHIFT, VK_NEXT, VK_OEM_COMMA, VK_OEM_PERIOD, VK_PRIOR, VK_RIGHT, VK_W,
};
use niriwin::model::intents::{Participant, PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
/// 1200x940 with a 40 px taskbar, exactly as the column bench: every third and quarter
/// of both axes lands on a whole number, so every assertion below can be exact.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
const THIRD: f64 = 400.0;
const VH: f64 = 900.0;

/// Where a dead-parked window goes: beyond the virtual desktop's right edge, by the
/// margin that guarantees no sliver stays on the desktop.
const PARKED: Target = Target::MoveOnly { x: 1208.0, y: 0.0 };
/// The column's own rectangle - what the visible tab, and only the visible tab, gets.
const COLUMN: Rect = Rect::new(0.0, 0.0, THIRD, VH);

/// `Win+,`: niri's `consume-or-expel-window-left` - the focused window goes into the
/// column on its left, at the bottom, focused.
const SEND_LEFT: Chord = Chord {
    vk: VK_OEM_COMMA,
    modifiers: WIN,
};
const RIGHT: Chord = Chord {
    vk: VK_RIGHT,
    modifiers: WIN,
};
const TABBED: Chord = Chord {
    vk: VK_W,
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
    /// `n` plain windows, born left to right, then all pulled into one column - so the
    /// user is looking at a column of `n` with the last of them focused.
    fn column_of(n: u64) -> Bench {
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
        // Each next window steps right and is sent into the column on its left.
        for _ in 1..n {
            b.press(RIGHT);
            b.press(SEND_LEFT);
        }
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
        out
    }

    fn press(&mut self, c: Chord) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Key { chord: c, at_ms })
    }

    /// The window landed where it was put but **would not go that short**: reality's
    /// own fact, like its title, and never a strike (issue 17, one axis down).
    fn refuse_height(&mut self, id: u64, floor: f64) {
        self.clock += 1;
        let at_ms = self.clock;
        let Some(Target::MoveAndSize(r)) = self.placed.get(&WindowId(id)).copied() else {
            panic!("window {id} is parked and cannot report a frame");
        };
        self.feed(DomainEvent::WindowMoved {
            id: WindowId(id),
            frame: Rect::new(r.x, r.y, r.w, floor),
            at_ms,
        });
    }

    fn target(&self, id: u64) -> Option<Target> {
        self.placed.get(&WindowId(id)).copied()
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
}

fn focused(out: &[PlacementIntent]) -> Vec<u64> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::Focus { id } => Some(id.0),
            _ => None,
        })
        .collect()
}

/// Three windows sharing a 900 px viewport, the ordinary way.
fn thirds() -> Vec<(u64, Rect)> {
    vec![
        (1, Rect::new(0.0, 0.0, THIRD, 300.0)),
        (2, Rect::new(0.0, 300.0, THIRD, 300.0)),
        (3, Rect::new(0.0, 600.0, THIRD, 300.0)),
    ]
}

// ---------------------------------------------------------------- the chord table

#[test]
fn the_display_mode_has_its_own_row_and_tabs_switch_on_the_focus_pair() {
    let b = Bindings::new();
    assert_eq!(b.action(TABBED), Some(Action::ToggleTabbed));
    // Not a Snap chord, so it is ours whatever holds the foreground - the column it
    // addresses exists either way. Alt-based, so masked.
    assert_eq!(
        b.lookup(TABBED, Gate::default()),
        Verdict {
            swallow: true,
            queue: true,
            mask: true,
            record: false,
            ends_keytips: false
        }
    );
    // And there is no second row for switching tabs: the visible tab *is* the column's
    // focused window, so the pair that walks a column is the pair that switches tabs.
    assert_eq!(b.action(UP), Some(Action::FocusWindowUp));
    assert_eq!(b.action(DOWN), Some(Action::FocusWindowDown));
    assert_eq!(Action::ToggleTabbed.as_str(), "toggle-tabbed-mode");
}

// ------------------------------------------------------------ collapsing the column

#[test]
fn toggling_collapses_the_column_to_the_visible_tab_at_the_column_geometry() {
    let mut b = Bench::column_of(3);
    assert_eq!(b.on_screen(), thirds(), "an ordinary column, before anything");

    b.press(TABBED);

    // Exactly one window on the desktop, and it has the whole column: however many
    // windows the column holds it takes no more height than one.
    assert_eq!(
        b.on_screen(),
        vec![(3, COLUMN)],
        "the visible tab gets the column's geometry"
    );
    // The other two are **parked, not hidden and not closed**: a position beyond the
    // desktop edge and, by the DPI order rule, no size at all. They are still real
    // windows the model knows, so they are still in the taskbar to be clicked.
    for id in [1, 2] {
        assert_eq!(b.target(id), Some(PARKED), "window {id}");
        assert!(
            b.layout.is_managed(WindowId(id)),
            "window {id} left the desktop, not the model"
        );
    }
}

#[test]
fn a_hidden_tab_is_parked_from_a_rectangle_that_is_fully_on_screen() {
    let mut b = Bench::column_of(3);
    b.press(TABBED);

    // **Presence reason 3, and nothing else.** Every tab is laid out at the column's
    // own rectangle - the parked pair carry the column's `y`, which is the top of a
    // column sitting wholly inside the viewport. Reason 1 has nothing to say about a
    // rectangle like that, and reason 2 nothing about a workspace being looked at: the
    // only fact left parking them is that they are non-visible tabs.
    assert_eq!(b.target(1), Some(PARKED));
    assert_eq!(b.target(2), Some(PARKED));
    assert_eq!(b.target(3), Some(Target::MoveAndSize(COLUMN)));
    assert!(
        COLUMN.intersects(&WORK),
        "the rectangle they were parked from is on screen"
    );
}

#[test]
fn a_tabbed_column_of_one_is_not_a_special_case() {
    let mut b = Bench::column_of(1);
    let alone = vec![(1, COLUMN)];
    assert_eq!(b.on_screen(), alone);

    // Nothing to hide, so the two modes look identical - and nothing is written at all.
    let out = b.press(TABBED);
    assert!(out.is_empty(), "no window moved: {out:?}");
    assert_eq!(b.on_screen(), alone);
}

// ------------------------------------------------------------------ switching tabs

#[test]
fn switching_tabs_shows_the_next_and_parks_the_previous_with_focus_following() {
    let mut b = Bench::column_of(3);
    b.press(TABBED);

    let out = b.press(UP);
    assert_eq!(focused(&out), vec![2], "focus follows the visible tab");
    assert_eq!(b.on_screen(), vec![(2, COLUMN)]);
    assert_eq!(b.target(3), Some(PARKED), "the previous tab parked");

    let out = b.press(UP);
    assert_eq!(focused(&out), vec![1]);
    assert_eq!(b.on_screen(), vec![(1, COLUMN)]);

    // The ends of the tab strip are the ends of the column: the same rule, because it
    // is the same focus.
    let out = b.press(UP);
    assert!(out.is_empty(), "nothing above the first tab: {out:?}");

    let out = b.press(DOWN);
    assert_eq!(focused(&out), vec![2]);
    assert_eq!(b.on_screen(), vec![(2, COLUMN)]);
}

// -------------------------------------------------------------- tucking under the tab

fn tucked(out: &[PlacementIntent]) -> Vec<Participant> {
    out.iter()
        .filter_map(|i| match i {
            PlacementIntent::RaiseCurtain { participants, .. } => Some(participants.clone()),
            _ => None,
        })
        .flatten()
        .filter(|p| p.tucking)
        .collect()
}

/// **A window that becomes a hidden tab slides under the visible one and fades** (the
/// launch video's "stack into tabs"): from where it stood to the column's rectangle,
/// instead of blinking out while the rest of the column moves.
#[test]
fn a_window_becoming_a_hidden_tab_tucks_under_the_visible_one() {
    let mut b = Bench::column_of(3);
    let out = b.press(TABBED);
    let t = tucked(&out);
    assert_eq!(t.iter().map(|p| p.id.0).collect::<Vec<_>>(), vec![1, 2], "{out:?}");
    for p in &t {
        assert_eq!(p.from, thirds()[p.id.0 as usize - 1].1, "it leaves from where it stood");
        assert_eq!(p.to, COLUMN, "it lands under the visible tab");
    }

    // Tucked once: switching tabs tucks the tab just hidden and nobody tucked before.
    let out = b.press(UP);
    assert_eq!(tucked(&out).iter().map(|p| p.id.0).collect::<Vec<_>>(), vec![3]);
}

/// **Sending a window into a tabbed column** (`Win+,`, as niri does it): the window the
/// user is on becomes the visible tab and keeps the focus; the tab it covers tucks under it.
#[test]
fn sending_a_window_into_a_tabbed_column_makes_it_the_visible_tab_and_tucks_the_old_one() {
    let mut b = Bench::column_of(1);
    b.feed(DomainEvent::WindowObserved {
        attrs: attrs(2),
        frame: Rect::new(500.0, 100.0, 300.0, 300.0),
        minimized: false,
        monitor: MON,
        at_ms: 2_000,
    });
    b.feed(DomainEvent::FocusObserved { id: WindowId(1), monitor: MON, has_owner: false, at_ms: 2_001 });
    b.press(TABBED);
    b.press(RIGHT);

    // niri's consume-or-expel: the user is on window 2 and sends it into the tabbed column.
    let out = b.press(SEND_LEFT);
    assert!(!focused(&out).contains(&1), "focus stays on the window the user sent: {out:?}");
    assert_eq!(b.on_screen(), vec![(2, COLUMN)], "the sent window is the visible tab");
    assert_eq!(b.target(1), Some(PARKED), "the old tab is hidden");
    assert_eq!(tucked(&out).iter().map(|p| p.id.0).collect::<Vec<_>>(), vec![1], "and tucks under it");
}

// -------------------------------------------------------------- and back to stacked

#[test]
fn toggling_back_restores_the_height_distribution_by_the_normal_rules() {
    let mut b = Bench::column_of(3);
    b.press(TABBED);
    // Switch tabs first, so what comes back is the distribution and not a snapshot of
    // the arrangement we happened to leave.
    b.press(UP);
    b.press(TABBED);

    assert_eq!(b.on_screen(), thirds(), "auto heights split equally again");
}

#[test]
fn a_fixed_share_survives_a_trip_through_tabbed_mode_untouched() {
    let mut b = Bench::column_of(3);
    // Ticket 28's vertical gesture: window 1 takes half the viewport, the two auto
    // windows split what is left.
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
    let shared = vec![
        (1, Rect::new(0.0, 0.0, THIRD, 450.0)),
        (2, Rect::new(0.0, 450.0, THIRD, 225.0)),
        (3, Rect::new(0.0, 675.0, THIRD, 225.0)),
    ];
    assert_eq!(b.on_screen(), shared);

    // In tabbed mode the share is not consulted: a tab shows at the column's geometry,
    // not at half of it.
    b.press(TABBED);
    b.press(UP);
    b.press(UP);
    assert_eq!(
        b.on_screen(),
        vec![(1, COLUMN)],
        "the tab with the fixed share still gets the whole column"
    );

    // And the share was never anybody's to spend: it is there, unchanged, on the way
    // back out.
    b.press(TABBED);
    assert_eq!(b.on_screen(), shared);
}

// ------------------------------------------------------- no automatic mode switching

#[test]
fn nothing_switches_the_display_mode_by_itself() {
    // Not a window count. Four windows in one column, all four on the desktop.
    let mut b = Bench::column_of(4);
    assert_eq!(b.on_screen().len(), 4, "four windows, four rectangles");

    // Not overflow either. Three of them will not go below 500 px in a 900 px viewport
    // - 2000 px of column in a viewport that can show 900 of it. An over-tall column is
    // legal: it scrolls, by its derived vertical offset, and it does not become tabbed.
    for id in [1, 2, 3] {
        b.refuse_height(id, 500.0);
    }
    // 500 + 500 + 500 + 225 of column, shifted up by the smallest amount that shows the
    // focused window whole: two windows are on the desktop at once, which is a thing a
    // tabbed column cannot do.
    assert_eq!(
        b.on_screen(),
        vec![
            (3, Rect::new(0.0, 175.0, THIRD, 225.0)),
            (4, Rect::new(0.0, 675.0, THIRD, 225.0)),
        ],
        "an over-tall column scrolls; it does not become tabbed"
    );
    // And the two that left the desktop left it by *reason 1* - their own rectangles,
    // each carrying its own place in the column rather than all of them the column's.
    assert_eq!(b.target(1), Some(Target::MoveOnly { x: 1208.0, y: -825.0 }));
    assert_eq!(b.target(2), Some(Target::MoveOnly { x: 1208.0, y: -325.0 }));

    // The user's verb is still the only thing that changes the mode, and it works from
    // exactly this state.
    b.press(TABBED);
    assert_eq!(b.on_screen().len(), 1);
}

#[test]
fn the_mode_belongs_to_the_column_and_travels_with_nothing_else() {
    let mut b = Bench::column_of(3);
    b.press(TABBED);
    assert_eq!(b.on_screen(), vec![(3, COLUMN)]);

    // Expel takes the visible tab out into a column of its own - a **new** column, and
    // a new column is normal. What it left behind is still tabbed, still showing one.
    b.press(Chord {
        vk: VK_OEM_PERIOD,
        modifiers: WIN | SHIFT,
    });
    assert_eq!(
        b.on_screen(),
        vec![
            (2, Rect::new(0.0, 0.0, THIRD, VH)),
            (3, Rect::new(THIRD, 0.0, THIRD, VH)),
        ],
        "the tabbed column shows its new visible tab; the expelled one is ordinary"
    );
    assert_eq!(b.target(1), Some(PARKED), "still a tab of the tabbed column");
}
