//! The keyboard at the seam: **key events in, placement intents out**.
//!
//! Two halves, and neither of them touches Win32, sleeps, or reads a private field.
//! The first is the binding table on its own - full-chord matching and the swallow
//! verdict the low-level hook answers with synchronously. The second drives the whole
//! layout by chords and asserts the rectangles that come back: focus walking the strip,
//! the viewport following it, columns moving, widths cycling, and the native maximize
//! button meaning "full viewport width" instead of "full screen".

use std::collections::BTreeMap;

use niriwin::model::actions::Action;
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_MAXIMIZE, WS_THICKFRAME};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::config::Config;
use niriwin::model::input::{
    self, chord, Bindings, Conflict, Gate, Verdict, ALT, CTRL, DEFAULT_MASK_VK, SHIFT, VK_DELETE,
    VK_E, VK_ESCAPE, VK_F, VK_L, VK_LEFT, VK_Q, VK_RIGHT, VK_T, VK_TAB, VK_UP, VK_W, WIN,
};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;

// ------------------------------------------------------------------------- the gate

/// The verdict for a chord the table owns: swallowed, queued, and masked when it holds
/// Win or Alt.
fn ours(mask: bool) -> Verdict {
    Verdict {
        swallow: true,
        queue: true,
        mask,
        record: false,
        ends_keytips: false,
    }
}

/// A chord recorded for the configurator: swallowed and *not* queued.
const RECORDED: Verdict = Verdict {
    swallow: true,
    record: true,
    ends_keytips: false,
    queue: false,
    mask: false,
};

/// **The five ordered rules, as rows.** The gate is what the callback used to decide
/// inside an `unsafe extern "system"` callback behind four atomics; here it is a pure
/// function of the table and one record of flags, and every row is one case.
#[test]
fn the_five_ordered_rules_are_one_truth_table() {
    let b = Bindings::new();
    let esc = chord(0, VK_ESCAPE);
    let session = Gate {
        overview_open: true,
        ..Gate::default()
    };
    let closes_the_session = Verdict {
        swallow: true,
        queue: true,
        mask: false,
        record: false,
        ends_keytips: false,
    };
    let rows = [
        // The table itself. `Win+Left` is ours whoever holds the foreground, and so is
        // `Win+Shift+Q`: a request to reality addresses the window the person is looking
        // at, which need not be one the model manages.
        (Gate::default(), chord(WIN, VK_LEFT), ours(true), "ours"),
        (
            Gate::default(),
            chord(CTRL, 0x43),
            Verdict::default(),
            "in no table",
        ),
        (
            Gate::default(),
            chord(WIN | SHIFT, VK_Q),
            ours(true),
            "a request to reality, over a stranger",
        ),
        // The recorder takes everything: our own chords and a plain letter alike.
        (
            Gate {
                recording: true,
                ..Gate::default()
            },
            chord(WIN, VK_LEFT),
            RECORDED,
            "recording takes a chord that is ours",
        ),
        (
            Gate {
                recording: true,
                ..Gate::default()
            },
            chord(CTRL, 0x43),
            RECORDED,
            "recording takes a chord that is nobody's",
        ),
        // `Esc` is nobody's outside a session, and ours inside one - with nothing to mask.
        (
            Gate::default(),
            esc,
            Verdict::default(),
            "no session: Esc is nobody's",
        ),
        (session, esc, closes_the_session, "a session: Esc closes it"),
        // ...and only bare `Esc`: this row matches a whole chord, as the table does.
        (
            session,
            chord(SHIFT, VK_ESCAPE),
            Verdict { swallow: true, ..Verdict::default() },
            "Shift+Esc is a different chord: no binding, so eaten without closing it",
        ),
        // `inhibit-binds` turns the whole table off, in one line, for one window.
        (
            Gate {
                inhibits: true,
                ..Gate::default()
            },
            chord(WIN, VK_LEFT),
            Verdict::default(),
            "inhibit-binds hands the table back",
        ),
        // The masking key is the hook's own injection and is never anyone's chord.
        (
            Gate::default(),
            chord(ALT, DEFAULT_MASK_VK),
            Verdict::default(),
            "the masking key",
        ),
    ];
    for (gate, c, want, why) in rows {
        assert_eq!(b.lookup(c, gate), want, "{why}: {c:?} under {gate:?}");
    }
}

