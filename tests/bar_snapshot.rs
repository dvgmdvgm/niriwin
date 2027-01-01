//! The bar's snapshot: **the fold on one side, the seam on the other.**
//!
//! Two halves, and they test two different claims.
//!
//! The fold in `model::bar` is a pure function - executables in, pills out - so it is
//! called directly, exactly as the handoff's format and parse functions are. That is
//! where the numbers live: the ceiling of five, the dot form against the framed group,
//! and the cut of an inactive pill.
//!
//! The seam half asserts the other claim, which the fold cannot: that the model **pushes**
//! the right fold for the right monitor, over the same one-way channel the overlay hints
//! use, and stays quiet when nothing about it moved. Nothing here reads a private field,
//! sleeps, or touches Win32 - and nothing here knows an icon, a pixel or a cache exists.
//!
//! The bar's **clicks** are here too, and they are the same kind of test: a click is not a
//! pixel at this seam, it is [`Layout::land`] - a workspace and a window, named. Where the
//! icon was drawn is the shell's arithmetic and is untested by construction; that the
//! command does what the bar promises is not.

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::bar::{pill, pip, BarSnapshot, Pip, FIVE};
use niriwin::model::events::{
    BarSpot, Chord, DomainEvent, MonitorDesc, OverlayEvent, OverlaySurface, PointerPhase,
};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

const MON: MonitorId = MonitorId(1);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);

const EDITOR: &str = r"C:\Program Files\Editor\editor.exe";
const TERM: &str = r"C:\Windows\System32\term.exe";

fn exe(path: &str) -> Option<String> {
    Some(path.to_string())
}

/// A column, as the fold takes one: the window a click on it lands on, and the programs
/// of the windows standing in it.
fn column(window: u64, exes: &[Option<String>]) -> (WindowId, Vec<Option<String>>) {
    (WindowId(window), exes.to_vec())
}

// -------------------------------------------------------------------------------------
// The fold, called directly
// -------------------------------------------------------------------------------------

#[test]
fn a_lone_window_is_one_icon_and_no_dots() {
    // A dot under every single-window column would be a mark that never varies, and a
    // mark that never varies says nothing.
    assert_eq!(
        pip(WindowId(7), &[exe(EDITOR)]),
        Pip::Same {
            exe: exe(EDITOR),
            dots: 0,
            window: WindowId(7)
        }
    );
}

#[test]
fn both_forms_carry_the_column_s_focused_window() {
    // A click on the bar is a landing addressed by **name**, so the picture of a column
    // carries the name of what a click on it lands on - whichever of the two forms it
    // took, because the finger cannot tell them apart.
    let same = pip(WindowId(4), &[exe(TERM), exe(TERM)]);
    let mixed = pip(WindowId(9), &[exe(TERM), exe(EDITOR)]);
    assert!(matches!(
        same,
        Pip::Same {
            window: WindowId(4),
            ..
        }
    ));
    assert!(matches!(
        mixed,
        Pip::Mixed {
            window: WindowId(9),
            ..
        }
    ));
}

#[test]
fn windows_of_one_program_are_one_icon_with_a_dot_each_up_to_five() {
    for n in 2..=FIVE {
        let windows: Vec<_> = (0..n).map(|_| exe(TERM)).collect();
        assert_eq!(
            pip(WindowId(1), &windows),
            Pip::Same {
                exe: exe(TERM),
                dots: n,
                window: WindowId(1)
            },
            "{n} windows of one program"
        );
    }
    // The fifth dot means "five or more": counting by eye stops working past it, so the
    // picture stops changing there too.
    for n in [6usize, 9, 40] {
        let windows: Vec<_> = (0..n).map(|_| exe(TERM)).collect();
        assert_eq!(
            pip(WindowId(1), &windows),
            Pip::Same {
                exe: exe(TERM),
                dots: FIVE,
                window: WindowId(1)
            },
            "{n} windows of one program"
        );
    }
}

#[test]
fn windows_of_different_programs_are_a_framed_group_of_up_to_four() {
    // Sameness is **by executable** and by nothing else. Two windows, two programs: the
    // other form entirely, and the order is the column's own.
    assert_eq!(
        pip(WindowId(1), &[exe(TERM), exe(EDITOR)]),
        Pip::Mixed {
            exes: vec![exe(TERM), exe(EDITOR)],
            more: 0,
            window: WindowId(1)
        }
    );

    let four: Vec<_> = ["a", "b", "c", "d"].iter().map(|p| exe(p)).collect();
    assert_eq!(
        pip(WindowId(1), &four),
        Pip::Mixed {
            exes: four.clone(),
            more: 0,
            window: WindowId(1)
        },
        "four fit in the frame"
    );

    // Past four the group shows one fewer and says how many it left out: a fifth icon
    // inside a frame is narrower than it is legible.
    let six: Vec<_> = ["a", "b", "c", "d", "e", "f"].iter().map(|p| exe(p)).collect();
    assert_eq!(
        pip(WindowId(1), &six),
        Pip::Mixed {
            exes: six[..3].to_vec(),
            more: 3,
            window: WindowId(1)
        }
    );
}

#[test]
fn a_repeated_program_in_a_mixed_column_is_one_icon_not_two() {
    // The frame holds *programs*, not windows: three windows, two of them the same
    // editor, is two icons.
    assert_eq!(
        pip(WindowId(1), &[exe(EDITOR), exe(TERM), exe(EDITOR)]),
        Pip::Mixed {
            exes: vec![exe(EDITOR), exe(TERM)],
            more: 0,
            window: WindowId(1)
        }
    );
}

#[test]
fn windows_whose_executable_could_not_be_read_are_one_unknown_program() {
    // `None` is "could not be read", and the bar has exactly one picture for it - so two
    // unreadable windows are the same unknown program here rather than two of them.
    assert_eq!(
        pip(WindowId(1), &[None, None]),
        Pip::Same {
            exe: None,
            dots: 2,
            window: WindowId(1)
        }
    );
    assert_eq!(
        pip(WindowId(1), &[None, exe(TERM)]),
        Pip::Mixed {
            exes: vec![None, exe(TERM)],
            more: 0,
            window: WindowId(1)
        }
    );
}

#[test]
fn the_active_pill_shows_every_column_and_an_inactive_one_the_first_five() {
    let columns: Vec<_> = (0..7).map(|i| column(i, &[exe(TERM)])).collect();

    // The active workspace showing all of its columns is an invariant of the picture,
    // not a preference: it is the one pill that is never cut.
    let here = pill("3".to_string(), true, &columns);
    assert_eq!(here.columns.len(), 7);
    assert!(!here.faded);

    let there = pill("4".to_string(), false, &columns);
    assert_eq!(there.columns.len(), FIVE);
    assert!(there.faded, "the cut is drawn as a fade, not as a +n");
}

#[test]
fn an_inactive_pill_that_fits_is_not_faded() {
    // The fade marks a cut. A pill of exactly five columns lost nothing, so there is
    // nothing to mark.
    let columns: Vec<_> = (0..FIVE as u64).map(|i| column(i, &[exe(TERM)])).collect();
    let p = pill("2".to_string(), false, &columns);
    assert_eq!(p.columns.len(), FIVE);
    assert!(!p.faded);
}

#[test]
fn an_empty_workspace_is_a_pill_with_a_label_and_nothing_in_it() {
    // Most of the ten are empty most of the time, so this is the common pill and not the
    // edge case it used to be - and it must still carry its label, or a named empty
    // workspace is mute and an unnamed one cannot be aimed at by number.
    let p = pill("web".to_string(), false, &[]);
    assert_eq!(p.label, "web");
    assert!(p.columns.is_empty());
    assert!(!p.faded);
}

// -------------------------------------------------------------------------------------
// The seam
// -------------------------------------------------------------------------------------

fn monitors() -> Vec<MonitorDesc> {
    vec![MonitorDesc {
        id: MON,
        bounds: DESKTOP,
        work_area: DESKTOP,
        scale: 1.0,
        primary: true,
        key: None,
    }]
}

