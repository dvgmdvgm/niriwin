//! **Live configuration**: every setting the config holds, edited and applied without a
//! restart - at the one seam, as one event.
//!
//! The whole mechanism this file holds down is a single sentence: *a whole `Config` value
//! crosses the seam inbound as one event, and the configurator's live application is that
//! event and nothing else*. There is no second, per-key settings vocabulary running
//! alongside the schema, so what a test drives is a **sequence of edits** on one side and
//! **placement intents** on the other.
//!
//! Two halves, and the join between them is deliberate:
//!
//! * `configurator::edit` is a **pure function** - a key path, a widget's value and a
//!   `Config` in, a mutated `Config` out - tested directly, the way the handoff's format
//!   and parse functions already are. It is not a second seam; it is the far end of the
//!   input path, below the one seam there is.
//! * `DomainEvent::Configured` is the seam. What the model does with the value is asserted
//!   here in intents, and the asymmetry the spec promises is asserted in both directions:
//!   a changed gap or margin re-lays the strip at once, a colour re-lays nothing because
//!   colour is the shell's, and a value only reality reads at startup produces no intent
//!   at all.
//!
//! Nothing below reads a private field, sleeps, or touches Win32. The widgets, the hit
//! testing and the painting are below the seam and are not tested, exactly as ticket 40's
//! were: they have no second seam and one is not invented for the sake of coverage.

use std::collections::BTreeMap;

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::{self, Config, DefaultWidth};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{Bindings, ALT, CTRL, SHIFT, WIN};
use niriwin::model::intents::{OverlayHint, PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::width::WidthPreset;
use niriwin::model::settings::{edit, save, Value};

const MON: MonitorId = MonitorId(1);
const BOUNDS: Rect = Rect::new(0.0, 0.0, 1208.0, 940.0);
/// 1208 for the reason `gaps_margins.rs` picked it: a third of the layout area is whole
/// at the default gap, so the arithmetic below can be checked without a calculator.
const WORK: Rect = Rect::new(0.0, 0.0, 1208.0, 900.0);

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
        identity: Identity {
            class: Some("Notepad".to_string()),
            exe: Some(r"C:\Windows\System32\notepad.exe".to_string()),
            title: Some("untitled".to_string()),
        },
    }
}

/// A desktop, a config the program is running on, and the intents it has produced.
struct Bench {
    layout: Layout,
    /// **The very value the shell keeps**, edited exactly as the pump edits it. The tests
    /// never build a second `Config` beside it: one value is the whole point.
    config: Config,
    placed: BTreeMap<WindowId, Target>,
    clock: u64,
}

impl Bench {
    fn new() -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            config: Config::default(),
            placed: BTreeMap::new(),
            clock: 1_000,
        };
        b.layout.configure(&b.config, &[]);
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: BOUNDS,
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: BOUNDS,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(batch) = i {
                for e in batch.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
        out
    }

    /// **One act of the user in the configurator, applied.** The two lines are the whole
    /// of the pump's `apply_edits`: the pure function writes the value, and the value
    /// crosses the seam whole. Returns what the model answered.
    fn set(&mut self, id: &str, value: Value) -> Vec<PlacementIntent> {
        assert!(
            edit(&mut self.config, id, &value),
            "\"{id}\" refused {value:?}"
        );
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Configured {
            config: Box::new(self.config.clone()),
            at_ms,
        })
    }

    /// An edit the widget accepted and the schema did not - a half-typed colour, a speed
    /// outside its range. Nothing crosses the seam, because nothing changed.
    fn refused(&mut self, id: &str, value: Value) {
        assert!(
            !edit(&mut self.config, id, &value),
            "\"{id}\" should have refused {value:?}"
        );
    }

    fn born(&mut self, id: u64, x: f64) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(x, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON,
            at_ms,
        });
        self.lands(id);
    }

    fn lands(&mut self, id: u64) {
        self.clock += 1;
        let at_ms = self.clock;
        let id = WindowId(id);
        let Some(Target::MoveAndSize(frame)) = self.placed.get(&id).copied() else {
            return;
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn key(&mut self, chord: Chord) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Key { chord, at_ms })
    }

    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }
}

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

/// Everything a batch actually asked for. An empty list is the assertion "the model had
/// nothing to say", which is half of what this file is about.
fn moves(intents: &[PlacementIntent]) -> Vec<(WindowId, Target)> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::Batch(b) => b.entries().iter().map(|e| (e.id, e.target)).collect(),
            _ => Vec::new(),
        })
        .collect()
}