/// **The recorder sits above deafness**, which is the only reason the program's own chords
/// can be recorded instead of run. Deafness itself stays in the hook - it is a fact about a
/// window of ours, and the model may no more learn it than the pointer's verdict may - so
/// what is proved here is the half the model owns: an armed recorder answers `record`
/// whatever else is true, and the hook's deafness check is written below that answer.
#[test]
fn the_recorder_outranks_every_rule_below_it() {
    let b = Bindings::new();
    let everything_else = Gate {
        recording: true,
        overview_open: true,
        inhibits: true,
        keytips: 0,
        content_drag: false,
    };
    for c in [
        chord(WIN, VK_LEFT),         // ours
        chord(ALT, VK_TAB),          // the shell's
        chord(0, 0x41),              // a plain letter
        chord(0, VK_ESCAPE),         // the session's
        chord(ALT, DEFAULT_MASK_VK), // the hook's own
    ] {
        for gate in [
            Gate {
                recording: true,
                ..Gate::default()
            },
            everything_else,
        ] {
            assert_eq!(b.lookup(c, gate), RECORDED, "{c:?} under {gate:?}");
        }
    }
}

/// **Overview's `Esc` sits above `inhibit-binds`.** The escape hatch hands a window every
/// chord we own; it must not also hand it a session the person can raise and not lower.
#[test]
fn the_escape_hatch_cannot_trap_a_person_inside_overview() {
    let b = Bindings::new();
    let inhibiting = Gate {
        overview_open: true,
        inhibits: true,
        recording: false,
        keytips: 0,
        content_drag: false,
    };
    assert_eq!(
        b.lookup(chord(0, VK_ESCAPE), inhibiting),
        Verdict {
            swallow: true,
            queue: true,
            mask: false,
            record: false,
            ends_keytips: false
        },
        "Esc still closes the session"
    );
    // ...and everything else really is handed back while it stands.
    assert_eq!(b.lookup(chord(WIN, VK_LEFT), inhibiting), Verdict::default());
}

// ---------------------------------------------------------------- the chord table

#[test]
fn a_chord_is_a_complete_combination_and_matching_is_equality_on_all_of_it() {
    let b = Bindings::new();
    // The same main key with three different modifier sets is three unrelated rows.
    // There is no modifier concept to make one of them "the same binding with extras".
    assert_eq!(b.action(chord(WIN, VK_LEFT)), Some(Action::FocusColumnLeft));
    assert_eq!(
        b.action(chord(WIN | SHIFT, VK_LEFT)),
        Some(Action::MoveColumnLeft)
    );
    assert_eq!(b.action(chord(WIN | CTRL, VK_LEFT)), None);
    assert_eq!(b.action(chord(WIN | ALT, VK_LEFT)), None);
    assert_eq!(b.action(chord(0, VK_LEFT)), None);
}

#[test]
fn a_chord_not_in_the_table_reaches_the_application_untouched() {
    let b = Bindings::new();
    for c in [
        chord(0, 0x41),              // a plain letter
        chord(CTRL, 0x43),           // Ctrl+C
        chord(ALT, 0x09),            // Alt+Tab
        chord(WIN, 0x45),            // Win+E, the shell's own
        chord(WIN | CTRL, VK_RIGHT), // a Win chord we did not take
        chord(WIN | SHIFT, 0x41),    // ditto
    ] {
        assert_eq!(b.lookup(c, Gate::default()), Verdict::default(), "{c:?}");
    }
}

#[test]
fn the_applications_keep_every_alt_chord() {
    // The whole default table is Win-based now, so not one Alt chord is ours: Back and
    // Forward in browsers and Explorer, and every application's own Alt accelerators,
    // reach the window exactly as if NiriWin were not running.
    let b = Bindings::new();
    for c in [
        chord(ALT, 0x44),
        chord(ALT, 0x56),
        chord(ALT, VK_W),
        chord(ALT, VK_UP),
        chord(ALT, VK_LEFT),
        chord(ALT | SHIFT, VK_RIGHT),
    ] {
        assert_eq!(b.lookup(c, Gate::default()), Verdict::default(), "{c:?}");
    }
    assert!(
        b.rows().all(|(c, _)| c.modifiers & ALT == 0),
        "not one default row holds the Alt key"
    );
}