fn attrs(id: u64, program: &str) -> WindowAttrs {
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
        identity: Identity {
            class: Some("Window".to_string()),
            exe: exe(program),
            title: Some(String::new()),
        },
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    /// What each monitor's bar is showing right now, replayed from the snapshots the
    /// model published. A snapshot is the whole picture, so this is the standing bar and
    /// never merely the last thing said about it.
    bars: BTreeMap<MonitorId, BarSnapshot>,
    /// Whether the last event published a snapshot at all - the one thing a memo of the
    /// standing picture cannot answer.
    spoke: bool,
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            bars: BTreeMap::new(),
            spoke: false,
        };
        b.feed(DomainEvent::Topology {
            monitors: monitors(),
            desktop: DESKTOP,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        self.absorb(&out);
        out
    }

    /// The same bookkeeping for intents the model answered to a **verb of its own** -
    /// the workspace switch and the overview session come in through public doors, not
    /// through an event.
    fn absorb(&mut self, out: &[PlacementIntent]) {
        self.spoke = false;
        for i in out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::Bar(s) => {
                    self.spoke = true;
                    self.bars.insert(s.monitor, s.clone());
                }
                _ => {}
            }
        }
    }

    fn born(&mut self, id: u64, program: &str, x: f64, at_ms: u64) {
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, program),
            frame: Rect::new(x, 100.0, 400.0, 600.0),
            minimized: false,
            monitor: MON,
            at_ms,
        });
    }

    fn focus(&mut self, id: u64, at_ms: u64) {
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor: MON,
            has_owner: false,
            at_ms,
        });
    }

    fn press(&mut self, action: Action, at_ms: u64) -> Vec<PlacementIntent> {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    return self.feed(DomainEvent::Key { chord, at_ms });
                }
            }
        }
        panic!("{action} is not in the default table");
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

    fn pills(&self) -> Vec<(String, bool, Vec<Pip>)> {
        self.bars
            .get(&MON)
            .map(|s| {
                s.pills
                    .iter()
                    .map(|p| (p.label.clone(), p.active, p.columns.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The floating windows the bar is showing, by name.
    fn floats(&self) -> Vec<WindowId> {
        self.bars
            .get(&MON)
            .map(|s| s.floats.iter().map(|(id, _)| *id).collect())
            .unwrap_or_default()
    }

    /// What the layer indicator is saying. A **value** in the picture, not a getter on
    /// the layer - which is the whole reason the bar needed no core edit for it.
    fn sunken(&self) -> bool {
        self.bars.get(&MON).is_some_and(|s| s.sunken)
    }

    /// A click on the bar, as the model hears it: a workspace and a window, named. The
    /// pixels the shell resolved this from are below the seam and are not tested.
    fn click(&mut self, ws: usize, window: Option<u64>, at_ms: u64) -> Vec<PlacementIntent> {
        self.spot(
            BarSpot::Land {
                workspace: ws,
                window: window.map(WindowId),
            },
            at_ms,
        )
    }

    /// One spot on the bar, released - the whole of what the bar reports. It has no
    /// gesture: one left click, one command (ticket 3).
    fn spot(&mut self, spot: BarSpot, at_ms: u64) -> Vec<PlacementIntent> {
        self.feed(DomainEvent::Overlay {
            event: OverlayEvent {
                surface: OverlaySurface::Bar {
                    monitor: MON,
                    spot,
                },
                phase: PointerPhase::Up,
                // The bar names rather than points; the position rides along unread.
                at: (0.0, 0.0),
            },
            at_ms,
        })
    }
}

/// The window a column's picture names, whichever of the two forms it took.
fn window_of(pip: &Pip) -> WindowId {
    match pip {
        Pip::Same { window, .. } | Pip::Mixed { window, .. } => *window,
    }
}

/// **The ten pills a monitor always has**, with the leading ones a test names spliced in.
/// Every slot a test does not mention is a bare pill wearing its own 1-based number and
/// carrying nothing, because the ten are always there (ADR 0003) - which is what saves
/// each assertion below from spelling out eight empty tuples.
fn ten(head: &[(&str, bool, Vec<Pip>)]) -> Vec<(String, bool, Vec<Pip>)> {
    (0..10)
        .map(|i| match head.get(i) {
            Some((label, active, columns)) => ((*label).to_string(), *active, columns.clone()),
            None => ((i + 1).to_string(), false, Vec::new()),
        })
        .collect()
}

#[test]
fn a_bare_monitor_publishes_ten_empty_pills_numbered_one_to_ten() {
    // R-11. The ten exist from the moment the monitor is known, so a monitor with
    // nothing on it is already a bar with the whole set on it - and the nine bare labels
    // are the only thing that tells the user those slots are there to be jumped to.
    let b = Bench::new();
    assert_eq!(b.pills(), ten(&[("1", true, Vec::new())]));
}

#[test]
fn the_snapshot_carries_the_columns_of_every_workspace_of_the_monitor() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    // The window lands on the first of the ten, and nothing is born below it.
    assert_eq!(
        b.pills(),
        ten(&[(
            "1",
            true,
            vec![Pip::Same {
                exe: exe(EDITOR),
                dots: 0,
                window: WindowId(1)
            }]
        )])
    );

    // Looking one workspace down moves the highlight and nothing else - the pill of the
    // workspace nobody is looking at still says what stands in it, which is the whole
    // reason the bar exists.
    let out = b.layout.switch_workspace(MON, true, 20);
    b.absorb(&out);
    let pills = b.pills();
    assert!(!pills[0].1, "the first workspace is no longer active");
    assert!(pills[1].1, "the viewport is on the second");
    assert_eq!(
        pills[0].2,
        vec![Pip::Same {
            exe: exe(EDITOR),
            dots: 0,
            window: WindowId(1)
        }],
        "an inactive pill still shows its columns"
    );
}

#[test]
fn a_collapsed_column_leaves_the_bar_and_comes_back_with_its_window() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.settle(10);
    assert_eq!(b.pills()[0].2.len(), 2, "two columns, two pictures");

    // The column gave up its width on the strip; the bar is a picture of the strip, so
    // it gives up its place there too. A pill still carrying it would say a column
    // stands where the user can plainly see there is none.
    b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(2),
        minimized: true,
        at_ms: 20,
    });
    assert_eq!(
        b.pills()[0].2,
        vec![Pip::Same {
            exe: exe(EDITOR),
            dots: 0,
            window: WindowId(1)
        }],
        "the minimized column left the bar"
    );

    b.feed(DomainEvent::MinimizedChanged {
        id: WindowId(2),
        minimized: false,
        at_ms: 21,
    });
    assert_eq!(b.pills()[0].2.len(), 2, "and comes back in its own slot");
    assert_eq!(window_of(&b.pills()[0].2[1]), WindowId(2));
}

#[test]
fn a_named_workspace_wears_its_name_and_the_rest_wear_their_number() {
    let mut b = Bench::new();
    b.layout.name_workspace(MON, 0, "web");
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    let labels: Vec<String> = b.pills().into_iter().map(|(l, _, _)| l).collect();
    assert_eq!(
        labels,
        vec!["1 \u{00B7} web", "2", "3", "4", "5", "6", "7", "8", "9", "10"],
        "a name labels one of the ten behind its number; the other nine wear the number alone"
    );
}

/// **A `[[workspace]]` edit is on the bar at the next Apply**, not at the next start - and
/// it is only ever a label: the window standing on the first slot stays there through an
/// add, a move to another slot with a rename, and a removal.
#[test]
fn named_workspaces_follow_every_apply_and_the_windows_stay_put() {
    use niriwin::model::config::{Config, Output};
    let mut b = Bench::new();
    b.layout.set_outputs(&[Output {
        name: r"\\.\DISPLAY1".to_string(),
        id: MON,
        primary: true,
        key: None,
        label: None,
    }]);
    b.born(1, EDITOR, 0.0, 1);
    b.settle(2);
    let apply = |b: &mut Bench, toml: &str, at_ms: u64| {
        b.feed(DomainEvent::Configured {
            config: Box::new(Config::parse(toml)),
            at_ms,
        });
        b.pills()
    };
    let labels = |p: &[(String, bool, Vec<Pip>)]| -> Vec<String> {
        p.iter().take(4).map(|(l, _, _)| l.clone()).collect()
    };

    let p = apply(&mut b, "[[workspace]]\nname = \"web\"\nslot = 2\n", 10);
    assert_eq!(labels(&p), vec!["1", "2 \u{00B7} web", "3", "4"], "added: labelled at once");
    assert_eq!(p[0].2.len(), 1, "the window is still on the first slot");

    let p = apply(&mut b, "[[workspace]]\nname = \"mail\"\nslot = 3\n", 20);
    assert_eq!(
        labels(&p),
        vec!["1", "2", "3 \u{00B7} mail", "4"],
        "moved and renamed: the old slot drops the label, the new one wears the new name"
    );
    assert_eq!(p[0].2.len(), 1, "and the window did not follow the label");

    let p = apply(&mut b, "", 30);
    assert_eq!(labels(&p), vec!["1", "2", "3", "4"], "removed: no label anywhere");
    assert_eq!(p[0].2.len(), 1);
}

#[test]
fn a_column_of_two_programs_reads_as_a_framed_group_and_of_one_as_dots() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.focus(1, 3);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, 4);
    b.press(Action::ConsumeOrExpelWindowLeft, 4);
    b.settle(20);
    // Two programs in one column: the framed form, in the column's own order. Which
    // window it is named by is a different claim and is tested on its own below.
    assert!(
        matches!(
            &b.pills()[0].2[..],
            [Pip::Mixed { exes, more: 0, .. }] if *exes == vec![exe(EDITOR), exe(TERM)]
        ),
        "{:?}",
        b.pills()[0].2
    );

    // The same shape with the same program twice is the other form entirely - and it is
    // the executable that decided, not the class, which both windows share.
    let mut c = Bench::new();
    c.born(1, TERM, 0.0, 1);
    c.born(2, TERM, 500.0, 2);
    c.focus(1, 3);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    c.press(Action::FocusColumnRight, 4);
    c.press(Action::ConsumeOrExpelWindowLeft, 4);
    c.settle(20);
    assert!(
        matches!(
            &c.pills()[0].2[..],
            [Pip::Same { exe: e, dots: 2, .. }] if *e == exe(TERM)
        ),
        "{:?}",
        c.pills()[0].2
    );
}

#[test]
fn a_column_s_icon_names_the_window_the_column_is_showing() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.focus(1, 3);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, 4);
    b.press(Action::ConsumeOrExpelWindowLeft, 4);
    b.settle(20);

    // The bar draws columns, so a click on one has to land on **something** - and the
    // only honest answer is the window the column is already showing. Reality reports a
    // focus, the column's visible window follows it, and the bar follows that.
    b.focus(2, 30);
    b.settle(40);
    assert_eq!(window_of(&b.pills()[0].2[0]), WindowId(2));
    b.focus(1, 50);
    b.settle(60);
    assert_eq!(window_of(&b.pills()[0].2[0]), WindowId(1));
}

#[test]
fn the_display_mode_is_nowhere_on_the_bar() {
    let mut b = Bench::new();
    b.born(1, TERM, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.focus(1, 3);
    // The right-hand neighbour joins this column, focused: one step right, then sent left.
    b.press(Action::FocusColumnRight, 4);
    b.press(Action::ConsumeOrExpelWindowLeft, 4);
    b.settle(20);
    let before = b.pills();

    // Tabbed and normal read identically there (CONTEXT.md). This is not a filter
    // downstream: the snapshot has no word for the mode, so the picture cannot move.
    b.press(Action::ToggleTabbed, 30);
    b.settle(40);
    assert_eq!(b.pills(), before);
}

#[test]
fn a_pass_that_changed_nothing_about_the_bar_says_nothing() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    assert!(b.spoke, "the first window has to reach the bar");
    b.settle(10);

    // The snapshot is recomputed by every pass, and a pass that placed nothing must stay
    // silent - the memo is what buys that, exactly as the overlay's does.
    b.feed(DomainEvent::Tick { at_ms: 50 });
    assert!(!b.spoke);
    b.feed(DomainEvent::Tick { at_ms: 60 });
    assert!(!b.spoke);
}

#[test]
fn the_snapshot_does_not_move_while_overview_is_up() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.settle(10);
    let standing = b.pills();

    // Overview mutates the model and emits nothing at all until it closes, so the bar
    // is unchanged for the whole session by the same door - and the bar stays on screen
    // throughout, because it is not of the overlay family.
    let out = b.layout.toggle_overview(100);
    assert!(
        !out.iter().any(|i| matches!(i, PlacementIntent::Bar(_))),
        "opening overview republished the bar"
    );
    b.feed(DomainEvent::Tick { at_ms: 110 });
    assert!(!b.spoke);
    assert_eq!(b.pills(), standing);
}

// -------------------------------------------------------------------------------------
// The floating layer on the bar
// -------------------------------------------------------------------------------------

#[test]
fn the_bar_shows_the_floating_windows_of_the_workspace_on_screen() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.focus(1, 2);
    b.press(Action::ToggleWindowFloating, 3);
    b.settle(20);
    // Overview's rows carry no floats at all, so this is the only place a float is
    // visible while overview is up - and a float that is sunken or buried under a column
    // is findable here whatever it is under.
    assert_eq!(b.floats(), vec![WindowId(1)]);
    assert!(
        b.pills()[0].2.is_empty(),
        "a float is not a column and has no pill of its own"
    );

    // "The workspace I am looking at", and not one word more: the layer belongs to a
    // workspace, and the bar shows the one on screen.
    let out = b.layout.switch_workspace(MON, true, 30);
    b.absorb(&out);
    assert!(b.floats().is_empty());
}