fn hints(intents: &[PlacementIntent]) -> Vec<OverlayHint> {
    intents
        .iter()
        .flat_map(|i| match i {
            PlacementIntent::Overlay { hints, .. } => hints.clone(),
            _ => Vec::new(),
        })
        .collect()
}

// --------------------------------------------------------------------------------
// The seam
// --------------------------------------------------------------------------------

#[test]
fn a_whole_config_crosses_the_seam_as_one_event_and_carries_the_clock() {
    // One variant, and the value inside it is the *same type* the file parses into.
    // Adding a variant is the whole cost the spec promised; there is no per-key event,
    // no `SettingChanged { key, value }`, and nothing here to keep in step with a schema.
    let e = DomainEvent::Configured {
        config: Box::new(Config::parse("[layout]\ngap = 12\n")),
        at_ms: 41,
    };
    assert_eq!(e.at_ms(), 41, "time is a payload, and every event carries it");
    let DomainEvent::Configured { config, .. } = &e else {
        unreachable!()
    };
    assert_eq!(config.gap, 12.0);
}

#[test]
fn a_changed_gap_re_lays_the_strip_at_once() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    b.born(2, 500.0);
    b.born(3, 1000.0);
    // Three columns of "one third" tile the layout area exactly at the default gap of 8.
    // The top edge is the margin's and only the margin's: nothing here is tabbed, so
    // nothing pays the tab strip's band.
    assert_eq!(b.rect(1), Some(Rect::new(8.0, 8.0, 392.0, 884.0)));
    assert_eq!(b.rect(3), Some(Rect::new(808.0, 8.0, 392.0, 884.0)));

    // One number typed into the Layout tab, and the desktop answers in the same turn.
    let out = b.set("layout.gap", text("32"));
    assert!(!moves(&out).is_empty(), "the strip was re-laid");
    // Still exactly three thirds, and still edge to edge - which is the whole promise of
    // taking every fraction of the layout area: `(1192 + 32) / 3 - 32 == 376`.
    assert_eq!(b.rect(1), Some(Rect::new(8.0, 8.0, 376.0, 884.0)));
    assert_eq!(b.rect(2), Some(Rect::new(416.0, 8.0, 376.0, 884.0)));
    assert_eq!(b.rect(3), Some(Rect::new(824.0, 8.0, 376.0, 884.0)));
    assert_eq!(
        b.rect(2).unwrap().x - b.rect(1).unwrap().right(),
        32.0,
        "the number the person typed, between the columns"
    );
}

#[test]
fn a_changed_margin_re_lays_the_strip_at_once() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    assert_eq!(b.rect(1).unwrap().x, 8.0);

    for side in ["left", "right", "top", "bottom"] {
        b.set(&format!("layout.margin-{side}"), text("40"));
    }
    let r = b.rect(1).expect("a window on the desktop");
    assert_eq!(r.x, 40.0, "the left edge moved by the inset");
    assert_eq!(WORK.bottom() - r.bottom(), 40.0, "and so did the bottom one");
    // The top edge is `max(margin, tab strip)` derived, and 40 is now the taller.
    assert_eq!(r.y, 40.0);
    // One column of "one third" is a third of the *layout area*, which is what makes the
    // margin one inset rather than a term in every formula: `(1128 + 8) / 3 - 8`.
    assert!((r.w - ((1128.0 + 8.0) / 3.0 - 8.0)).abs() < 1e-9);

    // ...and back to nothing, in one more edit. A margin is a knob and not a mode: there
    // is no state left behind by having had air once.
    for side in ["left", "right", "top", "bottom"] {
        b.set(&format!("layout.margin-{side}"), text("0"));
    }
    b.set("appearance.tab-strip", text("0"));
    let r = b.rect(1).expect("a window on the desktop");
    assert_eq!((r.x, r.y, r.h), (0.0, 0.0, 900.0), "edge to edge again");
    // A third of the work area itself now, the gap still being the 8 nobody touched.
    assert!((r.w - ((1208.0 + 8.0) / 3.0 - 8.0)).abs() < 1e-9);
}