#[test]
fn the_masking_key_rides_on_the_chord_holding_win_or_alt_and_is_a_parameter() {
    let mut b = Bindings::new();
    assert_eq!(b.mask_vk, DEFAULT_MASK_VK);
    assert_eq!(DEFAULT_MASK_VK, 0xE8);

    // A swallowed Win keydown/keyup pair with nothing between them opens the Start
    // menu, exactly as the Alt pair drops into the window's menu bar. Every default is
    // Win-based, so every default is masked.
    assert_eq!(b.lookup(chord(WIN, VK_T), Gate::default()), ours(true));
    // A binding holding neither needs no mask: no menu was ever in play.
    b.bind(chord(CTRL | SHIFT, VK_T), Action::WidthWider);
    assert_eq!(b.lookup(chord(CTRL | SHIFT, VK_T), Gate::default()), ours(false));

    // Microsoft assigned meaning to a formerly unassigned code once already, so the
    // code has to be movable.
    b.mask_vk = 0xFF;
    assert_eq!(b.mask_vk, 0xFF);
}

#[test]
fn the_table_is_flat_and_overridable_one_line_at_a_time() {
    let mut b = Bindings::new();
    let before = b.len();

    // Config rewrites rows; nothing else about the table moves.
    b.bind(chord(CTRL | SHIFT, VK_LEFT), Action::FocusColumnLeft);
    assert_eq!(b.len(), before + 1);
    assert_eq!(
        b.action(chord(CTRL | SHIFT, VK_LEFT)),
        Some(Action::FocusColumnLeft)
    );

    // Overwriting a row replaces it rather than adding a second meaning.
    b.bind(chord(WIN, VK_LEFT), Action::Exit);
    assert_eq!(b.len(), before + 1);
    assert_eq!(b.action(chord(WIN, VK_LEFT)), Some(Action::Exit));

    // And a user who wants every key back can have it: an empty table swallows
    // nothing at all.
    b.unbind(chord(WIN, VK_LEFT));
    assert_eq!(b.action(chord(WIN, VK_LEFT)), None);
    let empty = Bindings::empty();
    assert!(empty.is_empty());
    assert_eq!(empty.lookup(chord(WIN, VK_LEFT), Gate::default()), Verdict::default());
}

// ------------------------------------------------- the three classes of conflict

/// The recorder's whole vocabulary, driven directly: `conflict` is a pure query over the
/// table, so this is the far end of the input path and not a second seam - the same
/// standing the handoff's parser and `configurator::edit` already have.
#[test]
fn three_classes_of_conflict_are_marked_distinctly_and_a_free_chord_is_marked_not_at_all() {
    let b = Bindings::new();

    // 1. Ours already. The only class a person can resolve from where they stand.
    assert_eq!(
        input::conflict(&b, chord(WIN, VK_LEFT)),
        Some(Conflict::Bound(Action::FocusColumnLeft))
    );

    // 2. The shell's. The Windows key whole, and the named non-Win accelerators.
    assert!(matches!(
        input::conflict(&b, chord(WIN, VK_E)),
        Some(Conflict::Shell(_))
    ));
    assert!(matches!(
        input::conflict(&b, chord(ALT, VK_TAB)),
        Some(Conflict::Shell(_))
    ));
    assert!(matches!(
        input::conflict(&b, chord(CTRL | SHIFT, VK_ESCAPE)),
        Some(Conflict::Shell(_))
    ));

    // 3. Never arrives. The masking key the hook steps over, and the two the system
    // takes before any hook is called.
    assert!(matches!(
        input::conflict(&b, chord(ALT, DEFAULT_MASK_VK)),
        Some(Conflict::Unreachable(_))
    ));
    assert!(matches!(
        input::conflict(&b, chord(WIN, VK_L)),
        Some(Conflict::Unreachable(_))
    ));
    assert!(matches!(
        input::conflict(&b, chord(CTRL | ALT, VK_DELETE)),
        Some(Conflict::Unreachable(_))
    ));

    // And a chord that is none of the three is not marked. `Alt+Q` carries no Win key,
    // is in no table and is not one of the six named rows.
    assert_eq!(input::conflict(&b, chord(ALT, VK_Q)), None);
    // Whole-chord matching reaches here too: `Ctrl+Alt+Tab` is not `Alt+Tab`.
    assert_eq!(input::conflict(&b, chord(CTRL | ALT, VK_TAB)), None);
}