#[test]
fn the_layer_indicator_is_permanent_and_toggles_both_ways() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.focus(1, 2);
    b.press(Action::ToggleWindowFloating, 3);
    b.settle(20);
    assert!(!b.sunken(), "raised is the state a desktop starts in");

    // The keyboard verb opens no placement episode, so the bar has to be told by the
    // gesture itself - an indicator that only caught up on the next window move would
    // be an indicator that lies for as long as nothing happens.
    b.press(Action::ToggleFloatingLayer, 30);
    assert!(b.sunken());

    // **Both ways**, and from the bar: this is the door the indicator's own click uses,
    // and it is a different door from the keyboard verb on purpose.
    let out = b.spot(BarSpot::Layer, 40);
    let _ = &out;
    assert!(!b.sunken());
}

#[test]
fn the_layer_indicator_is_inert_while_overview_is_up() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.focus(1, 2);
    b.press(Action::ToggleWindowFloating, 3);
    b.settle(20);

    let out = b.layout.toggle_overview(100);
    b.absorb(&out);
    // Sinking the layer is a write to the real desktop, and overview's contract is that
    // it mutates the model and nothing else. This is the one thing on the bar that does
    // not work there.
    let out = b.spot(BarSpot::Layer, 110);
    assert!(out.is_empty(), "{out:?}");
    assert!(!b.sunken());
}

// -------------------------------------------------------------------------------------
// The landing: a click on the bar, as three names
// -------------------------------------------------------------------------------------

#[test]
fn a_click_on_a_pill_switches_to_that_workspace() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    // A pill's label names the workspace and nothing in it - which is also the one way
    // to reach an empty workspace with the mouse.
    b.click(1, None, 20);
    let pills = b.pills();
    assert!(!pills[0].1);
    assert!(pills[1].1, "the viewport moved to the workspace clicked");
}

/// The curtains a pass raised, in order - which is what the shell animates.
fn raises(out: &[PlacementIntent]) -> Vec<PlacementIntent> {
    out.iter().filter(|i| matches!(i, PlacementIntent::RaiseCurtain { .. })).cloned().collect()
}

#[test]
fn a_click_on_a_pill_plays_the_same_switch_as_the_hotkey() {
    // The hotkey slid the workspace out as a block; the click used to cut to the new one.
    let run = |go: &dyn Fn(&mut Bench) -> Vec<PlacementIntent>| {
        let mut b = Bench::new();
        b.born(1, EDITOR, 0.0, 1);
        b.settle(10);
        raises(&go(&mut b))
    };
    let key = run(&|b| b.press(Action::FocusWorkspace(1), 20));
    let click = run(&|b| b.click(1, None, 20));
    assert!(!key.is_empty(), "the hotkey raises a curtain");
    assert_eq!(click, key);
}

#[test]
fn a_click_on_a_column_switches_workspace_and_focuses_it_in_one_action() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    let out = b.layout.switch_workspace(MON, true, 20);
    b.absorb(&out);
    b.born(2, TERM, 0.0, 30);
    b.settle(40);
    assert!(b.pills()[1].1, "the viewport is on the second workspace");

    // One action, not two: the bar is a navigation surface rather than a readout, so the
    // workspace and the focus move together.
    let out = b.click(0, Some(1), 50);
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(1))),
        "{out:?}"
    );
    assert!(b.pills()[0].1);
}

#[test]
fn a_click_on_a_float_focuses_that_window_and_raises_the_layer() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.focus(2, 3);
    b.press(Action::ToggleWindowFloating, 4);
    b.settle(20);
    b.press(Action::ToggleFloatingLayer, 30);
    assert!(b.sunken(), "the float is out of sight");

    // The whole point of the icons: a sunken float is one click away, and focusing one
    // raises its layer - there is no arrangement where one float is up while the rest of
    // its layer is down.
    let out = b.click(0, Some(2), 40);
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(2))),
        "{out:?}"
    );
    assert!(!b.sunken());
}

#[test]
fn a_bar_click_while_overview_is_up_lands_and_closes_in_the_same_turn() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    let out = b.layout.switch_workspace(MON, true, 20);
    b.absorb(&out);
    b.born(2, TERM, 0.0, 30);
    b.settle(40);

    let out = b.layout.toggle_overview(100);
    b.absorb(&out);
    assert!(b.layout.overview_open());

    // The bar stays live under a raised overview, and a click on it is not a second exit
    // from the session: the landing is written into the model, and the one relayout
    // closing performs is what puts it on the desktop.
    let out = b.click(0, Some(1), 110);
    assert!(!b.layout.overview_open(), "the landing closed overview");
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::OverviewClose { .. })),
        "{out:?}"
    );
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(1))),
        "{out:?}"
    );
    // And the bar caught up in the same turn, because closing relaid the strip.
    assert!(b.pills()[0].1);
}

#[test]
fn a_landing_on_a_window_that_is_not_there_is_not_a_landing() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    let standing = b.pills();

    // A surface publishes a picture and a finger comes down on it a moment later. A name
    // that is on neither this workspace's strip nor its layer is a click on a picture
    // that has moved on, and the viewport must not move for it.
    let out = b.click(1, Some(1), 20);
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(b.pills(), standing);

    // And a workspace past the end is the same refusal. Past the end now means past the
    // ten - the tenth slot is a real pill and a real landing - so this aims at a slot no
    // pill was ever published for. A workspace born by an index would be trimmed off the
    // tail on the same turn, so the bar would grow a pill and lose it again in one click.
    let out = b.click(12, None, 30);
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(b.pills(), standing);
}

// -------------------------------------------------------------------------------------
// The content drag: the load enters the bar, and the bar shows the zones
// -------------------------------------------------------------------------------------

use niriwin::model::bar::{Zone, ZoneState};
use niriwin::model::config::Config;
use niriwin::model::events::{ContentDragEvent, MouseButton, PointerInput, ZoneSpot};
use niriwin::model::input::VK_ESCAPE;

const MON2: MonitorId = MonitorId(2);

fn enter(b: &mut Bench, monitor: MonitorId, shelvable: bool, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::ContentDrag {
        event: ContentDragEvent::Enter { monitor, shelvable },
        at_ms,
    })
}

fn button_up(b: &mut Bench, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Button {
            button: MouseButton::Left,
            down: false,
        },
        at_ms,
    })
}

fn zones(b: &Bench, monitor: MonitorId) -> Vec<(ZoneSpot, ZoneState)> {
    b.bars[&monitor].zones.iter().map(|z: &Zone| (z.spot, z.state)).collect()
}

fn configured(b: &mut Bench, edit: impl FnOnce(&mut Config), at_ms: u64) {
    let mut config = Config::default();
    edit(&mut config);
    b.feed(DomainEvent::Configured {
        config: Box::new(config),
        at_ms,
    });
}

use ZoneSpot::Shelf;
use ZoneState::{Idle, Refused};

#[test]
fn a_load_entering_the_bar_swaps_the_pills_for_the_zones() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    assert!(b.bars[&MON].zones.is_empty(), "no drag, no zones");

    configured(&mut b, |c| c.content_drag.shelf = true, 15);
    let out = enter(&mut b, MON, false, 20);
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Bar(_))));
    assert_eq!(zones(&b, MON), vec![(Shelf, Refused)]);
    assert!(b.bars[&MON].pills.is_empty(), "the zones stand instead of the pills");
}

#[test]
fn each_zone_is_there_only_if_its_switch_is_on() {
    let mut b = Bench::new();
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    enter(&mut b, MON, false, 20);
    assert_eq!(zones(&b, MON), vec![(Shelf, Refused)]);
    button_up(&mut b, 30);

    configured(&mut b, |c| c.content_drag.shelf = false, 40);
    enter(&mut b, MON, false, 50);
    assert!(zones(&b, MON).is_empty());
}

#[test]
fn the_shelf_zone_refuses_a_load_with_nothing_to_keep() {
    let mut b = Bench::new();
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    enter(&mut b, MON, false, 20);
    assert_eq!(
        zones(&b, MON),
        vec![(Shelf, Refused)]
    );
    button_up(&mut b, 30);
    enter(&mut b, MON, true, 40);
    assert!(zones(&b, MON).contains(&(Shelf, Idle)));
}

#[test]
fn with_every_bar_switch_off_a_load_entering_the_bar_changes_nothing() {
    let mut b = Bench::new();
    configured(
        &mut b,
        |c| {
            c.content_drag.shelf = false;
        },
        5,
    );
    let out = enter(&mut b, MON, true, 20);
    assert!(out.is_empty(), "{out:?}");
    assert!(b.bars[&MON].zones.is_empty());
    assert!(!b.pills().is_empty());
    assert!(b.layout.content_drag_open(), "the bar still witnesses the load");
}

#[test]
fn leaving_the_bar_keeps_the_zones_and_the_button_coming_up_ends_them() {
    let mut b = Bench::new();
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    enter(&mut b, MON, false, 20);
    let out = b.feed(DomainEvent::ContentDrag {
        event: ContentDragEvent::Leave { monitor: MON },
        at_ms: 30,
    });
    assert!(out.is_empty(), "{out:?}");
    assert!(!b.bars[&MON].zones.is_empty(), "the zones outlive the load's visit");

    let out = button_up(&mut b, 40);
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Bar(_))));
    assert!(b.bars[&MON].zones.is_empty());
    assert_eq!(b.pills().len(), 10, "the pills are back");
}

#[test]
fn esc_ends_the_drag_too() {
    let mut b = Bench::new();
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    enter(&mut b, MON, false, 20);
    assert!(b.layout.content_drag_open());
    b.feed(DomainEvent::Key {
        chord: Chord { vk: VK_ESCAPE, modifiers: 0 },
        at_ms: 30,
    });
    assert!(!b.layout.content_drag_open());
    assert!(b.bars[&MON].zones.is_empty());
}

#[test]
fn a_drop_that_never_entered_a_bar_changes_nothing() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    let out = button_up(&mut b, 20);
    assert!(out.iter().all(|i| !matches!(i, PlacementIntent::Bar(_))), "{out:?}");
    // Over and leave without an enter are nobody's business either.
    for event in [
        ContentDragEvent::Over { monitor: MON, spot: Some(Shelf) },
        ContentDragEvent::Leave { monitor: MON },
    ] {
        let out = b.feed(DomainEvent::ContentDrag { event, at_ms: 30 });
        assert!(out.is_empty(), "{out:?}");
    }
    assert!(!b.layout.content_drag_open());
}