#[test]
fn a_changed_colour_re_colours_nothing_in_the_model() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    let before = b.rect(1);

    // **Colour is the shell's, whole.** The five roles are in the value that crosses the
    // seam - there is one value and it is not filtered - and the model writes not one of
    // them, so it has nothing to say when they move. This is the reason the spec bought a
    // class-brush write instead of a model-side repaint: there is no such thing.
    for role in [
        "appearance.background",
        "appearance.foreground",
        "appearance.accent",
        "appearance.muted",
        "appearance.alarm",
    ] {
        let out = b.set(role, text("#123456"));
        assert!(moves(&out).is_empty(), "{role} moved a window");
        assert!(hints(&out).is_empty(), "{role} redrew a decoration");
    }
    assert_eq!(b.rect(1), before, "and the desktop is where it was");
    assert_eq!(b.config.palette.accent, 0x123456, "the value did change");
}

#[test]
fn a_value_only_reality_reads_at_startup_produces_no_intent_at_all() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    let before = b.rect(1);

    // **The one startup-only value in the program**, and it is a workspace's *output*
    // rather than its name: named workspaces are dealt out per monitor once, by
    // `config_io` and nowhere else, so no later change comes back through that door. The
    // configurator says so where it is edited; the model says so by having nothing to say.
    let out = b.set("workspace", text(r"web@\\.\DISPLAY2, chat"));
    assert!(moves(&out).is_empty());
    assert!(hints(&out).is_empty());
    assert_eq!(b.rect(1), before);
    // The value is in the config all the same - it is read, it is simply read elsewhere
    // and at another time.
    assert_eq!(b.config.workspaces.len(), 2);
    assert_eq!(b.config.workspaces[0].output.as_deref(), Some(r"\\.\DISPLAY2"));
    assert_eq!(b.config.workspaces[1].output, None);

    // The bar's two keys and the three movements' knobs are the same kind of silence for
    // the same reason: `Layout::configure` never wrote any of them.
    for (key, value) in [
        ("shell.top.thickness", text("48")),
        ("shell.top.state", Value::Chosen("off")),
        ("animations.strip.speed", text("2")),
        ("animations.overview.bounce", text("1")),
        ("animations.workspace.enabled", Value::Flag(false)),
        (
            "animations.respect-system-animation-setting",
            Value::Flag(false),
        ),
    ] {
        let out = b.set(key, value);
        assert!(moves(&out).is_empty(), "{key} moved a window");
    }
    assert_eq!(b.rect(1), before);
}

#[test]
fn a_changed_ring_or_strip_thickness_republishes_the_decoration() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(1),
        monitor: MON,
        has_owner: false,
        at_ms,
    });
    // The ring is on at the default thickness of 4, around the focused window.
    let out = b.set("appearance.ring", text("12"));
    assert!(
        hints(&out)
            .iter()
            .any(|h| matches!(h, OverlayHint::FocusRing { thickness, .. } if *thickness == 12.0)),
        "the ring is republished at the thickness that was typed"
    );

    // Zero is how the ring is turned off - there is no second switch, because a ring
    // nobody can see and a ring that does not exist are the same picture.
    let out = b.set("appearance.ring", text("0"));
    assert!(
        !hints(&out)
            .iter()
            .any(|h| matches!(h, OverlayHint::FocusRing { .. })),
        "and zero takes it away"
    );
}

#[test]
fn a_rebound_chord_reaches_the_model_and_the_one_it_replaced_stops_working() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    b.born(2, 500.0);
    // `Win+Left` is focus-column-left under the Win convention the default table moved to;
    // `Win+Right` is its opposite and stays bound throughout, so every assertion below is
    // made with focus on the *right-hand* column, where moving left has somewhere to go.
    let left = Chord {
        vk: 0x25,
        modifiers: WIN,
    };
    let right = Chord {
        vk: 0x27,
        modifiers: WIN,
    };
    let ctrl_j = Chord {
        vk: b'J' as u32,
        modifiers: CTRL,
    };
    assert!(!b.key(left).is_empty(), "the default chord acts");
    assert!(b.key(ctrl_j).is_empty(), "and the new one does not yet");

    b.set(
        "bindings.chord",
        Value::Bound {
            action: "focus-column-left".to_string(),
            chord: "Ctrl+J".to_string(),
        },
    );
    assert!(!b.key(right).is_empty(), "back to the right-hand column");
    assert!(!b.key(ctrl_j).is_empty(), "the chord the person just typed");
    assert!(!b.key(right).is_empty());
    assert!(
        b.key(left).is_empty(),
        "and the one it replaced is gone: rebinding a verb takes away every spelling it had"
    );

    // "none" is how a key is given back to Windows, and it has to stay spellable here as
    // well as in the file.
    b.set(
        "bindings.chord",
        Value::Bound {
            action: "focus-column-left".to_string(),
            chord: "none".to_string(),
        },
    );
    assert!(b.key(ctrl_j).is_empty(), "the verb has no spelling at all now");
    assert!(b.key(left).is_empty());
}