/// The masking key is config and never a constant - `0xE8` is unassigned today and was not
/// always. So the verdict is asked of the table, and it moves when the key moves.
#[test]
fn the_unreachable_masking_key_is_wherever_the_config_put_it() {
    let mut b = Bindings::new();
    b.mask_vk = 0x07;
    assert!(matches!(
        input::conflict(&b, chord(ALT, 0x07)),
        Some(Conflict::Unreachable(_))
    ));
    // ...and the old one is an ordinary free chord again.
    assert_eq!(input::conflict(&b, chord(ALT, DEFAULT_MASK_VK)), None);
}

/// One verdict, never a list, and the order of the three is what makes it one. A chord the
/// person can take back outranks a warning about a price they already paid; a chord that
/// never arrives outranks both, because it is not really bound to anything.
#[test]
fn a_chord_that_is_already_ours_outranks_the_shell_that_owns_it() {
    let mut b = Bindings::new();
    b.bind(chord(WIN, VK_E), Action::CenterColumn);
    assert_eq!(
        input::conflict(&b, chord(WIN, VK_E)),
        Some(Conflict::Bound(Action::CenterColumn))
    );
    // But binding an unreachable chord does not make it reachable, and the verdict says so
    // rather than reporting the row nothing will ever match.
    b.bind(chord(WIN, VK_L), Action::CenterColumn);
    assert!(matches!(
        input::conflict(&b, chord(WIN, VK_L)),
        Some(Conflict::Unreachable(_))
    ));
}

/// **Capture does not forbid pressing.** The conflict is marked and the chord is taken
/// anyway - which is the whole of "resolvable by overriding, in place": the verb that had
/// it is left with no spelling at all, and no second table and no second rule were needed
/// to say so.
#[test]
fn a_conflict_with_our_own_binding_is_resolved_by_taking_the_chord_over() {
    let mut cfg = Config::default();
    let taken = chord(WIN, VK_LEFT);
    let before = Bindings::new();
    assert_eq!(
        input::conflict(&before, taken),
        Some(Conflict::Bound(Action::FocusColumnLeft))
    );

    // What the configurator writes when the chord is pressed into `close-window`'s row.
    cfg.binds.push(("close-window".to_string(), Some(taken)));
    let mut after = Bindings::new();
    cfg.apply_bindings(&mut after);

    assert_eq!(after.action(taken), Some(Action::CloseWindow));
    // In place: the displaced verb is left with none, rather than with a second spelling
    // fighting the first.
    assert_eq!(
        after
            .rows()
            .find(|(_, a)| *a == Action::FocusColumnLeft)
            .map(|(c, _)| c),
        None
    );
    // And every other row of the table is exactly where it was.
    assert_eq!(
        after.action(chord(WIN, VK_RIGHT)),
        Some(Action::FocusColumnRight)
    );
}

// ---------------------------------------------------------------- the bench

const MON: MonitorId = MonitorId(1);
/// A 1200x800 desktop with a 40 px taskbar: thirds, halves and two-thirds all land on
/// whole numbers, so the assertions can be exact.
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 800.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 760.0);
const THIRD: f64 = 400.0;
const HALF: f64 = 600.0;
const TWO_THIRDS: f64 = 800.0;
const FULL: f64 = 1200.0;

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