#[test]
fn each_monitor_shows_zones_once_the_load_has_entered_its_bar() {
    let mut b = Bench::new();
    let mut two = monitors();
    two.push(MonitorDesc {
        id: MON2,
        bounds: Rect::new(1200.0, 0.0, 1200.0, 900.0),
        work_area: Rect::new(1200.0, 0.0, 1200.0, 900.0),
        scale: 1.0,
        primary: false,
        key: None,
    });
    b.feed(DomainEvent::Topology {
        monitors: two,
        desktop: Rect::new(0.0, 0.0, 2400.0, 900.0),
        at_ms: 1,
    });
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    enter(&mut b, MON, false, 20);
    assert!(!b.bars[&MON].zones.is_empty());
    assert!(b.bars[&MON2].zones.is_empty(), "the other bar has not been entered");

    enter(&mut b, MON2, false, 30);
    assert!(!b.bars[&MON].zones.is_empty(), "the first keeps its zones");
    assert!(!b.bars[&MON2].zones.is_empty());

    button_up(&mut b, 40);
    assert!(b.bars[&MON].zones.is_empty() && b.bars[&MON2].zones.is_empty());
}

// -------------------------------------------------------------------------------------
// Holds: the load stays on one zone for the hold time
// -------------------------------------------------------------------------------------

fn over(b: &mut Bench, spot: Option<ZoneSpot>, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::ContentDrag {
        event: ContentDragEvent::Over { monitor: MON, spot },
        at_ms,
    })
}

// -------------------------------------------------------------------------------------
// The shelf takes the load
// -------------------------------------------------------------------------------------

use niriwin::model::events::LoadItem;

fn drop_on_bar(b: &mut Bench, items: Vec<LoadItem>, at_ms: u64) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::ContentDrag {
        event: ContentDragEvent::Drop { monitor: MON, items },
        at_ms,
    })
}

#[test]
fn a_hold_ends_with_the_drag() {
    let mut b = Bench::new();
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    enter(&mut b, MON, true, 20);
    over(&mut b, Some(Shelf), 100);
    button_up(&mut b, 200);
    enter(&mut b, MON, false, 250);
    assert!(zones(&b, MON).iter().all(|z| z.1 != ZoneState::Held));
}

fn shelf_on(b: &mut Bench) {
    configured(b, |c| c.content_drag.shelf = true, 5);
}

use niriwin::model::config::ShelfButton;

/// The bar's Shelf button as published: where it sits and how many items it counts.
fn button(b: &Bench) -> Option<(ShelfButton, usize)> {
    b.bars[&MON].shelf.map(|s| (s.at, s.count))
}

#[test]
fn the_button_follows_the_position_setting_and_redraws_when_it_changes() {
    let mut b = Bench::new();
    assert_eq!(button(&b), None, "shelf off: no button");
    configured(&mut b, |c| c.content_drag.shelf = true, 5);
    assert_eq!(button(&b), Some((ShelfButton::Right, 0)));
    configured(
        &mut b,
        |c| {
            c.content_drag.shelf = true;
            c.shelf.button = ShelfButton::Centre;
        },
        6,
    );
    assert_eq!(button(&b), Some((ShelfButton::Centre, 0)));
}

#[test]
fn an_empty_shelf_that_is_on_opens_its_panel_from_the_button() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    shelf_on(&mut b);
    let list = list_of(&click(&mut b, COUNT)).unwrap().expect("open while empty");
    assert!(list.cards.is_empty());
    assert_eq!(list_of(&click(&mut b, COUNT)), Some(None));
    configured(&mut b, |c| c.content_drag.shelf = false, 40);
    assert_eq!(list_of(&click(&mut b, COUNT)), None, "off: nothing opens");
}

#[test]
fn a_drop_on_the_shelf_keeps_the_item_and_closes_the_drag_with_nothing_focused() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    shelf_on(&mut b);
    enter(&mut b, MON, true, 20);
    let files = LoadItem::Files(vec![r"C:\a.txt".into(), r"C:\b.txt".into()], 0, false);
    let out = drop_on_bar(&mut b, vec![files.clone()], 30);
    assert!(out.iter().all(|i| !matches!(i, PlacementIntent::Focus { .. })), "{out:?}");
    assert!(!b.layout.content_drag_open());
    assert!(b.bars[&MON].zones.is_empty());
    let shelf = b.layout.shelf();
    assert_eq!(shelf.len(), 1);
    assert_eq!(shelf[0].load, files);
}

#[test]
fn items_keep_their_order_and_get_distinct_ids() {
    let mut b = Bench::new();
    shelf_on(&mut b);
    for (i, item) in [LoadItem::Text("hi".into()), LoadItem::Link("https://x.y".into())]
        .into_iter()
        .enumerate()
    {
        enter(&mut b, MON, true, 20 + i as u64);
        drop_on_bar(&mut b, vec![item], 30 + i as u64);
    }
    let shelf = b.layout.shelf();
    assert_eq!(shelf[0].load, LoadItem::Text("hi".into()));
    assert_eq!(shelf[1].load, LoadItem::Link("https://x.y".into()));
    assert_ne!(shelf[0].id, shelf[1].id);
}

#[test]
fn a_non_empty_shelf_shows_its_count_in_a_drag_and_out_of_one() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    shelf_on(&mut b);
    assert_eq!(button(&b), Some((ShelfButton::Right, 0)), "on and empty: the button, no count");
    enter(&mut b, MON, true, 20);
    drop_on_bar(&mut b, vec![LoadItem::Text("a".into())], 30);
    // Out of a drag: the ordinary snapshot, pills and all, carries the count.
    assert_eq!(button(&b), Some((ShelfButton::Right, 1)));
    assert!(!b.bars[&MON].pills.is_empty());
    // In a drag: the Shelf zone carries it.
    enter(&mut b, MON, true, 40);
    let zone = b.bars[&MON].zones.iter().find(|z| z.spot == Shelf).unwrap();
    assert_eq!(zone.count, 1);
}

#[test]
fn a_drop_after_the_button_up_still_republishes_the_count() {
    // The hook's button-up reaches the model before OLE's Drop does.
    use niriwin::model::events::{MouseButton, PointerInput};
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.settle(10);
    shelf_on(&mut b);
    enter(&mut b, MON, true, 20);
    b.feed(DomainEvent::Pointer {
        input: PointerInput::Button { button: MouseButton::Left, down: false },
        at_ms: 25,
    });
    drop_on_bar(&mut b, vec![LoadItem::Text("a".into())], 30);
    assert_eq!(button(&b), Some((ShelfButton::Right, 1)));
}

#[test]
fn a_drop_with_nothing_to_keep_or_with_the_shelf_off_keeps_nothing() {
    let mut b = Bench::new();
    enter(&mut b, MON, true, 20); // shelf off: the drag opens for the other zones
    drop_on_bar(&mut b, vec![LoadItem::Text("a".into())], 30);
    assert!(b.layout.shelf().is_empty());

    shelf_on(&mut b);
    enter(&mut b, MON, false, 40);
    drop_on_bar(&mut b, Vec::new(), 50);
    assert!(b.layout.shelf().is_empty());
}

#[test]
fn with_the_shelf_switched_off_there_is_no_count() {
    let mut b = Bench::new();
    shelf_on(&mut b);
    enter(&mut b, MON, true, 20);
    drop_on_bar(&mut b, vec![LoadItem::Text("a".into())], 30);
    configured(&mut b, |c| c.content_drag.shelf = false, 40);
    assert_eq!(button(&b), None);
    enter(&mut b, MON, true, 50);
    assert!(b.bars[&MON].zones.iter().all(|z| z.spot != Shelf && z.count == 0));
}

// -------------------------------------------------------------------------------------
// The shelf's list, and carrying an item out
// -------------------------------------------------------------------------------------

use niriwin::model::bar::{PanelAnchor, PanelOpen, ShelfGroup, ShelfPanel};
use niriwin::model::events::ShelfSpot;

fn press(b: &mut Bench, surface: OverlaySurface, phase: PointerPhase, at: (f64, f64)) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::Overlay { event: OverlayEvent { surface, phase, at }, at_ms: 100 })
}

fn click(b: &mut Bench, surface: OverlaySurface) -> Vec<PlacementIntent> {
    press(b, surface, PointerPhase::Down, (10.0, 10.0));
    press(b, surface, PointerPhase::Up, (10.0, 10.0))
}

fn list_of(out: &[PlacementIntent]) -> Option<Option<ShelfPanel>> {
    out.iter().find_map(|i| match i {
        PlacementIntent::ShelfPanel(l) => Some(l.clone()),
        _ => None,
    })
}

fn shelved(items: Vec<LoadItem>) -> Bench {
    let mut b = Bench::new();
    shelf_on(&mut b);
    enter(&mut b, MON, true, 20);
    drop_on_bar(&mut b, items, 30);
    b
}

fn labels(l: &ShelfPanel) -> Vec<&str> {
    l.cards.iter().map(|c| c.name.as_str()).collect()
}

const COUNT: OverlaySurface = OverlaySurface::Bar { monitor: MON, spot: BarSpot::Shelf };

#[test]
fn a_click_on_the_count_opens_the_list_and_another_closes_it() {
    let mut b = shelved(vec![
        LoadItem::Files(vec![r"C:\x\a.txt".into(), r"C:\y\b.png".into()], 0, false),
        LoadItem::Text("hello world".into()),
        LoadItem::Link("https://example.com/p".into()),
    ]);
    let list = list_of(&click(&mut b, COUNT)).unwrap().expect("open");
    assert_eq!(list.monitor, MON);
    assert_eq!(list.why, PanelOpen::Click);
    // Newest first.
    assert_eq!(labels(&list), ["example.com/p", "hello world", "a.txt"]);
    assert_eq!(list_of(&click(&mut b, COUNT)), Some(None));
}

fn bind_shelf_hotkey(b: &mut Bench) {
    let cfg = niriwin::model::config::Config::parse("[bindings]
toggle-shelf-panel = \"Ctrl+Alt+Shift+F24\"
");
    let mut cfg = cfg;
    cfg.content_drag.shelf = true;
    b.feed(DomainEvent::Configured { config: Box::new(cfg), at_ms: 40 });
}

#[test]
fn the_hotkey_opens_the_panel_on_the_focused_monitor_from_the_button_and_again_closes_it() {
    let mut b = shelved(vec![LoadItem::Text("hello".into())]);
    bind_shelf_hotkey(&mut b);
    let list = list_of(&b.press(Action::ToggleShelfPanel, 50)).unwrap().expect("open");
    assert_eq!(list.monitor, MON);
    assert_eq!(list.anchor, niriwin::model::bar::PanelAnchor::Button);
    assert_eq!(list_of(&b.press(Action::ToggleShelfPanel, 60)), Some(None));
}

#[test]
fn the_hotkey_does_nothing_with_the_shelf_off() {
    let mut b = Bench::new();
    let mut cfg = niriwin::model::config::Config::parse("[bindings]
toggle-shelf-panel = \"Ctrl+Alt+Shift+F24\"
");
    cfg.content_drag.shelf = false;
    b.feed(DomainEvent::Configured { config: Box::new(cfg), at_ms: 5 });
    assert_eq!(list_of(&b.press(Action::ToggleShelfPanel, 50)), None);
}

#[test]
fn a_long_text_reads_as_its_start_on_one_line() {
    let mut b = shelved(vec![LoadItem::Text(format!("first line\nsecond {}", "x".repeat(200)))]);
    let list = list_of(&click(&mut b, COUNT)).unwrap().unwrap();
    assert_eq!(labels(&list), ["first line"]);
    let mut b = shelved(vec![LoadItem::Text("y".repeat(200))]);
    let list = list_of(&click(&mut b, COUNT)).unwrap().unwrap();
    assert!(list.cards[0].name.chars().count() <= 61 && list.cards[0].name.ends_with('\u{2026}'));
}

#[test]
fn the_cross_removes_an_item_and_the_last_one_closes_the_list() {
    let mut b = shelved(vec![LoadItem::Text("a".into()), LoadItem::Text("b".into())]);
    let list = list_of(&click(&mut b, COUNT)).unwrap().unwrap();
    let newest = list.cards[0].id;
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Remove(newest)));
    assert_eq!(labels(&list_of(&out).unwrap().unwrap()), ["a"]);
    assert_eq!(button(&b), Some((ShelfButton::Right, 1)), "the count follows");
    let last = b.layout.shelf()[0].id;
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Remove(last)));
    assert_eq!(list_of(&out), Some(None));
    assert!(b.layout.shelf().is_empty());
}