#[test]
fn an_index_taking_verb_is_rebound_by_the_index_in_its_name() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    // `Ctrl+Shift+F9`, which the shipped table does not use for anything.
    let chord = Chord {
        vk: 0x78,
        modifiers: CTRL | SHIFT,
    };
    assert!(b.key(chord).is_empty());
    // The argument lives in the binding key, 1-based, exactly as `[bindings]` writes it -
    // the configurator's list shows the same line the file would hold.
    b.set(
        "bindings.chord",
        Value::Bound {
            action: "focus-workspace 2".to_string(),
            chord: "Ctrl+Shift+F9".to_string(),
        },
    );
    assert!(
        !b.key(chord).is_empty(),
        "a verb that takes an index is nameable and bindable by that name"
    );
}

/// **The chord the recorder pressed, applied in place** (ticket 44).
///
/// A recorded chord is not a second kind of edit: the hook hands the pump a `Chord`, the
/// configurator writes it into the very field a person would have typed it into, and what
/// crosses the seam is the same [`Value::Bound`] as ever. So what is asserted here is that
/// pressing a chord the program already owns *takes it over* rather than being refused -
/// "capture does not forbid pressing", one verb at a time and with no restart.
#[test]
fn pressing_a_chord_the_program_already_owns_takes_it_over_in_place() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    let win_left = Chord {
        vk: 0x25,
        modifiers: WIN,
    };
    let win_right = Chord {
        vk: 0x27,
        modifiers: WIN,
    };
    // It focuses the column to the left today, which is exactly the conflict the recorder
    // reports back before writing.
    assert!(!b.key(win_left).is_empty(), "the chord acts as it shipped");

    // Recorded onto another verb, through the same value a keystroke in the field makes.
    b.set(
        "bindings.chord",
        Value::Bound {
            action: "center-column".to_string(),
            chord: "Win+Left".to_string(),
        },
    );
    // In place: the chord now centres, and the verb it was taken from has no spelling at
    // all - not a second row racing the first.
    let mut table = Bindings::new();
    b.config.apply_bindings(&mut table);
    assert_eq!(table.action(win_left), config::parse_action("center-column"));
    assert!(table.rows().all(|(_, a)| Some(a) != config::parse_action("focus-column-left")));
    // Every other row of the shipped table is where it was: one line was overridden, not
    // the convention.
    assert_eq!(
        table.action(win_right),
        config::parse_action("focus-column-right")
    );
}

/// **An index-taking verb is saved in the `"<name> <index>"` form** - the same string the
/// list showed, the same string the file reads back.
///
/// The space survives because `[bindings]` is an ordinary table and the path is cut on the
/// dot alone, so the index stays inside the leaf key and the writer quotes it. Nothing in
/// the recorder had to know that: it hands over the line it read off the list.
#[test]
fn an_index_taking_verb_is_written_to_the_file_with_its_index_in_the_key() {
    let mut cfg = Config::default();
    assert!(edit(
        &mut cfg,
        "bindings.chord",
        &Value::Bound {
            action: "focus-workspace 3".to_string(),
            chord: "Ctrl+Shift+F9".to_string(),
        }
    ));
    let out = save(&cfg, "# mine\n").expect("the file is TOML");
    assert!(
        out.contains("\"focus-workspace 3\" = \"Ctrl+Shift+F9\""),
        "the index rides in the binding key, quoted: {out}"
    );
    // And it reads back as the verb it names, index and all - the round trip the two key
    // tables are held together by.
    let back = Config::parse(&out);
    let mut table = Bindings::new();
    back.apply_bindings(&mut table);
    assert_eq!(
        table.action(Chord {
            vk: 0x78,
            modifiers: CTRL | SHIFT
        }),
        config::parse_action("focus-workspace 3")
    );
    assert!(out.contains("# mine"), "the file stays theirs: {out}");
}