fn seen(a: WindowAttrs, x: f64, at_ms: u64) -> DomainEvent {
    DomainEvent::WindowObserved {
        attrs: a,
        frame: Rect::new(x, 100.0, 300.0, 300.0),
        minimized: false,
        monitor: MON,
        at_ms,
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
}

impl Bench {
    /// `n` plain windows, born left to right, so the strip's order is 1..=n.
    fn with(n: u64) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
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
            b.feed(seen(
                attrs(i, WS_THICKFRAME | WS_CAPTION),
                i as f64 * 10.0,
                i,
            ));
        }
        // Reality authored the foreground: the first column is where the user is.
        b.feed(DomainEvent::FocusObserved {
            id: WindowId(1),
            monitor: MON,
            has_owner: false,
            at_ms: 100,
        });
        b
    }

    /// The same bench, with `toggle-full-width` given a spelling. The verb ships with
    /// none in the default table: the dictionary keeps it nameable, and one config
    /// line is exactly what a user who wants the toggle on a key writes.
    fn with_full_width(n: u64) -> Bench {
        let mut b = Bench::with(n);
        // Gap and margin are spelled out because `configure` carries the whole file:
        // this bench asserts exact rectangles, so it says which geometry it is in.
        assert!(b
            .layout
            .configure(&Config::parse(
                "[bindings]\ntoggle-full-width = \"Ctrl+Alt+J\"\n\
                 [layout]\ngap = 0\nmargin = 0\n\
                 [appearance]\ntab-strip = 0\n",
            ), &[])
            .is_empty());
        b
    }

    fn full_width(&mut self) -> Vec<PlacementIntent> {
        self.press(chord(CTRL | ALT, 0x4A))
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
        self.feed(DomainEvent::Key {
            chord: c,
            at_ms: 1000,
        })
    }

    /// Where the window was last asked to be, and how wide - `None` for a parked one,
    /// which by the DPI order rule is never given a size at all.
    fn geometry(&self, id: u64) -> Option<(f64, f64)> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some((r.x, r.w)),
            _ => None,
        }
    }

    fn present(&self, id: u64) -> bool {
        self.geometry(id).is_some()
    }

    /// The strip as the user sees it: which windows are on screen, and where.
    fn on_screen(&self) -> Vec<(u64, f64)> {
        self.placed
            .iter()
            .filter_map(|(id, t)| match t {
                Target::MoveAndSize(r) => Some((id.0, r.x)),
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

// ---------------------------------------------------------------- focus and scroll

#[test]
fn focus_walks_every_column_and_the_viewport_follows_in_the_same_keystroke() {
    // Five thirds on a strip three thirds wide: two columns are always off the viewport,
    // and reaching them is one keystroke with no separate scroll step.
    let mut b = Bench::with(5);
    assert_eq!(
        b.on_screen(),
        vec![(1, 0.0), (2, THIRD), (3, 2.0 * THIRD)],
        "at rest the viewport sits at the origin"
    );
    assert!(!b.present(4) && !b.present(5));

    // Column 2 is already fully visible, so following it costs no movement at all -
    // "minimal" is the whole rule.
    let out = b.press(chord(WIN, VK_RIGHT));
    assert_eq!(focused(&out), vec![2]);
    assert_eq!(b.on_screen(), vec![(1, 0.0), (2, THIRD), (3, 2.0 * THIRD)]);

    // Column 4 is parked. Focusing it scrolls exactly far enough to show it whole, and
    // column 1 leaves the viewport in the same episode: park and unpark are placement,
    // not a second mechanism.
    b.press(chord(WIN, VK_RIGHT));
    let out = b.press(chord(WIN, VK_RIGHT));
    assert_eq!(focused(&out), vec![4]);
    assert_eq!(
        b.on_screen(),
        vec![(2, 0.0), (3, THIRD), (4, 2.0 * THIRD)],
        "the offset moved by exactly one column width"
    );
    assert!(!b.present(1) && !b.present(5));

    // ...and all the way back, the same way.
    for _ in 0..3 {
        b.press(chord(WIN, VK_LEFT));
    }
    assert_eq!(b.on_screen(), vec![(1, 0.0), (2, THIRD), (3, 2.0 * THIRD)]);
    assert!(!b.present(4) && !b.present(5));
}

#[test]
fn focus_stops_at_the_ends_of_the_strip_without_moving_anything() {
    let mut b = Bench::with(3);
    let before = b.on_screen();

    let out = b.press(chord(WIN, VK_LEFT));
    assert!(focused(&out).is_empty(), "already on the first column");
    assert_eq!(b.on_screen(), before);

    for _ in 0..2 {
        b.press(chord(WIN, VK_RIGHT));
    }
    let out = b.press(chord(WIN, VK_RIGHT));
    assert!(focused(&out).is_empty(), "already on the last column");
    assert_eq!(b.on_screen(), before);
}

#[test]
fn a_column_at_the_outer_edge_peeks_past_the_desktop_at_rest() {
    // Two two-thirds columns are 1600 px of strip on a 1200 px viewport. The second one
    // hangs 400 px past the outer edge of the virtual desktop - and peeking is
    // presence, not parking.
    let mut b = Bench::with(2);
    b.press(chord(WIN, VK_T));
    b.press(chord(WIN, VK_T));
    assert_eq!(b.geometry(1), Some((0.0, TWO_THIRDS)));

    b.press(chord(WIN, VK_RIGHT));
    b.press(chord(WIN, VK_T));
    b.press(chord(WIN, VK_T));
    // Following column 2 pulled the viewport to 400, so column 1 now peeks past the
    // left edge and column 2 sits flush - both on screen, neither parked.
    assert_eq!(b.geometry(1), Some((-400.0, TWO_THIRDS)));
    assert_eq!(b.geometry(2), Some((400.0, TWO_THIRDS)));
}

#[test]
fn the_foreground_the_user_chose_is_what_the_next_keystroke_counts_from() {
    let mut b = Bench::with(3);
    // The user clicked the third window. Focus is the model's, but who holds the
    // foreground is reality's, and the two must not drift apart.
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(3),
        monitor: MON,
        has_owner: false,
        at_ms: 200,
    });
    let out = b.press(chord(WIN, VK_LEFT));
    assert_eq!(focused(&out), vec![2]);
}

// ---------------------------------------------------------------- moving columns

#[test]
fn moving_a_column_reorders_the_strip_and_the_neighbours_shift_by_their_widths() {
    let mut b = Bench::with(3);
    assert_eq!(b.on_screen(), vec![(1, 0.0), (2, THIRD), (3, 2.0 * THIRD)]);

    // The focused column travels; everything it passes moves one slot the other way.
    let out = b.press(chord(WIN | SHIFT, VK_RIGHT));
    assert!(focused(&out).is_empty(), "the same window is still focused");
    assert_eq!(b.on_screen(), vec![(1, THIRD), (2, 0.0), (3, 2.0 * THIRD)]);

    b.press(chord(WIN | SHIFT, VK_RIGHT));
    assert_eq!(b.on_screen(), vec![(1, 2.0 * THIRD), (2, 0.0), (3, THIRD)]);

    // The end of the strip is the end of the strip.
    b.press(chord(WIN | SHIFT, VK_RIGHT));
    assert_eq!(b.on_screen(), vec![(1, 2.0 * THIRD), (2, 0.0), (3, THIRD)]);

    for _ in 0..2 {
        b.press(chord(WIN | SHIFT, VK_LEFT));
    }
    assert_eq!(b.on_screen(), vec![(1, 0.0), (2, THIRD), (3, 2.0 * THIRD)]);
}

#[test]
fn a_column_moved_off_the_viewport_carries_the_focus_and_the_viewport_with_it() {
    let mut b = Bench::with(4);
    assert!(!b.present(4));

    // Column 1 is pushed to the far end of the strip; the viewport follows it there,
    // because the focus went with it.
    for _ in 0..3 {
        b.press(chord(WIN | SHIFT, VK_RIGHT));
    }
    assert_eq!(b.geometry(1), Some((2.0 * THIRD, THIRD)));
    assert!(!b.present(2), "the first column of the strip is off-screen now");
}

// ---------------------------------------------------------------- widths

#[test]
fn the_width_cycle_walks_the_presets_and_wraps_off_the_top_rung() {
    let mut b = Bench::with(1);
    assert_eq!(b.geometry(1), Some((0.0, THIRD)));

    for expected in [HALF, TWO_THIRDS, FULL, THIRD] {
        b.press(chord(WIN, VK_T));
        assert_eq!(b.geometry(1), Some((0.0, expected)));
    }

    // And the same ladder walked the other way, wrapping off the bottom.
    for expected in [FULL, TWO_THIRDS, HALF, THIRD] {
        b.press(chord(WIN | SHIFT, VK_T));
        assert_eq!(b.geometry(1), Some((0.0, expected)));
    }
}

#[test]
fn the_full_width_toggle_is_a_toggle_and_not_a_step_of_the_cycle() {
    let mut b = Bench::with_full_width(2);
    b.press(chord(WIN, VK_T)); // 1/3 -> 1/2
    assert_eq!(b.geometry(1), Some((0.0, HALF)));

    b.full_width();
    assert_eq!(b.geometry(1), Some((0.0, FULL)));
    // Back to the width it had, not to the next rung after full.
    b.full_width();
    assert_eq!(b.geometry(1), Some((0.0, HALF)));

    // The chord the verb lost is nobody's now: `Win+F` moves the window to the floating
    // layer and `Alt+Up` is the application's, and neither is a width.
    b.press(chord(ALT, VK_UP));
    assert_eq!(b.geometry(1), Some((0.0, HALF)));
}

#[test]
fn a_full_width_column_parks_its_neighbours_and_focus_brings_them_back() {
    let mut b = Bench::with_full_width(3);
    b.full_width();
    assert_eq!(b.geometry(1), Some((0.0, FULL)));
    assert!(!b.present(2) && !b.present(3), "nothing else fits");

    // Focus right shows column 2 whole - and *minimally*, so the full-width column 1
    // slides left by just enough and keeps peeking rather than parking. A scroll that
    // moved further than it had to would have thrown it off the screen for nothing.
    b.press(chord(WIN, VK_RIGHT));
    assert_eq!(b.geometry(2), Some((FULL - THIRD, THIRD)));
    assert_eq!(b.geometry(1), Some((-THIRD, FULL)));
    assert!(!b.present(3));
}

// ------------------------------------------------- the native maximize button

#[test]
fn the_maximize_button_becomes_the_full_width_toggle_and_never_a_real_maximization() {
    let mut b = Bench::with(2);
    assert_eq!(b.geometry(1), Some((0.0, THIRD)));

    // The user pressed the button on a window that already lives in a column. The
    // window is un-maximized by a placement-restore call - the only call that can strip
    // it - and the *column* goes full width instead.
    let out = b.feed(seen(
        attrs(1, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZE),
        0.0,
        2000,
    ));
    let restored: Vec<Rect> = out
        .iter()
        .filter_map(|i| match i {
            PlacementIntent::PlacementRestore { id, rect } if id.0 == 1 => Some(*rect),
            _ => None,
        })
        .collect();
    assert_eq!(restored.len(), 1, "exactly one un-maximizing call");
    assert_eq!(restored[0].w, FULL, "restored straight into the full-width column");
    assert_eq!(b.geometry(1), Some((0.0, FULL)));

    // Pressing it again - the window reports maximized once more - toggles back.
    b.feed(seen(attrs(1, WS_THICKFRAME | WS_CAPTION), 0.0, 2100));
    b.feed(seen(
        attrs(1, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZE),
        0.0,
        2200,
    ));
    assert_eq!(b.geometry(1), Some((0.0, THIRD)));
}

#[test]
fn a_window_that_merely_arrives_maximized_is_tiled_at_its_default_width() {
    // The button and the state are not the same event. A window born maximized has no
    // "previous width" to toggle back to, and ticket 25 already settled what happens
    // to it: it is un-maximized and takes an ordinary column.
    let mut b = Bench::with(1);
    b.feed(seen(
        attrs(2, WS_THICKFRAME | WS_CAPTION | WS_MAXIMIZE),
        500.0,
        2000,
    ));
    assert_eq!(b.geometry(2), Some((THIRD, THIRD)));
    assert_eq!(b.geometry(1), Some((0.0, THIRD)));
}

// ---------------------------------------------------------------- the rest

#[test]
fn a_chord_the_table_does_not_know_moves_nothing() {
    let mut b = Bench::with(3);
    let before = b.on_screen();
    for c in [chord(0, 0x41), chord(CTRL, VK_LEFT), chord(ALT | CTRL, VK_T)] {
        assert!(b.press(c).is_empty(), "{c:?}");
    }
    assert_eq!(b.on_screen(), before);
}

#[test]
fn the_exit_chord_asks_to_exit_and_moves_no_window_on_the_way_out() {
    let mut b = Bench::with(3);
    let out = b.press(chord(WIN | SHIFT, VK_E));
    assert_eq!(out, vec![PlacementIntent::Exit]);
}

#[test]
fn a_keystroke_on_an_empty_strip_is_a_no_op_rather_than_a_panic() {
    let mut b = Bench::with(0);
    for c in [
        chord(WIN, VK_LEFT),
        chord(WIN, VK_RIGHT),
        chord(WIN | SHIFT, VK_LEFT),
        chord(WIN, VK_T),
        chord(WIN, VK_F),
    ] {
        assert!(b.press(c).is_empty(), "{c:?}");
    }
}

/// **`Esc` ends a content drag and is not taken from it**: the source application's own
/// drag loop is cancelled by that same key, so the hook reports it and lets it through.
#[test]
fn esc_during_a_content_drag_is_reported_and_passed_on() {
    let b = Bindings::new();
    let gate = Gate {
        content_drag: true,
        ..Gate::default()
    };
    let v = b.lookup(chord(0, VK_ESCAPE), gate);
    assert!(v.queue && !v.swallow);
    assert!(!b.lookup(chord(0, VK_ESCAPE), Gate::default()).queue);
}