#[test]
fn a_drop_while_the_list_is_open_adds_a_row() {
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    click(&mut b, COUNT);
    enter(&mut b, MON, true, 200);
    let out = drop_on_bar(&mut b, vec![LoadItem::Text("b".into())], 210);
    assert_eq!(labels(&list_of(&out).unwrap().unwrap()), ["b", "a"]);
}

#[test]
fn pressing_and_moving_on_a_row_carries_it_out_once_and_it_stays() {
    let mut b = shelved(vec![LoadItem::Files(vec![r"C:\a.txt".into()], 0, false)]);
    let id = list_of(&click(&mut b, COUNT)).unwrap().unwrap().cards[0].id;
    let row = OverlaySurface::Shelf(ShelfSpot::Card(id));
    press(&mut b, row, PointerPhase::Down, (50.0, 50.0));
    let shake = press(&mut b, row, PointerPhase::Moved, (52.0, 51.0));
    assert!(shake.is_empty(), "{shake:?}");
    let out = press(&mut b, row, PointerPhase::Moved, (80.0, 50.0));
    let carried: Vec<_> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::CarryOut(it, _) => it.first().cloned(),
            _ => None,
        })
        .collect();
    assert_eq!(carried.len(), 1, "{out:?}");
    assert_eq!(carried[0].load, LoadItem::Files(vec![r"C:\a.txt".into()], 0, false));
    let more = press(&mut b, row, PointerPhase::Moved, (200.0, 50.0));
    assert!(more.iter().all(|i| !matches!(i, PlacementIntent::CarryOut(..))));
    assert_eq!(b.layout.shelf().len(), 1, "the item stays on the shelf");
}

#[test]
fn a_press_outside_the_panel_and_escape_close_it() {
    let outside = OverlaySurface::Shelf(ShelfSpot::Outside);
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    click(&mut b, COUNT);
    assert_eq!(list_of(&press(&mut b, outside, PointerPhase::Down, (5.0, 500.0))), Some(None));
    // Closed already: another outside press says nothing.
    assert_eq!(list_of(&press(&mut b, outside, PointerPhase::Down, (5.0, 500.0))), None);

    click(&mut b, COUNT);
    let out = b.feed(DomainEvent::Key { chord: Chord { vk: VK_ESCAPE, modifiers: 0 }, at_ms: 400 });
    assert_eq!(list_of(&out), Some(None), "{out:?}");
}

#[test]
fn cards_are_grouped_and_say_what_they_hold() {
    let mut b = shelved(vec![
        LoadItem::Files(vec![r"C:\x\a.PNG".into(), r"C:\x\b.jpg".into()], 0, false),
        LoadItem::Files(vec![r"C:\x\a.png".into(), r"C:\x\b.pdf".into()], 0, false),
        LoadItem::Files(vec![r"C:\x\report.pdf".into()], 0, false),
        LoadItem::Text("hello".into()),
        LoadItem::Link("https://www.example.com:8080/p?q=1".into()),
    ]);
    let cards = list_of(&click(&mut b, COUNT)).unwrap().unwrap().cards;
    let got: Vec<_> = cards.iter().map(|c| (c.group, c.name.as_str(), c.detail.as_str(), c.preview.as_str())).collect();
    assert_eq!(
        got,
        [
            (ShelfGroup::Links, "www.example.com:8080/p?q=1", "example.com", "https://www.example.com:8080/p?q=1"),
            (ShelfGroup::Text, "hello", "5 chars", "hello"),
            (ShelfGroup::Files, "report.pdf", "PDF", r"C:\x\report.pdf"),
            (ShelfGroup::Files, "a.png", "2 files", r"C:\x\a.png"),
            (ShelfGroup::Media, "a.PNG", "2 files", r"C:\x\a.PNG"),
        ]
    );
}

#[test]
fn a_click_on_a_row_carries_nothing_and_a_dragged_cross_removes_nothing() {
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    let id = list_of(&click(&mut b, COUNT)).unwrap().unwrap().cards[0].id;
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(id)));
    assert!(out.is_empty(), "{out:?}");
    let cross = OverlaySurface::Shelf(ShelfSpot::Remove(id));
    press(&mut b, cross, PointerPhase::Down, (50.0, 50.0));
    press(&mut b, cross, PointerPhase::Moved, (90.0, 50.0));
    let out = press(&mut b, cross, PointerPhase::Up, (90.0, 50.0));
    assert!(out.is_empty(), "{out:?}");
    assert_eq!(b.layout.shelf().len(), 1);
}

// -------------------------------------------------------------------------------------
// How a carry-out ended
// -------------------------------------------------------------------------------------

use niriwin::model::events::CarryEnd;

fn carry_out(b: &mut Bench, id: u64) -> Vec<PlacementIntent> {
    let row = OverlaySurface::Shelf(ShelfSpot::Card(id));
    press(b, row, PointerPhase::Down, (50.0, 50.0));
    press(b, row, PointerPhase::Moved, (80.0, 50.0))
}

fn ended(b: &mut Bench, id: u64, end: CarryEnd) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::CarryOutEnded { id, end, at_ms: 300 })
}

/// A shelf with one item, its list open, the item carried out and the carry-out running.
fn carried(load: LoadItem) -> (Bench, u64) {
    let mut b = shelved(vec![load]);
    let id = list_of(&click(&mut b, COUNT)).unwrap().unwrap().cards[0].id;
    carry_out(&mut b, id);
    (b, id)
}

#[test]
fn a_moved_files_item_leaves_the_shelf_and_the_count_follows() {
    let (mut b, id) = carried(LoadItem::Files(vec![r"C:\a.txt".into()], 0, false));
    ended(&mut b, id, CarryEnd::Moved);
    assert!(b.layout.shelf().is_empty());
    assert_eq!(button(&b), Some((ShelfButton::Right, 0)));
}

#[test]
fn a_copy_or_a_drag_that_dropped_nothing_keeps_the_item() {
    for end in [CarryEnd::Copied, CarryEnd::Nothing] {
        let (mut b, id) = carried(LoadItem::Files(vec![r"C:\a.txt".into()], 0, false));
        ended(&mut b, id, end);
        assert_eq!(b.layout.shelf().len(), 1, "{end:?}");
        assert_eq!(button(&b), Some((ShelfButton::Right, 1)));
    }
}

#[test]
fn text_and_links_are_never_removed() {
    for load in [LoadItem::Text("t".into()), LoadItem::Link("https://x.y".into())] {
        let (mut b, id) = carried(load);
        ended(&mut b, id, CarryEnd::Moved);
        assert_eq!(b.layout.shelf().len(), 1);
    }
}

#[test]
fn the_list_closes_as_the_item_leaves_it_and_the_end_does_not_reopen_it() {
    let mut b = shelved(vec![LoadItem::Text("a".into()), LoadItem::Text("b".into())]);
    let id = list_of(&click(&mut b, COUNT)).unwrap().unwrap().cards[0].id;
    let out = carry_out(&mut b, id);
    assert_eq!(list_of(&out), Some(None), "{out:?}");
    for end in [CarryEnd::Nothing, CarryEnd::Copied, CarryEnd::Moved] {
        let out = ended(&mut b, id, end);
        assert!(list_of(&out).is_none_or(|l| l.is_none()), "{end:?}: {out:?}");
    }
}

#[test]
fn an_end_for_an_item_already_gone_changes_nothing() {
    let (mut b, id) = carried(LoadItem::Files(vec![r"C:\a.txt".into()], 0, false));
    ended(&mut b, id, CarryEnd::Moved);
    ended(&mut b, id, CarryEnd::Moved);
    assert!(b.layout.shelf().is_empty());
}

#[test]
fn an_optimized_move_is_read_from_the_performed_effect_not_from_the_result() {
    const NONE: u32 = 0;
    const COPY: u32 = 1;
    const MOVE: u32 = 2;
    // (dropped, DoDragDrop's effect, what the target wrote into the data object)
    for (dropped, done, performed, want) in [
        (true, MOVE, None, CarryEnd::Moved),
        (true, COPY, None, CarryEnd::Copied),
        (true, NONE, Some(MOVE), CarryEnd::Moved), // Explorer, same volume
        (true, NONE, Some(COPY), CarryEnd::Copied),
        (true, NONE, None, CarryEnd::Nothing),
        (true, NONE, Some(NONE), CarryEnd::Nothing),
        (false, MOVE, Some(MOVE), CarryEnd::Nothing), // Esc
    ] {
        assert_eq!(CarryEnd::of(dropped, done, performed), want, "{dropped} {done} {performed:?}");
    }
}

// -------------------------------------------------------------------------------------
// Dropping onto the panel (`.scratch/shelf-panel/issues/06`)
// -------------------------------------------------------------------------------------

/// A load held over *Shelf* for longer than the hold time; the output of the last `over`.
fn hold_on_shelf(b: &mut Bench, shelvable: bool, at_ms: u64) -> Vec<PlacementIntent> {
    enter(b, MON, shelvable, at_ms);
    over(b, Some(Shelf), at_ms + 10);
    over(b, Some(Shelf), at_ms + 600)
}

#[test]
fn a_load_held_over_shelf_opens_the_panel_even_on_an_empty_shelf() {
    let mut b = Bench::new();
    shelf_on(&mut b);
    let out = hold_on_shelf(&mut b, true, 20);
    let panel = list_of(&out).unwrap().expect("open");
    assert_eq!((panel.monitor, panel.why), (MON, PanelOpen::Held));
    assert!(panel.cards.is_empty());
}

#[test]
fn a_load_the_shelf_cannot_keep_opens_nothing() {
    let mut b = Bench::new();
    shelf_on(&mut b);
    assert_eq!(list_of(&hold_on_shelf(&mut b, false, 20)), None);
}