#[test]
fn a_live_rule_set_is_obeyed_by_the_next_observation() {
    let mut b = Bench::new();
    b.born(1, 0.0);
    assert!(b.rect(1).is_some(), "managed before the rule");

    // The rules are replaced wholesale by `configure`, and a predicate property is
    // re-evaluated on every event - so a rule typed while the program runs releases a
    // window it starts matching, with no restart and no config re-read anywhere.
    b.config = Config::parse(
        "[[window-rule]]\nexclude = true\nmatch = { class-equals = \"Notepad\" }\n",
    );
    b.clock += 1;
    let at_ms = b.clock;
    b.feed(DomainEvent::Configured {
        config: Box::new(b.config.clone()),
        at_ms,
    });
    b.clock += 1;
    let at_ms = b.clock;
    let out = b.feed(DomainEvent::WindowObserved {
        attrs: attrs(1),
        frame: Rect::new(8.0, 24.0, 392.0, 868.0),
        minimized: false,
        monitor: MON,
        at_ms,
    });
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Release { id } if *id == WindowId(1))),
        "the window is released on the first event after the rule arrived"
    );
}

// --------------------------------------------------------------------------------
// The pure function: one key, one value, one mutation
// --------------------------------------------------------------------------------

#[test]
fn every_key_the_schema_holds_reaches_its_field() {
    let mut c = Config::default();
    // General.
    assert!(edit(&mut c, "mouse.mod", &Value::Chosen("alt")));
    assert_eq!(c.mouse_mod, ALT);
    assert!(edit(&mut c, "mouse.px-per-unit", &text("2.5")));
    assert_eq!(c.px_per_unit, 2.5);
    assert!(edit(&mut c, "keyboard.mask-vk", &text("7")));
    assert_eq!(c.mask_vk, 7);
    assert!(edit(&mut c, "experimental.native-resize", &Value::Flag(true)));
    assert!(c.native_resize);
    // Layout.
    assert!(edit(&mut c, "layout.gap", &text("16")));
    assert!(edit(&mut c, "layout.margin-left", &text("24")));
    assert_eq!((c.gap, c.margin.left, c.margin.right), (16.0, 24.0, 8.0));
    assert!(edit(&mut c, "window.default-width", &Value::Chosen("2/3")));
    assert_eq!(c.default_width, DefaultWidth::Preset(WidthPreset::TwoThirds));
    assert!(edit(&mut c, "window.width-cycle", &text("1/2, 1/3, full")));
    assert_eq!(
        c.width_cycle,
        vec![WidthPreset::Half, WidthPreset::OneThird, WidthPreset::Full]
    );
    assert!(edit(&mut c, "column", &text("work:tabbed, notes")));
    assert_eq!(c.columns.len(), 2);
    assert!(c.columns[0].tabbed, "the display mode rides on the name");
    assert!(!c.columns[1].tabbed, "and normal is what no word means");
    // Appearance.
    for (key, role) in [
        ("appearance.background", 0u8),
        ("appearance.foreground", 1),
        ("appearance.accent", 2),
        ("appearance.muted", 3),
        ("appearance.alarm", 4),
    ] {
        assert!(edit(&mut c, key, &text("#0A0B0C")));
        let p = &c.palette;
        let got = [p.background, p.foreground, p.accent, p.muted, p.alarm][role as usize];
        assert_eq!(got, 0x0A_0B_0C, "{key}");
    }
    assert!(edit(&mut c, "appearance.ring", &text("2")));
    assert!(edit(&mut c, "appearance.tab-strip", &text("30")));
    assert_eq!((c.ring, c.tab_strip), (2.0, 30.0));
    // Bar - and the one place in the file where zero does not mean "off".
    assert!(edit(&mut c, "shell.top.state", &Value::Chosen("off")));
    assert!(edit(&mut c, "shell.top.thickness", &text("0")));
    assert_eq!((c.shell_settings().edges[0].state.is_on(), c.top_height()), (false, 0.0));
    // Animations: three movements, two knobs each, plus the switch that belongs to none.
    for movement in ["strip", "workspace", "overview"] {
        assert!(edit(&mut c, &format!("animations.{movement}.speed"), &text("3")));
        assert!(edit(&mut c, &format!("animations.{movement}.bounce"), &text("0.5")));
        assert!(edit(
            &mut c,
            &format!("animations.{movement}.enabled"),
            &Value::Flag(false)
        ));
    }
    assert_eq!((c.animations.strip.speed, c.animations.strip.bounce), (3.0, 0.5));
    assert!(!c.animations.overview.enabled);
    assert!(edit(
        &mut c,
        "animations.respect-system-animation-setting",
        &Value::Flag(false)
    ));
    assert!(!c.animations.respect_system);
}