#[test]
fn a_drag_opened_panel_closes_when_the_drag_ends_without_a_drop() {
    let mut b = Bench::new();
    shelf_on(&mut b);
    hold_on_shelf(&mut b, true, 20);
    assert_eq!(list_of(&button_up(&mut b, 700)), Some(None));
}

#[test]
fn a_drop_on_the_panel_adds_the_item_first_marked_new_and_the_panel_stays() {
    let mut b = shelved(vec![LoadItem::Text("old".into())]);
    hold_on_shelf(&mut b, true, 200);
    let out = drop_on_bar(&mut b, vec![LoadItem::Text("fresh".into())], 900);
    let panel = list_of(&out).unwrap().expect("still open");
    assert_eq!((panel.why, labels(&panel)), (PanelOpen::Click, vec!["fresh", "old"]));
    assert_eq!(panel.new, Some(panel.cards[0].id));
    assert_eq!(list_of(&button_up(&mut b, 910)), None, "the drag ending changes nothing now");
}

#[test]
fn a_drop_reaching_the_model_after_the_button_up_still_keeps_the_panel_open() {
    let mut b = Bench::new();
    shelf_on(&mut b);
    hold_on_shelf(&mut b, true, 20);
    button_up(&mut b, 700);
    let out = drop_on_bar(&mut b, vec![LoadItem::Text("late".into())], 710);
    let panel = list_of(&out).unwrap().expect("open");
    assert_eq!((panel.why, labels(&panel)), (PanelOpen::Click, vec!["late"]));
}

#[test]
fn a_clicked_open_panel_stays_clicked_when_a_load_is_held_over_shelf() {
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    click(&mut b, COUNT);
    let out = hold_on_shelf(&mut b, true, 200);
    assert!(list_of(&out).is_none_or(|p| p.is_some_and(|p| p.why == PanelOpen::Click)), "{out:?}");
    let out = button_up(&mut b, 900);
    assert_eq!(list_of(&out), None, "a release elsewhere must not close it: {out:?}");
}

#[test]
fn nothing_is_marked_new_once_the_panel_is_opened_afresh() {
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    let panel = list_of(&click(&mut b, COUNT)).unwrap().unwrap();
    assert_eq!(panel.new, None);
}

// -------------------------------------------------------------------------------------
// Clipboard history
// -------------------------------------------------------------------------------------

use niriwin::model::bar::OpensOn;

fn history(b: &mut Bench, size: u32) {
    configured(
        b,
        |c| {
            c.content_drag.shelf = true;
            c.shelf.clipboard_history = true;
            c.shelf.clipboard_size = size;
        },
        6,
    );
}

fn copied(b: &mut Bench, load: LoadItem) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::ClipboardChanged { load, at_ms: 50 })
}

fn text(s: &str) -> LoadItem {
    LoadItem::Text(s.into())
}

fn clip_open(b: &mut Bench) -> ShelfPanel {
    list_of(&click(b, COUNT)).unwrap().expect("open")
}

#[test]
fn copies_collect_newest_first_apart_from_the_shelf_and_the_count() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    copied(&mut b, text("one"));
    copied(&mut b, LoadItem::Link("https://x.y".into()));
    let list = clip_open(&mut b);
    assert_eq!(labels(&list), ["kept"], "the shelf's list is the shelf's");
    let names: Vec<_> = list.clipboard.iter().map(|c| (c.name.as_str(), c.group)).collect();
    assert_eq!(names, [("x.y", ShelfGroup::Links),("one", ShelfGroup::Text)], "a link reads as Links");
    assert_eq!(button(&b), Some((ShelfButton::Right, 1)), "history never counts on the button");
    let ids: Vec<_> = list.cards.iter().chain(&list.clipboard).map(|c| c.id).collect();
    assert!(ids.iter().all(|i| ids.iter().filter(|j| *j == i).count() == 1), "ids are distinct across lists");
}

#[test]
fn a_copied_single_url_is_a_clean_link_in_the_history_and_a_dropped_one_is_clean_on_the_shelf() {
    let mut b = shelved(vec![LoadItem::Link("https://x.y/p?utm_source=a&id=2".into())]);
    history(&mut b, 25);
    copied(&mut b, text("https://x.y/q?fbclid=9"));
    copied(&mut b, text("https://x.y/q?fbclid=9"));
    let list = clip_open(&mut b);
    assert_eq!(list.cards[0].preview, "https://x.y/p?id=2");
    assert_eq!(list.clipboard.len(), 1, "the raw and the cleaned copy are one entry");
    assert_eq!((list.clipboard[0].preview.as_str(), list.clipboard[0].group), ("https://x.y/q", ShelfGroup::Links));
    let list = list_of(&copied(&mut b, text("https://x.y/q"))).unwrap().expect("open");
    assert_eq!(list.clipboard.len(), 1, "the put-back echo is the same entry");
    let list = list_of(&copied(&mut b, text("read https://x.y/q?fbclid=9 now"))).unwrap().expect("open");
    assert_eq!((list.clipboard[0].preview.as_str(), list.clipboard[0].group), ("read https://x.y/q?fbclid=9 now", ShelfGroup::Text));
}

#[test]
fn a_link_and_a_text_of_one_url_are_one_history_entry() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    copied(&mut b, LoadItem::Link("https://x.y/q".into()));
    copied(&mut b, text("https://x.y/q?fbclid=9"));
    assert_eq!(clip_open(&mut b).clipboard.len(), 1);
}

#[test]
fn a_colour_dropped_and_a_colour_copied_both_file_under_colors_as_text_loads() {
    let mut b = shelved(vec![text("#f97316")]);
    history(&mut b, 25);
    copied(&mut b, text("oklch(0.66 0.21 354)"));
    let list = clip_open(&mut b);
    assert_eq!((list.cards[0].group, list.cards[0].swatch), (ShelfGroup::Colors, Some([249, 115, 22, 255])));
    assert_eq!((list.clipboard[0].group, list.clipboard[0].name.as_str()), (ShelfGroup::Colors, "oklch(0.66 0.21 354)"));
    assert!(list.clipboard[0].swatch.is_some());
}

#[test]
fn history_off_ignores_copies_and_turning_it_off_forgets_them() {
    let mut b = shelved(vec![text("kept")]);
    copied(&mut b, text("ignored"));
    history(&mut b, 25);
    assert!(clip_open(&mut b).clipboard.is_empty());
    let out = copied(&mut b, text("seen"));
    assert_eq!(list_of(&out).unwrap().unwrap().clipboard.len(), 1, "an open panel is told");
    let mut off = Config::default();
    off.content_drag.shelf = true;
    let out = b.feed(DomainEvent::Configured { config: Box::new(off), at_ms: 60 });
    assert!(list_of(&out).unwrap().unwrap().clipboard.is_empty(), "forgotten at once");
    copied(&mut b, text("again"));
    click(&mut b, COUNT);
    assert!(clip_open(&mut b).clipboard.is_empty());
}

#[test]
fn the_cap_drops_the_oldest_and_lowering_it_trims() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 10);
    for i in 0..12 {
        copied(&mut b, text(&format!("t{i}")));
    }
    let list = clip_open(&mut b);
    assert_eq!(list.clipboard.len(), 10);
    assert_eq!(list.clipboard[0].name, "t11");
    assert_eq!(list.clipboard[9].name, "t2");
    click(&mut b, COUNT);
    history(&mut b, 4);
    let list = clip_open(&mut b);
    assert_eq!(list.clipboard.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["t11", "t10", "t9", "t8"]);
}

#[test]
fn the_same_copy_again_lifts_the_entry_instead_of_adding() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    let files = LoadItem::Files(vec![r"C:\a.txt".into(), r"C:\b.txt".into()], 0, false);
    copied(&mut b, files.clone());
    copied(&mut b, text("mid"));
    copied(&mut b, LoadItem::Files(vec![r"C:\b.txt".into(), r"C:\a.txt".into()], 0, false));
    let out = copied(&mut b, files);
    assert!(list_of(&out).is_none(), "the panel is shut, nothing to say");
    let list = clip_open(&mut b);
    let names: Vec<_> = list.clipboard.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["a.txt", "b.txt", "mid"], "other order is another entry; the repeat is lifted");
    assert_eq!(list.clipboard.len(), 3);
}

#[test]
fn the_cross_on_a_clipboard_card_removes_only_that_entry() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    copied(&mut b, text("one"));
    copied(&mut b, text("two"));
    let list = clip_open(&mut b);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Remove(list.clipboard[0].id)));
    let list = list_of(&out).unwrap().unwrap();
    assert_eq!(list.clipboard.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["one"]);
    assert_eq!(labels(&list), ["kept"]);
    assert_eq!(b.layout.shelf().len(), 1);
}

#[test]
fn the_panel_opens_on_all_unless_the_shelf_is_empty_and_the_history_is_not() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    copied(&mut b, text("one"));
    assert_eq!(clip_open(&mut b).opens_on, OpensOn::All);
    let id = b.layout.shelf()[0].id;
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Remove(id)));
    // The shelf is empty, the history is not: the panel stays up, on Clipboard.
    let list = list_of(&out).unwrap().expect("still open");
    assert_eq!(list.opens_on, OpensOn::Clipboard);
    assert!(list.cards.is_empty() && list.clipboard.len() == 1);
    // And it can be opened from the button again.
    click(&mut b, COUNT);
    assert_eq!(clip_open(&mut b).opens_on, OpensOn::Clipboard);
}

fn two_copies() -> (Bench, ShelfPanel) {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    copied(&mut b, text("one"));
    copied(&mut b, text("two"));
    let list = clip_open(&mut b);
    (b, list)
}

#[test]
fn a_click_on_a_clipboard_card_puts_it_back_and_lifts_it() {
    let (mut b, list) = two_copies();
    assert_eq!(list.clipboard[1].name, "one");
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(list.clipboard[1].id)));
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::PutOnClipboard(l) if *l == text("one"))), "{out:?}");
    let names: Vec<_> = list_of(&out).unwrap().unwrap().clipboard.iter().map(|c| c.name.clone()).collect();
    assert_eq!(names, ["one", "two"]);
    // The write comes back as a change: the lift is already done, nothing doubles.
    let out = copied(&mut b, text("one"));
    assert_eq!(list_of(&out).unwrap().unwrap().clipboard.len(), 2);
}

#[test]
fn a_clipboard_card_carried_out_stays_whatever_the_drop_did_and_a_drop_on_the_shelf_keeps_it() {
    let (mut b, list) = two_copies();
    let id = list.clipboard[0].id;
    let out = carry_out(&mut b, id);
    assert!(
        out.iter().any(|i| matches!(i, PlacementIntent::CarryOut(it, true) if it[0].load == text("two"))),
        "{out:?}"
    );
    for end in [CarryEnd::Moved, CarryEnd::Copied, CarryEnd::Nothing] {
        ended(&mut b, id, end);
        assert_eq!(clip_open(&mut b).clipboard.len(), 2, "{end:?}");
        click(&mut b, COUNT);
    }
    enter(&mut b, MON, true, 400);
    drop_on_bar(&mut b, vec![text("two")], 410);
    assert_eq!(b.layout.shelf().len(), 2);
}

#[test]
fn a_shelf_card_is_carried_out_from_the_shelf() {
    let mut b = shelved(vec![text("kept")]);
    let id = list_of(&click(&mut b, COUNT)).unwrap().unwrap().cards[0].id;
    let out = carry_out(&mut b, id);
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::CarryOut(_, false))), "{out:?}");
}

// -------------------------------------------------------------------------------------
// What the panel hangs from, and its grid (`.scratch/shelf-settings/issues/03`)
// -------------------------------------------------------------------------------------

#[test]
fn a_click_hangs_the_panel_from_the_button_and_a_held_load_from_the_zone() {
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    let clicked = list_of(&click(&mut b, COUNT)).unwrap().unwrap();
    assert_eq!(clicked.anchor, PanelAnchor::Button);
    click(&mut b, COUNT);
    let held = list_of(&hold_on_shelf(&mut b, true, 200)).unwrap().unwrap();
    assert_eq!(held.anchor, PanelAnchor::Zone);
}

#[test]
fn with_open_on_hold_off_a_held_load_never_opens_the_panel() {
    let mut b = shelved(vec![LoadItem::Text("a".into())]);
    configured(&mut b, |c| { c.content_drag.shelf = true; c.shelf.open_on_hold = false; }, 40);
    let out = hold_on_shelf(&mut b, true, 200);
    assert_eq!(list_of(&out), None, "{out:?}");
    assert!(!b.layout.shelf_panel_open());
}

// -------------------------------------------------------------------------------------
// Copied pictures (`.scratch/shelf-settings/issues/08`)
// -------------------------------------------------------------------------------------

fn pic(hash: &str) -> LoadItem {
    LoadItem::Files(vec![format!("data/clipboard/{hash}.png").into()], 10, false)
}

fn kept(out: &[PlacementIntent]) -> Option<Vec<String>> {
    out.iter().find_map(|i| match i {
        PlacementIntent::ClipboardKept(p) => Some(p.iter().map(|p| p.to_string_lossy().into_owned()).collect()),
        _ => None,
    })
}

#[test]
fn the_same_picture_by_hash_is_one_entry_and_the_shell_is_told_what_stays() {
    let mut b = shelved(vec![]);
    history(&mut b, 2);
    copied(&mut b, pic("aa"));
    copied(&mut b, pic("bb"));
    let again = copied(&mut b, pic("aa"));
    assert_eq!(kept(&again), Some(vec!["data/clipboard/aa.png".into(), "data/clipboard/bb.png".into()]));
    let over = copied(&mut b, pic("cc"));
    assert_eq!(kept(&over), Some(vec!["data/clipboard/cc.png".into(), "data/clipboard/aa.png".into()]), "bb left by the cap");
}

// -------------------------------------------------------------------------------------
// Review fixes (`.scratch/shelf-settings`)
// -------------------------------------------------------------------------------------

fn paths(v: &[&str]) -> Option<Vec<String>> {
    Some(v.iter().map(|s| format!("data/clipboard/{s}.png")).collect())
}

#[test]
fn a_picture_stays_on_disk_while_the_shelf_or_the_history_holds_it() {
    let mut b = shelved(vec![pic("aa")]);
    history(&mut b, 2);
    let out = copied(&mut b, pic("bb"));
    assert_eq!(kept(&out), paths(&["bb", "aa"]), "the shelf's picture is kept too");
    let mut off = Config::default();
    off.content_drag.shelf = true;
    let out = b.feed(DomainEvent::Configured { config: Box::new(off), at_ms: 60 });
    assert_eq!(kept(&out), paths(&["aa"]), "history off sweeps down to the shelf's, not to nothing");
}

#[test]
fn lowering_the_history_size_tells_the_shell_what_the_cut_left() {
    let mut b = Bench::new();
    history(&mut b, 3);
    for h in ["aa", "bb", "cc"] {
        copied(&mut b, pic(h));
    }
    let mut cfg = Config::default();
    cfg.content_drag.shelf = true;
    cfg.shelf.clipboard_history = true;
    cfg.shelf.clipboard_size = 1;
    let out = b.feed(DomainEvent::Configured { config: Box::new(cfg), at_ms: 70 });
    assert_eq!(kept(&out), paths(&["cc"]));
}

#[test]
fn switching_the_shelf_off_closes_an_open_panel() {
    let mut b = shelved(vec![text("a")]);
    click(&mut b, COUNT);
    assert!(b.layout.shelf_panel_open());
    let out = b.feed(DomainEvent::Configured { config: Box::new(Config::default()), at_ms: 60 });
    assert_eq!(list_of(&out), Some(None), "{out:?}");
    assert!(!b.layout.shelf_panel_open());
}

#[test]
fn a_panel_opened_by_a_held_load_keeps_hanging_at_the_zone_after_the_drop() {
    use niriwin::model::bar::PanelAnchor;
    let mut b = Bench::new();
    shelf_on(&mut b);
    let held = list_of(&hold_on_shelf(&mut b, true, 20)).unwrap().unwrap();
    assert_eq!(held.anchor, PanelAnchor::Zone);
    let out = drop_on_bar(&mut b, vec![text("x")], 700);
    let panel = list_of(&out).unwrap().unwrap();
    assert_eq!((panel.why, panel.anchor), (PanelOpen::Click, PanelAnchor::Zone));
    let out = click(&mut b, COUNT);
    assert_eq!(list_of(&out), Some(None), "a click closes it");
    let again = list_of(&click(&mut b, COUNT)).unwrap().unwrap();
    assert_eq!(again.anchor, PanelAnchor::Button, "a click-opened panel hangs at the button");
}

// -------------------------------------------------------------------------------------
// Selecting several cards, and inserting into the active window
// -------------------------------------------------------------------------------------

fn select(b: &mut Bench, ids: &[u64]) -> Vec<PlacementIntent> {
    b.feed(DomainEvent::ShelfSelect { ids: ids.to_vec(), at_ms: 120 })
}

fn pasted(out: &[PlacementIntent]) -> Option<Vec<LoadItem>> {
    out.iter().find_map(|i| match i {
        PlacementIntent::Paste(loads) => Some(loads.clone()),
        _ => None,
    })
}

/// Three texts on the shelf, the panel open; the cards' ids newest first ("c", "b", "a").
fn three() -> (Bench, Vec<u64>) {
    let mut b = shelved(vec![text("a"), text("b"), text("c")]);
    let ids = clip_open(&mut b).cards.iter().map(|c| c.id).collect();
    (b, ids)
}

#[test]
fn the_panel_asks_for_a_selection_and_the_view_carries_it_in_view_order() {
    let (mut b, ids) = three();
    let out = select(&mut b, &[ids[2], ids[0], 999]);
    assert_eq!(list_of(&out).unwrap().unwrap().selected, [ids[0], ids[2]], "unknown ids dropped, view order");
    let out = select(&mut b, &[]);
    assert!(list_of(&out).unwrap().unwrap().selected.is_empty());
}

#[test]
fn selection_order_is_columns_left_to_right_newest_first_in_a_column_shelf_before_history() {
    let files = |n: &str| LoadItem::Files(vec![n.into()], 0, false);
    let mut b = shelved(vec![files("a.png"), files("d.pdf"), LoadItem::Link("https://x.y".into()), text("t1"), files("b.png"), text("t2")]);
    let view = clip_open(&mut b);
    let all: Vec<u64> = view.cards.iter().map(|c| c.id).collect();
    let out = select(&mut b, &all);
    let order: Vec<&str> = list_of(&out).unwrap().unwrap().selected.iter().map(|id| view.cards.iter().find(|c| c.id == *id).unwrap().name.as_str()).collect();
    // Text, Links, Files, Media; inside a column the newest drop first.
    assert_eq!(order, ["t2", "t1", "x.y", "d.pdf", "b.png", "a.png"]);
}

#[test]
fn a_selection_asked_for_while_the_panel_is_down_is_ignored() {
    let (mut b, ids) = three();
    click(&mut b, COUNT);
    assert!(select(&mut b, &[ids[0]]).is_empty());
    assert!(clip_open(&mut b).selected.is_empty());
}

#[test]
fn closing_the_panel_forgets_the_selection_and_a_removed_card_leaves_it() {
    let (mut b, ids) = three();
    select(&mut b, &[ids[0], ids[1]]);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Remove(ids[0])));
    assert_eq!(list_of(&out).unwrap().unwrap().selected, [ids[1]]);
    click(&mut b, COUNT);
    assert!(clip_open(&mut b).selected.is_empty(), "a fresh open starts with nothing selected");
}

#[test]
fn a_click_on_a_card_toggles_it_while_something_is_selected() {
    let (mut b, ids) = three();
    // Nothing selected: a click on a shelf card selects nothing.
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(ids[1])));
    assert!(list_of(&out).is_none_or(|l| l.is_none_or(|l| l.selected.is_empty())), "{out:?}");
    select(&mut b, &[ids[0]]);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(ids[1])));
    assert_eq!(list_of(&out).unwrap().unwrap().selected, [ids[0], ids[1]]);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(ids[0])));
    assert_eq!(list_of(&out).unwrap().unwrap().selected, [ids[1]]);
}

#[test]
fn a_click_on_a_clipboard_card_toggles_it_instead_of_putting_it_back_while_selecting() {
    let (mut b, list) = two_copies();
    let (one, two) = (list.clipboard[1].id, list.clipboard[0].id);
    select(&mut b, &[two]);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(one)));
    assert!(!out.iter().any(|i| matches!(i, PlacementIntent::PutOnClipboard(_))), "{out:?}");
    assert_eq!(list_of(&out).unwrap().unwrap().selected, [two, one]);
}

#[test]
fn the_plus_on_a_card_pastes_it_and_closes_the_panel() {
    let (mut b, ids) = three();
    select(&mut b, &[ids[0]]);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Paste(ids[1])));
    assert_eq!(pasted(&out), Some(vec![text("b")]), "the card alone, whatever is selected");
    assert_eq!(list_of(&out), Some(None));
    assert_eq!(b.layout.shelf().len(), 3, "pasting keeps the card");
    assert!(clip_open(&mut b).selected.is_empty());
}

#[test]
fn insert_pastes_the_selection_in_view_order_and_nothing_when_nothing_is_selected() {
    let (mut b, ids) = three();
    assert_eq!(pasted(&click(&mut b, OverlaySurface::Shelf(ShelfSpot::PasteSelected))), None);
    select(&mut b, &[ids[2], ids[0]]);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::PasteSelected));
    assert_eq!(pasted(&out), Some(vec![text("c"), text("a")]));
    assert_eq!(list_of(&out), Some(None));
}