#[test]
fn a_value_the_schema_would_refuse_is_refused_here_for_the_same_reason() {
    let mut b = Bench::new();
    let before = b.config.clone();
    // A colour three characters in is not a colour yet. Nothing changes, so nothing
    // crosses the seam - which is why typing does not re-lay the strip per keystroke.
    b.refused("appearance.accent", text("#10"));
    b.refused("appearance.accent", text("#10203040"));
    // Eight digits are refused for the file's own reason: alpha belongs to the window and
    // not to the colour, and silently dropping a channel is what tolerance cannot catch.
    b.refused("layout.gap", text("-4"));
    b.refused("layout.gap", text("8.5"));
    b.refused("layout.gap", text(""));
    b.refused("keyboard.mask-vk", text("300"));
    b.refused("mouse.px-per-unit", text("0"));
    b.refused("mouse.mod", Value::Chosen("hyper"));
    // Outside its range, an animation knob is stepped over rather than clamped: clamping
    // answers a number the user did not type and says nothing about the one they did.
    b.refused("animations.strip.speed", text("9"));
    b.refused("animations.strip.bounce", text("-0.1"));
    // A chord this program cannot match, and a verb this version has no word for.
    b.refused(
        "bindings.chord",
        Value::Bound {
            action: "focus-column-left".to_string(),
            chord: "Alt+Q+W".to_string(),
        },
    );
    b.refused(
        "bindings.chord",
        Value::Bound {
            action: "teleport-window".to_string(),
            chord: "Alt+T".to_string(),
        },
    );
    // A row that is a view rather than an editor, and a button, which is the shell's.
    b.refused("bindings", Value::Selected(3));
    b.refused("general.open-log", Value::Pressed);
    assert_eq!(b.config, before, "not one of them moved the value");
}

#[test]
fn the_width_cycle_repairs_itself_exactly_as_the_file_does() {
    let mut c = Config::default();
    // Full width is appended when the line does not end in it: the full-width verb is a
    // toggle onto the top rung, and a cycle that never reaches it addresses nothing.
    assert!(edit(&mut c, "window.width-cycle", &text("1/3, full, 1/2")));
    assert_eq!(
        c.width_cycle,
        vec![WidthPreset::OneThird, WidthPreset::Half, WidthPreset::Full]
    );
    // A rung written twice is one rung, and an entry that is not one of the four named
    // steps is stepped over - the cycle's vocabulary is words, not numbers.
    assert!(edit(&mut c, "window.width-cycle", &text("1/2, 1/2, 0.4, 2/3")));
    assert_eq!(
        c.width_cycle,
        vec![WidthPreset::Half, WidthPreset::TwoThirds, WidthPreset::Full]
    );
    // A line naming no step at all is a line still being typed.
    assert!(!edit(&mut c, "window.width-cycle", &text("1/")));
    assert_eq!(c.width_cycle.len(), 3, "and it changed nothing");
}

#[test]
fn spelling_a_chord_is_the_exact_inverse_of_parsing_one() {
    // The configurator's bindings tab has to *show* a chord, and until ticket 41 the
    // program could read that sentence and not say it. The round trip is the whole
    // contract: every row of the shipped table, spelled and parsed back.
    let table = Bindings::new();
    let mut rows = 0;
    for (chord, _) in table.rows() {
        let spelling = config::spell_chord(chord);
        assert_eq!(
            config::parse_chord(&spelling),
            Some(chord),
            "{spelling} did not survive the round trip"
        );
        rows += 1;
    }
    assert!(rows > 20, "the whole default table, not a sample");

    // The order of the modifier words is fixed, so one chord has one spelling: two would
    // read as two rows to a person comparing them.
    assert_eq!(
        config::spell_chord(Chord {
            vk: 0x25,
            modifiers: SHIFT | WIN | ALT | CTRL,
        }),
        "Win+Ctrl+Alt+Shift+Left"
    );
    // And the escape hatch is spelled the way the file may type it back in, so there is
    // no such thing as an unspellable chord.
    let oem = Chord {
        vk: 0xF1,
        modifiers: 0,
    };
    assert_eq!(config::spell_chord(oem), "0xF1");
    assert_eq!(config::parse_chord("0xF1"), Some(oem));
}