#[test]
fn a_clipboard_card_can_be_pasted_too() {
    let (mut b, list) = two_copies();
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Paste(list.clipboard[1].id)));
    assert_eq!(pasted(&out), Some(vec![text("one")]));
}

fn carried_items(out: &[PlacementIntent]) -> Option<(Vec<LoadItem>, bool)> {
    out.iter().find_map(|i| match i {
        PlacementIntent::CarryOut(items, h) => Some((items.iter().map(|i| i.load.clone()).collect(), *h)),
        _ => None,
    })
}

#[test]
fn carrying_a_selected_card_carries_the_whole_selection_and_an_unselected_one_alone() {
    let (mut b, ids) = three();
    select(&mut b, &[ids[0], ids[2]]);
    let out = carry_out(&mut b, ids[2]);
    assert_eq!(carried_items(&out), Some((vec![text("c"), text("a")], false)));
    assert!(clip_open(&mut b).selected.is_empty(), "the carry-out closed the panel");
    select(&mut b, &[ids[0], ids[2]]);
    let out = carry_out(&mut b, ids[1]);
    assert_eq!(carried_items(&out), Some((vec![text("b")], false)));
}

#[test]
fn a_selection_of_shelf_and_clipboard_cards_is_not_from_the_history() {
    let (mut b, list) = two_copies();
    let kept = list.cards[0].id;
    let (one, two) = (list.clipboard[1].id, list.clipboard[0].id);
    select(&mut b, &[one, two]);
    assert_eq!(carried_items(&carry_out(&mut b, one)), Some((vec![text("two"), text("one")], true)));
    clip_open(&mut b);
    select(&mut b, &[kept, one]);
    assert_eq!(carried_items(&carry_out(&mut b, one)), Some((vec![text("kept"), text("one")], false)));
}

#[test]
fn a_move_out_of_several_file_cards_removes_each() {
    let mut b = shelved(vec![
        LoadItem::Files(vec![r"C:\a.txt".into()], 0, false),
        LoadItem::Files(vec![r"C:\b.txt".into()], 0, false),
        text("t"),
    ]);
    let ids: Vec<u64> = clip_open(&mut b).cards.iter().map(|c| c.id).collect();
    select(&mut b, &ids);
    carry_out(&mut b, ids[0]);
    for id in &ids {
        ended(&mut b, *id, CarryEnd::Moved);
    }
    assert_eq!(b.layout.shelf().iter().map(|i| i.load.clone()).collect::<Vec<_>>(), [text("t")]);
}

#[test]
fn a_selected_entry_pushed_out_of_the_history_leaves_the_selection() {
    let (mut b, list) = two_copies();
    history(&mut b, 2);
    let (one, two) = (list.clipboard[1].id, list.clipboard[0].id);
    assert_eq!(list_of(&select(&mut b, &[one])).unwrap().unwrap().selected, [one]);
    copied(&mut b, text("three"));
    // "one" fell out: nothing is selected, so a click puts an entry back again.
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(two)));
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::PutOnClipboard(_))), "{out:?}");
}

#[test]
fn a_copied_snippet_and_a_dropped_one_land_in_code_and_stay_text_loads() {
    let snippet = "fn main() {\n    println!(\"hi\");\n}";
    let mut b = shelved(vec![text(snippet)]);
    history(&mut b, 25);
    copied(&mut b, text(snippet));
    let list = clip_open(&mut b);
    assert_eq!(list.cards[0].group, ShelfGroup::Code);
    assert_eq!(list.clipboard[0].group, ShelfGroup::Code);
    assert!(!list.cards[0].code.is_empty());
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Paste(list.cards[0].id)));
    assert_eq!(pasted(&out), Some(vec![text(snippet)]));
}

/// Audit 2026-11 (F-CLIP-1): history is bounded in count, and now in bytes per entry too.
/// A text copy over the cap stays on the clipboard but is not kept in the history: 25
/// copied logs of 100 MB each would otherwise sit in the manager's memory.
#[test]
fn a_huge_text_copy_is_not_kept_in_the_history() {
    let mut b = shelved(vec![text("kept")]);
    history(&mut b, 25);
    copied(&mut b, text("small"));
    copied(&mut b, LoadItem::Text("x".repeat(2 * 1024 * 1024)));
    let list = clip_open(&mut b);
    let names: Vec<_> = list.clipboard.iter().map(|c| c.name.len()).collect();
    assert_eq!(names.len(), 1, "only the small copy is kept: {names:?}");
}

// -------------------------------------------------------------------------------------
// The Tasks widget's facts and clicks
// -------------------------------------------------------------------------------------

#[test]
fn the_task_facts_move_when_a_window_opens_closes_or_takes_focus_and_not_otherwise() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.focus(2, 3);
    b.settle(10);
    let f = b.bars[&MON].tasks.clone();
    assert_eq!(f.placed.iter().map(|p| (p.id.0, p.ws, p.col)).collect::<Vec<_>>(), vec![(1, 0, 0), (2, 0, 1)]);
    assert_eq!(f.focused, Some(WindowId(2)));
    assert_eq!(f.recent.first(), Some(&WindowId(2)));

    b.feed(DomainEvent::Tick { at_ms: 50 });
    assert!(!b.spoke, "a quiet pass says nothing");

    b.focus(1, 60);
    assert_eq!(b.bars[&MON].tasks.recent, vec![WindowId(1), WindowId(2)]);

    b.feed(DomainEvent::WindowVanished { id: WindowId(2), at_ms: 70 });
    assert_eq!(b.bars[&MON].tasks.placed.len(), 1);
    assert_eq!(b.bars[&MON].tasks.recent, vec![WindowId(1)]);
}

#[test]
fn a_click_on_a_task_lands_on_its_window_on_another_workspace() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.focus(1, 2);
    b.settle(10);
    let out = b.layout.switch_workspace(MON, true, 20);
    b.absorb(&out);
    assert_eq!(b.bars[&MON].tasks.current, vec![(MON, 1)]);
    let out = b.spot(BarSpot::Window(WindowId(1)), 40);
    assert_eq!(b.bars[&MON].tasks.current, vec![(MON, 0)], "{out:?}");
    assert_eq!(b.bars[&MON].tasks.focused, Some(WindowId(1)));
}

/// The rectangle the model asks a window back at, if it asks.
fn asked_back(out: &[PlacementIntent], id: u64) -> Option<Rect> {
    out.iter().find_map(|i| match i {
        PlacementIntent::PlacementRestore { id: w, rect } if w.0 == id => Some(*rect),
        _ => None,
    })
}

#[test]
fn a_click_on_the_task_of_a_minimized_window_alone_in_its_column_brings_it_back() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.born(2, TERM, 500.0, 2);
    b.focus(2, 3);
    b.settle(10);
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(2), minimized: true, at_ms: 20 });
    let out = b.spot(BarSpot::Window(WindowId(2)), 40);
    let r = asked_back(&out, 2).unwrap_or_else(|| panic!("nothing asked the window back: {out:?}"));
    assert!(r.w > 0.0 && r.h > 0.0, "{r:?}");
    assert_eq!(b.bars[&MON].tasks.focused, Some(WindowId(2)));
}

#[test]
fn a_click_on_the_task_of_the_only_window_brings_it_back_from_another_workspace() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.focus(1, 2);
    b.settle(10);
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(1), minimized: true, at_ms: 20 });
    let out = b.layout.switch_workspace(MON, true, 30);
    b.absorb(&out);
    let out = b.spot(BarSpot::Window(WindowId(1)), 40);
    assert!(asked_back(&out, 1).is_some(), "{out:?}");
}

#[test]
fn a_click_on_the_task_of_a_minimized_floating_window_brings_it_back() {
    let mut b = Bench::new();
    b.born(1, EDITOR, 0.0, 1);
    b.focus(1, 2);
    b.settle(10);
    b.press(Action::ToggleWindowFloating, 12);
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(1), minimized: true, at_ms: 20 });
    let out = b.spot(BarSpot::Window(WindowId(1)), 40);
    assert!(asked_back(&out, 1).is_some(), "{out:?}");
}

// -------------------------------------------------------------------------------------
// The launcher's history in place of ours (ADR 0028)
// -------------------------------------------------------------------------------------

use niriwin::model::lent::LENT;

/// The launcher's history as the shell hands it over: `n` its id there, `lead` of them newer than its coming.
fn lent(b: &mut Bench, items: &[(u64, &str)], lead: usize) -> Vec<PlacementIntent> {
    let items = items.iter().map(|(n, t)| niriwin::model::events::ShelfItem { id: n | LENT, load: text(t) }).collect();
    b.feed(DomainEvent::ClipboardLent { lent: Some((items, lead)), at_ms: 60 })
}

fn names(p: &ShelfPanel) -> Vec<&str> {
    p.clipboard.iter().map(|c| c.name.as_str()).collect()
}

#[test]
fn the_launchers_history_takes_the_place_of_ours_and_loses_nothing_on_either_way() {
    let mut b = shelved(vec![]);
    history(&mut b, 25);
    copied(&mut b, text("shared"));
    copied(&mut b, text("while away"));
    lent(&mut b, &[(3, "three"), (2, "shared"), (1, "one")], 0);
    let list = clip_open(&mut b);
    assert_eq!(names(&list), ["while away", "three", "shared", "one"], "ours that it lacks are the newest there are");
    let list = list_of(&lent(&mut b, &[(4, "new"), (3, "three"), (2, "shared"), (1, "one")], 1)).unwrap().expect("open");
    assert_eq!(names(&list), ["new", "while away", "three", "shared", "one"], "what is copied from now on comes before them");
    assert!(lent(&mut b, &[(4, "new"), (3, "three"), (2, "shared"), (1, "one")], 1).is_empty(), "read again, nothing new");
    assert!(b.feed(DomainEvent::ClipboardLent { lent: None, at_ms: 70 }).is_empty(), "it went: what was shown stays");
    let list = list_of(&copied(&mut b, text("after"))).unwrap().expect("open");
    assert_eq!(names(&list), ["after", "new", "while away", "three", "shared", "one"]);
}

#[test]
fn a_lent_entry_thrown_away_or_used_here_is_so_there_too() {
    let mut b = shelved(vec![]);
    history(&mut b, 25);
    lent(&mut b, &[(3, "three"), (2, "two")], 0);
    clip_open(&mut b);
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Card(2 | LENT)));
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::PutOnClipboard(l) if *l == text("two"))));
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Lender { id: 2, forget: false })), "{out:?}");
    let out = click(&mut b, OverlaySurface::Shelf(ShelfSpot::Remove(3 | LENT)));
    assert!(out.iter().any(|i| matches!(i, PlacementIntent::Lender { id: 3, forget: true })), "{out:?}");
    assert_eq!(names(&list_of(&out).unwrap().expect("open")), ["two"]);
}

#[test]
fn with_history_off_nothing_is_lent() {
    let mut b = shelved(vec![]);
    assert!(lent(&mut b, &[(1, "one")], 0).is_empty());
}
