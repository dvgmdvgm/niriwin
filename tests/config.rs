//! The config file, table-tested: **text in, overrides out**.
//!
//! Four things are table-tested here because they are the four things a user can get
//! wrong in a file nobody validates for them:
//!
//! * **the read policy** - an unknown key is reported and stepped over, and never
//!   costs the rest of the file;
//! * **the per-line override** - rebinding one action moves that action and leaves
//!   every other default exactly as it was;
//! * **chord spelling** - full chords, no modifier concept, both directions;
//! * **`open-on-output`** - config order, indices `0..n` per monitor, and an absent
//!   monitor answered with the primary plus a diagnostic.
//!
//! Plus three seam tests: an override reaching the strip through a real key event, a
//! named workspace alive from startup, and the experimental resize toggle in both
//! positions. No Win32, no sleeping, no private field.

use std::collections::BTreeMap;

use niriwin::model::actions::{self, Action};
use niriwin::model::attrs::{WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::{self, Config, DefaultWidth, Margin, NamedWorkspace, Output, NO_MOD};
use niriwin::model::events::{Chord, DomainEvent, DragEndCause, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{Bindings, Gate, Verdict, ALT, CTRL, SHIFT, WIN};
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};
use niriwin::model::layout::Layout;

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
use niriwin::model::pointer::PX_PER_UNIT;
use niriwin::model::width::WidthPreset;

const MON: MonitorId = MonitorId(1);
const MON2: MonitorId = MonitorId(2);
const DESKTOP: Rect = Rect::new(0.0, 0.0, 1200.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1200.0, 900.0);
/// One third of the work area, which is what a new column is worth by default.
const THIRD: f64 = 400.0;

fn chord(modifiers: u32, vk: u32) -> Chord {
    Chord { vk, modifiers }
}

// --------------------------------------------------------------------------------
// The read policy
// --------------------------------------------------------------------------------

#[test]
fn no_config_file_at_all_is_the_default_config() {
    // The shell's "the file is not there" and "the file is empty" are the same answer
    // to the model, and neither is an error.
    assert_eq!(Config::parse(""), Config::default());
    assert_eq!(Config::parse("\n\n# just a comment\n"), Config::default());

    let d = Config::default();
    assert!(d.binds.is_empty());
    assert!(d.workspaces.is_empty());
    assert!(d.diagnostics.is_empty());
    assert_eq!(d.mouse_mod, WIN);
    assert_eq!(d.px_per_unit, PX_PER_UNIT);
    assert!(!d.native_resize);
    assert!(d.chord_sheet, "the chord sheet is on out of the box");
    assert_eq!(
        d.default_width,
        DefaultWidth::Preset(WidthPreset::OneThird),
        "the reserved hook's default is one third"
    );
    // Air out of the box, one number twice - and whole logical pixels, never a
    // fraction: a distance has no reason to scale with the screen it is drawn on.
    assert_eq!((d.gap, d.margin), (8.0, Margin::all(8.0)));
}

#[test]
fn margin_is_a_number_for_all_sides_or_a_table_per_side() {
    let one = Config::parse("[layout]\nmargin = 12\n");
    assert_eq!(one.margin, Margin::all(12.0));
    assert!(one.diagnostics.is_empty());

    let per = Config::parse("[layout]\nmargin = { left = 1, right = 2, top = 3, bottom = 4 }\n");
    assert_eq!(per.margin, Margin { left: 1.0, right: 2.0, top: 3.0, bottom: 4.0 });
    assert!(per.diagnostics.is_empty());

    // A side the table leaves out keeps the default; a bad side is named and stepped over.
    let part = Config::parse("[layout]\nmargin = { left = 30, top = \"x\" }\n");
    assert_eq!(part.margin, Margin { left: 30.0, ..Margin::all(8.0) });
    assert_eq!(part.diagnostics.len(), 1);
}

#[test]
fn the_chord_sheet_switch_reads_false_and_a_wrong_type_keeps_the_default() {
    let off = Config::parse("[keyboard]\nchord-sheet = false\n");
    assert!(!off.chord_sheet);
    assert!(off.diagnostics.is_empty());
    assert!(Config::parse("[keyboard]\nchord-sheet = true\n").chord_sheet);
    assert!(Config::parse("[keyboard]\nchord-sheet = 0\n").chord_sheet);
}

#[test]
fn an_unknown_key_is_reported_and_does_not_block_the_rest_of_the_file() {
    let cfg = Config::parse(
        r#"
            colour-scheme = "dark"

            [nonsense]
            what = 1

            [mouse]
            mod = "alt"
            wobble = true

            [experimental]
            native-resize = true
            time-travel = true

            [layout]
            gap = 12
            gutter = 4

            [bindings]
            exit = "Ctrl+Alt+Q"
        "#,
    );
    // Everything understood was applied, in spite of the noise around it.
    assert_eq!(cfg.mouse_mod, ALT);
    assert!(cfg.native_resize);
    assert_eq!((cfg.gap, cfg.margin), (12.0, Margin::all(8.0)), "one key, not the section");
    assert_eq!(
        cfg.binds,
        vec![("exit".to_string(), Some(chord(CTRL | ALT, 0x51)))]
    );

    let ignored: Vec<&str> = cfg
        .diagnostics
        .iter()
        .map(|d| match d {
            Diagnostic::ConfigIgnored { key } => key.as_str(),
            other => panic!("unexpected diagnostic {other:?}"),
        })
        .collect();
    assert_eq!(
        ignored,
        vec![
            "colour-scheme",
            "nonsense",
            "mouse.wobble",
            "experimental.time-travel",
            "layout.gutter"
        ]
    );
}

#[test]
fn a_file_that_is_not_toml_at_all_says_so_and_leaves_the_defaults_standing() {
    let cfg = Config::parse("[bindings\nexit =");
    assert_eq!(cfg.mouse_mod, WIN);
    assert!(cfg.binds.is_empty());
    assert_eq!(cfg.diagnostics.len(), 1, "one diagnostic, not one per line");
}

#[test]
fn values_of_the_wrong_shape_are_ignored_key_by_key() {
    let table = [
        // (text, the key that must be named as ignored)
        ("[mouse]\nmod = 3\n", "mouse.mod"),
        ("[mouse]\nmod = \"hyper\"\n", "mouse.mod"),
        ("[mouse]\npx-per-unit = \"fast\"\n", "mouse.px-per-unit"),
        ("[mouse]\npx-per-unit = 0\n", "mouse.px-per-unit"),
        (
            "[experimental]\nnative-resize = \"yes\"\n",
            "experimental.native-resize",
        ),
        (
            "[window]\ndefault-width = \"wide\"\n",
            "window.default-width",
        ),
        ("[window]\ndefault-width = 7\n", "window.default-width"),
        ("[keyboard]\nmask-vk = 999\n", "keyboard.mask-vk"),
        ("[keyboard]\nchord-sheet = \"yes\"\n", "keyboard.chord-sheet"),
        // Whole logical pixels: a fraction is the wrong shape here, and so is a
        // distance below zero.
        ("[layout]\ngap = 8.5\n", "layout.gap"),
        ("[layout]\nmargin = \"wide\"\n", "layout.margin"),
        ("[layout]\nmargin = -1\n", "layout.margin"),
        ("layout = 1\n", "layout"),
        // A colour is `#RRGGBB` and nothing else. Eight digits are refused rather
        // than truncated: alpha belongs to the window, not to the colour, and
        // silently dropping a channel the user typed is the one break tolerance
        // cannot catch.
        ("[appearance]\naccent = \"E0A020\"\n", "appearance.accent"),
        ("[appearance]\naccent = \"#E0A0\"\n", "appearance.accent"),
        ("[appearance]\naccent = \"#E0A020FF\"\n", "appearance.accent"),
        ("[appearance]\naccent = \"#GGA020\"\n", "appearance.accent"),
        ("[appearance]\nmuted = 12\n", "appearance.muted"),
        ("[appearance]\nring = 2.5\n", "appearance.ring"),
        ("[appearance]\nring = -1\n", "appearance.ring"),
        ("[appearance]\ntab-strip = \"tall\"\n", "appearance.tab-strip"),
        ("[appearance]\nglow = 1\n", "appearance.glow"),
        ("appearance = 1\n", "appearance"),
        // The bar's height is whole logical pixels like every other distance, and its
        // switch is a boolean and not the string "true".
        ("[bar]\nenabled = 1\n", "bar.enabled"),
        ("[bar]\nheight = 24.5\n", "bar.height"),
        ("[bar]\nheight = -1\n", "bar.height"),
        ("[bar]\nedge = \"bottom\"\n", "bar.edge"),
        ("bar = 1\n", "bar"),
        ("[bindings]\nexit = 42\n", "bindings.exit"),
        (
            "[bindings]\nexit = \"Win+Nonsense\"\n",
            "bindings.exit = \"Win+Nonsense\"",
        ),
        ("bindings = 1\n", "bindings"),
        ("workspace = 1\n", "workspace"),
        (
            "[[workspace]]\nopen-on-output = \"DISPLAY1\"\n",
            "workspace with no name",
        ),
    ];
    for (text, key) in table {
        let cfg = Config::parse(text);
        let keys: Vec<String> = cfg
            .diagnostics
            .iter()
            .filter_map(|d| match d {
                Diagnostic::ConfigIgnored { key } => Some(key.clone()),
                _ => None,
            })
            .collect();
        assert!(
            keys.iter().any(|k| k == key),
            "{text:?} should have named {key}, said {keys:?}"
        );
    }
}

#[test]
fn appearance_carries_five_colour_roles_and_two_sizes() {
    let cfg = Config::parse(
        r##"
            [appearance]
            background = "#101418"
            foreground = "#F0F0F0"
            accent     = "#3AA0FF"
            muted      = "#607080"
            alarm      = "#FF4040"
            ring       = 6
            tab-strip  = 28
        "##,
    );
    assert_eq!(
        cfg.palette,
        config::Palette {
            background: 0x101418,
            foreground: 0xF0F0F0,
            accent: 0x3AA0FF,
            muted: 0x607080,
            alarm: 0xFF4040,
        }
    );
    assert_eq!((cfg.ring, cfg.tab_strip), (6.0, 28.0));
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn a_floating_window_wears_its_own_ring_colour() {
    let cfg = Config::parse("[appearance]\nfloating-ring = \"#40C080\"\n");
    assert_eq!(cfg.floating_ring, 0x40C080);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert_ne!(
        Config::default().floating_ring,
        Config::default().palette.accent,
        "out of the box a float's ring is told apart from a column's"
    );
}

#[test]
fn a_malformed_colour_is_named_and_leaves_that_one_role_at_its_default() {
    let cfg = Config::parse("[appearance]\naccent = \"amber\"\nmuted = \"#405060\"\n");
    let default = config::Palette::default();
    assert_eq!(
        cfg.palette.accent, default.accent,
        "the role the file got wrong keeps the default"
    );
    assert_eq!(
        cfg.palette.muted, 0x405060,
        "and the line after it still speaks"
    );
    assert_eq!(cfg.diagnostics.len(), 1);
}

#[test]
fn zero_is_how_the_ring_and_the_strip_are_turned_off_and_it_is_not_an_error() {
    let cfg = Config::parse("[appearance]\nring = 0\ntab-strip = 0\n");
    assert_eq!((cfg.ring, cfg.tab_strip), (0.0, 0.0));
    assert!(
        cfg.diagnostics.is_empty(),
        "a thickness of zero is a picture, not a mistake"
    );
}

// --------------------------------------------------------------------------------
// The top bar
// --------------------------------------------------------------------------------

/// The top edge as the file draws it: its state and its thickness.
fn top(cfg: &Config) -> (niriwin::model::shell_config::EdgeState, f64) {
    (cfg.shell_settings().edges[0].state, cfg.top_height())
}

#[test]
fn the_bar_is_on_by_default_and_the_old_switch_and_height_read_into_the_top_edge() {
    use niriwin::model::shell_config::EdgeState::{Band, Off};
    assert_eq!(
        top(&Config::default()),
        (Band, 32.0),
        "the bar is on out of the box: it is the program's only standing surface"
    );

    let cfg = Config::parse("[bar]
enabled = false
height = 40
");
    assert_eq!(top(&cfg), (Off, 40.0));
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn a_bar_of_zero_height_is_a_registered_bar_and_not_a_bar_turned_off() {
    let cfg = Config::parse("[bar]
height = 0
");
    assert_eq!(
        top(&cfg),
        (niriwin::model::shell_config::EdgeState::Band, 0.0),
        "height is not the switch: unlike the ring and the tab strip, a bar of zero          height stays a registered application bar, and the edge's state is the only way off"
    );
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn a_malformed_bar_height_is_named_and_the_line_after_it_still_speaks() {
    let cfg = Config::parse("[bar]
height = \"tall\"
enabled = false
");
    assert_eq!(
        cfg.top_height(),
        Config::default().top_height(),
        "the key the file got wrong keeps the default"
    );
    assert!(!cfg.shell_settings().edges[0].state.is_on(), "and the line after it still speaks");
    assert_eq!(cfg.diagnostics.len(), 1);
}

// --------------------------------------------------------------------------------
// Content drag
// --------------------------------------------------------------------------------

#[test]
fn content_drag_ships_with_the_helpers_the_spec_names_and_reads_every_key() {
    let d = Config::default().content_drag;
    assert_eq!(
        (d.shelf, d.keyboard, d.guess, d.hold_ms),
        (false, true, false, 400)
    );
    let cfg = Config::parse(
        "[content-drag]\nzoomed-view = false\noverview = false\narrows = false\nshelf = true\n\
         keyboard = false\nguess = true\nhold-ms = 150\nzoom = 90\n",
    );
    let d = cfg.content_drag;
    assert_eq!(
        (d.shelf, d.keyboard, d.guess, d.hold_ms),
        (true, false, true, 150)
    );
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn the_retired_overview_switch_loads_silently_and_changes_nothing() {
    let cfg = Config::parse("[content-drag]\noverview = false\n");
    assert_eq!(cfg.content_drag, Config::default().content_drag);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn edge_dwell_is_accepted_and_ignored() {
    let cfg = Config::parse("[content-drag]\nedge-dwell = true\n");
    assert_eq!(cfg.content_drag, Config::default().content_drag);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn the_edge_scroll_tables_carry_niris_numbers_and_read_niris_keys() {
    let d = Config::default();
    assert_eq!(
        (d.dnd_edge_view_scroll.band, d.dnd_edge_view_scroll.delay_ms, d.dnd_edge_view_scroll.max_speed),
        (30.0, 100, 1500.0)
    );
    assert_eq!(d.dnd_edge_workspace_switch.band, 50.0);
    let cfg = Config::parse(
        "[dnd-edge-view-scroll]\ntrigger-width = 40\ndelay-ms = 0\nmax-speed = 900.5\n\
         [dnd-edge-workspace-switch]\ntrigger-height = 60\ndelay-ms = 250\nmax-speed = 700\n",
    );
    let (v, w) = (cfg.dnd_edge_view_scroll, cfg.dnd_edge_workspace_switch);
    assert_eq!((v.band, v.delay_ms, v.max_speed), (40.0, 0, 900.5));
    assert_eq!((w.band, w.delay_ms, w.max_speed), (60.0, 250, 700.0));
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn a_bad_edge_scroll_value_is_named_and_keeps_its_default() {
    for (text, key) in [
        ("[dnd-edge-view-scroll]\ntrigger-width = 0\n", "dnd-edge-view-scroll.trigger-width"),
        ("[dnd-edge-view-scroll]\ntrigger-height = 10\n", "dnd-edge-view-scroll.trigger-height"),
        ("[dnd-edge-workspace-switch]\ndelay-ms = -1\n", "dnd-edge-workspace-switch.delay-ms"),
        ("dnd-edge-view-scroll = 1\n", "dnd-edge-view-scroll"),
    ] {
        let cfg = Config::parse(text);
        assert_eq!(cfg.dnd_edge_view_scroll, Config::default().dnd_edge_view_scroll, "{text:?}");
        assert_eq!(cfg.dnd_edge_workspace_switch, Config::default().dnd_edge_workspace_switch, "{text:?}");
        assert!(cfg.diagnostics.contains(&Diagnostic::ConfigIgnored { key: key.to_string() }), "{text:?}: {:?}", cfg.diagnostics);
    }
}

#[test]
fn the_removed_zoomed_view_keys_load_silently_and_change_nothing() {
    let cfg = Config::parse("[content-drag]\nzoomed-view = false\narrows = false\nzoom = 90\n");
    assert_eq!(cfg.content_drag, Config::default().content_drag);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
}

#[test]
fn a_content_drag_number_out_of_range_is_named_and_keeps_its_default() {
    for (text, key) in [
        ("[content-drag]\nhold-ms = 149\n", "content-drag.hold-ms"),
        ("[content-drag]\nhold-ms = 2001\n", "content-drag.hold-ms"),
        ("[content-drag]\nshelf = 1\n", "content-drag.shelf"),
        ("[content-drag]\nglow = 1\n", "content-drag.glow"),
        ("content-drag = 1\n", "content-drag"),
    ] {
        let cfg = Config::parse(text);
        assert_eq!(cfg.content_drag, Config::default().content_drag, "{text:?}");
        assert!(
            cfg.diagnostics.contains(&Diagnostic::ConfigIgnored { key: key.to_string() }),
            "{text:?} should have named {key}, said {:?}",
            cfg.diagnostics
        );
    }
}

// --------------------------------------------------------------------------------
// Chord spelling
// --------------------------------------------------------------------------------

#[test]
fn a_chord_is_a_whole_key_combination_spelled_out() {
    let table = [
        ("Win+Left", Some(chord(WIN, 0x25))),
        ("win+left", Some(chord(WIN, 0x25))),
        ("  Win + Shift + Left  ", Some(chord(WIN | SHIFT, 0x25))),
        // Win+Left and Win+Shift+Left are two unrelated rows, never one with a flag.
        (
            "Ctrl+Alt+Shift+Win+F12",
            Some(chord(WIN | CTRL | ALT | SHIFT, 0x7B)),
        ),
        ("Q", Some(chord(0, 0x51))),
        ("q", Some(chord(0, 0x51))),
        ("7", Some(chord(0, 0x37))),
        ("Alt+Comma", Some(chord(ALT, 0xBC))),
        ("Control+Escape", Some(chord(CTRL, 0x1B))),
        ("Super+PageDown", Some(chord(WIN, 0x22))),
        // The escape hatch for a key on a keyboard nobody here owns.
        ("Win+0xE8", Some(chord(WIN, 0xE8))),
        // Two keys is not a chord the hook can ever report.
        ("Win+A+B", None),
        ("Win", None),
        ("Win+Wobble", None),
        ("", None),
    ];
    for (text, want) in table {
        assert_eq!(config::parse_chord(text), want, "spelling {text:?}");
    }
}

// --------------------------------------------------------------------------------
// The per-line override
// --------------------------------------------------------------------------------

/// The table as a sorted list, so two of them can be compared row by row.
fn rows(b: &Bindings) -> Vec<(u32, u32, &'static str)> {
    let mut v: Vec<(u32, u32, &'static str)> = b
        .rows()
        .map(|(c, a)| (c.modifiers, c.vk, a.as_str()))
        .collect();
    v.sort_unstable();
    v
}

#[test]
fn rebinding_one_action_changes_only_it() {
    let defaults = Bindings::new();
    let mut b = Bindings::new();
    let cfg = Config::parse("[bindings]\nfocus-column-right = \"Alt+Shift+K\"\n");
    assert!(cfg.apply_bindings(&mut b).is_empty());

    let (was, now) = (rows(&defaults), rows(&b));
    let gone: Vec<_> = was.iter().filter(|r| !now.contains(r)).collect();
    let new: Vec<_> = now.iter().filter(|r| !was.contains(r)).collect();
    assert_eq!(gone.len(), 1, "exactly one row left: {gone:?}");
    assert_eq!(new.len(), 1, "exactly one row arrived: {new:?}");
    assert_eq!(gone[0].2, "focus-column-right");
    assert_eq!(*new[0], (ALT | SHIFT, 0x4B, "focus-column-right"));

    // The old spelling belongs to whoever wants it again; the new one is ours.
    assert_eq!(b.action(chord(WIN, 0x27)), None);
    assert_eq!(
        b.action(chord(ALT | SHIFT, 0x4B)),
        Some(Action::FocusColumnRight)
    );
    // And every other default is still live, one by one.
    assert_eq!(b.action(chord(WIN, 0x25)), Some(Action::FocusColumnLeft));
    assert_eq!(b.action(chord(WIN | SHIFT, 0x45)), Some(Action::Exit));
    assert_eq!(b.len(), defaults.len());
}

#[test]
fn a_binding_can_be_given_back_to_windows_one_line_at_a_time() {
    let defaults = Bindings::new();
    for spelling in ["none", "NONE", "", "   "] {
        let mut b = Bindings::new();
        let cfg = Config::parse(&format!("[bindings]\nworkspace-down = \"{spelling}\"\n"));
        assert!(cfg.apply_bindings(&mut b).is_empty());
        assert_eq!(b.action(chord(WIN, 0x28)), None, "{spelling:?} unbinds");
        assert_eq!(
            b.lookup(chord(WIN, 0x28), Gate::default()),
            Verdict::default(),
            "and the hook passes it straight through - 'NiriWin took nothing from me'"
        );
        // Nothing else moved.
        assert_eq!(b.len(), defaults.len() - 1);
        assert_eq!(b.action(chord(WIN, 0x26)), Some(Action::WorkspaceUp));
    }
}

#[test]
fn an_action_this_version_has_no_verb_for_is_reported_and_the_table_is_untouched() {
    let mut b = Bindings::new();
    let cfg = Config::parse("[bindings]\nfly-to-the-moon = \"Win+Z\"\nexit = \"Win+Q\"\n");
    let out = cfg.apply_bindings(&mut b);
    assert_eq!(
        out,
        vec![Diagnostic::ConfigIgnored {
            key: "bindings.fly-to-the-moon".to_string()
        }]
    );
    // The line after it was still read: an unknown key never blocks the rest.
    assert_eq!(b.action(chord(WIN, 0x51)), Some(Action::Exit));
    assert_eq!(b.action(chord(WIN, 0x5A)), None, "and nothing was invented");

    // A verb this version *does* know, handed an index it does not take, is the same
    // mistake said differently: this version cannot do what that line asks.
    let mut b = Bindings::new();
    let out = Config::parse("[bindings]\n\"exit 2\" = \"Win+Q\"\n").apply_bindings(&mut b);
    assert_eq!(
        out,
        vec![Diagnostic::ConfigIgnored {
            key: "bindings.exit 2".to_string()
        }]
    );
    assert_eq!(b.action(chord(WIN, 0x51)), None);
    assert_eq!(rows(&b), rows(&Bindings::new()), "the table is untouched");
}

#[test]
fn the_swallow_condition_travels_with_the_verb_it_belongs_to() {
    // Every row of the table is ours whoever holds the foreground - the two requests to
    // reality included, since they address the window the person is looking at and that
    // window need not be one the model manages.
    let defaults = Bindings::new();
    for (c, _action) in defaults.rows() {
        assert_eq!(defaults.lookup(c, Gate::default()), ours(true), "{c:?}");
    }
    // A rebound verb answers the same way on its new spelling.
    let mut b = Bindings::new();
    Config::parse("[bindings]\nfocus-column-left = \"Ctrl+Shift+H\"\n").apply_bindings(&mut b);
    assert_eq!(
        b.lookup(chord(CTRL | SHIFT, 0x48), Gate::default()),
        ours(false),
        "no Win and no Alt held: there is no menu to mask"
    );
}

#[test]
fn a_rebound_chord_holding_win_or_alt_still_asks_for_the_masking_key() {
    let mut b = Bindings::new();
    Config::parse("[bindings]\nexit = \"Win+Ctrl+Q\"\n[keyboard]\nmask-vk = 0x07\n")
        .apply_bindings(&mut b);
    assert_eq!(b.lookup(chord(WIN | CTRL, 0x51), Gate::default()), ours(true));
    // Alt asks for it too, and has to: a swallowed Alt keydown/keyup pair with nothing
    // between them drops into the foreground window's menu bar.
    let mut b = Bindings::new();
    Config::parse("[bindings]\nexit = \"Ctrl+Alt+Q\"\n").apply_bindings(&mut b);
    assert_eq!(b.lookup(chord(CTRL | ALT, 0x51), Gate::default()), ours(true));
    assert_eq!(
        Bindings::new().mask_vk,
        0xE8,
        "the masking key is a parameter, not a constant"
    );
}

#[test]
fn every_verb_the_dictionary_holds_can_be_rebound_by_name() {
    // The override loop reads the vocabulary off the action list, so a verb with no
    // default chord is nameable too - and this version ships three of those.
    for (name, arity) in actions::vocabulary() {
        // A verb that takes an index is named with one; the index is 1-based here.
        let key = match arity {
            0 => name.to_string(),
            _ => format!("{name} 1"),
        };
        let mut b = Bindings::new();
        let cfg = Config::parse(&format!("[bindings]\n\"{key}\" = \"Ctrl+Alt+Shift+F24\"\n"));
        assert!(cfg.apply_bindings(&mut b).is_empty(), "{key} is not a verb");
        assert_eq!(
            b.action(chord(CTRL | ALT | SHIFT, 0x87))
                .map(|a| a.as_str()),
            Some(name),
            "{name} did not take the new spelling"
        );
    }
}

// --------------------------------------------------------------------------------
// The rest of the file
// --------------------------------------------------------------------------------

#[test]
fn the_mouse_mod_role_is_remappable_and_taking_nothing_is_a_legal_choice() {
    let table = [
        ("win", WIN),
        ("Super", WIN),
        ("ctrl", CTRL),
        ("control", CTRL),
        ("alt", ALT),
        ("shift", SHIFT),
        // Not one of the four: the mouse layer takes nothing at all.
        ("none", NO_MOD),
        ("", NO_MOD),
    ];
    for (name, bit) in table {
        let cfg = Config::parse(&format!("[mouse]\nmod = \"{name}\"\n"));
        assert_eq!(cfg.mouse_mod, bit, "mod = {name:?}");
        assert!(cfg.diagnostics.is_empty(), "mod = {name:?}");
    }
    // "Takes nothing" has to be *outside* the four bits, because that is exactly how
    // the hook reads it (`shell::mouse::mod_held`).
    assert_eq!(NO_MOD & (WIN | CTRL | ALT | SHIFT), 0);
}

#[test]
fn the_calibration_knob_and_the_experimental_toggle_are_read() {
    let cfg = Config::parse("[mouse]\npx-per-unit = 2.5\n[experimental]\nnative-resize = true\n");
    assert_eq!(cfg.px_per_unit, 2.5);
    assert!(cfg.native_resize);
    // An integer is a number too - nobody types `1.0` for one pixel.
    assert_eq!(Config::parse("[mouse]\npx-per-unit = 3\n").px_per_unit, 3.0);
}

#[test]
fn the_reserved_default_width_hook_speaks_preset_or_fraction() {
    let table = [
        ("1/3", DefaultWidth::Preset(WidthPreset::OneThird)),
        ("one-third", DefaultWidth::Preset(WidthPreset::OneThird)),
        ("1/2", DefaultWidth::Preset(WidthPreset::Half)),
        ("half", DefaultWidth::Preset(WidthPreset::Half)),
        ("2/3", DefaultWidth::Preset(WidthPreset::TwoThirds)),
        ("full", DefaultWidth::Preset(WidthPreset::Full)),
        // A fraction off the cycle is a fraction, never a pixel count.
        ("0.4", DefaultWidth::Fraction(0.4)),
        ("2/5", DefaultWidth::Fraction(0.4)),
    ];
    for (text, want) in table {
        let cfg = Config::parse(&format!("[window]\ndefault-width = \"{text}\"\n"));
        assert_eq!(cfg.default_width, want, "default-width = {text:?}");
        assert!(cfg.diagnostics.is_empty(), "default-width = {text:?}");
    }
    // A fraction resolves against the viewport, and a preset stays a preset.
    assert_eq!(
        DefaultWidth::Fraction(0.25)
            .column(1200.0, 0.0)
            .resolve(1200.0, 0.0),
        300.0
    );
    assert_eq!(
        DefaultWidth::Preset(WidthPreset::Half)
            .column(1200.0, 0.0)
            .resolve(800.0, 0.0),
        400.0,
        "a preset that travels to another monitor is still a half of it"
    );
}

// --------------------------------------------------------------------------------
// Named workspaces and `open-on-output`
// --------------------------------------------------------------------------------

fn named(name: &str, output: Option<&str>) -> NamedWorkspace {
    NamedWorkspace {
        name: name.to_string(),
        output: output.map(str::to_string),
        slot: None,
    }
}

fn slotted(name: &str, output: Option<&str>, slot: usize) -> NamedWorkspace {
    NamedWorkspace { slot: Some(slot), ..named(name, output) }
}

#[test]
fn a_named_workspace_says_which_of_the_ten_slots_it_labels() {
    let cfg = Config::parse(
        r#"
            [[workspace]]
            name = "web"
            slot = 3

            [[workspace]]
            name = "chat"
            slot = 11

            [[workspace]]
            name = "mail"
            slot = "2"
        "#,
    );
    // 1-based in the file, 0-based in the model - the same shift `focus-workspace 3` makes.
    assert_eq!(
        cfg.workspaces,
        vec![slotted("web", None, 2), named("chat", None), named("mail", None)],
        "a slot past the tenth or of the wrong shape is stepped over; the name stands"
    );
    assert_eq!(cfg.diagnostics.len(), 2, "{:?}", cfg.diagnostics);
}

#[test]
fn a_slotted_name_sits_on_its_slot_and_an_unslotted_one_takes_the_first_free() {
    let ws = [
        named("web", None),
        slotted("chat", None, 0),
        slotted("mail", Some(r"\\.\DISPLAY2"), 6),
        named("music", None),
    ];
    let (places, diagnostics) = config::place_workspaces(&ws, &outputs());
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        places,
        vec![
            (MON, 1, "web".to_string()),
            (MON, 0, "chat".to_string()),
            (MON2, 6, "mail".to_string()),
            (MON, 2, "music".to_string()),
        ],
        "config order in the answer; the slot a user chose is never taken by file order"
    );
}

#[test]
fn a_monitors_ten_slots_answer_with_the_names_they_carry() {
    let ws = [
        slotted("web", None, 2),
        named("chat", None),
        slotted("mail", Some(r"\\.\DISPLAY2"), 9),
        slotted("away", Some(r"\\.\DISPLAY7"), 4),
    ];
    let names = |device| config::slot_names(&ws, &outputs(), device);
    let some = |s: &str| Some(s.to_string());
    // `away` names a monitor that is not connected, so today it starts on the primary -
    // and the primary's list says so, because it shows what startup will seat.
    let mut primary = vec![None; 10];
    primary[0] = some("chat");
    primary[2] = some("web");
    primary[4] = some("away");
    assert_eq!(names(None), primary);
    assert_eq!(names(Some(r"\\.\display1")), primary, "the primary by its own name too");
    let mut second = vec![None; 10];
    second[9] = some("mail");
    assert_eq!(names(Some(r"\\.\DISPLAY2")), second);
    let mut away = vec![None; 10];
    away[4] = some("away");
    assert_eq!(names(Some(r"\\.\DISPLAY7")), away, "an unplugged monitor keeps its names");
}

#[test]
fn two_names_for_one_slot_leave_it_to_the_first() {
    let ws = [slotted("web", None, 4), slotted("chat", Some(r"\\.\DISPLAY1"), 4)];
    let (places, diagnostics) = config::place_workspaces(&ws, &outputs());
    assert_eq!(places, vec![(MON, 4, "web".to_string())]);
    assert_eq!(diagnostics.len(), 1);
    match &diagnostics[0] {
        Diagnostic::ConfigIgnored { key } => {
            assert!(key.contains("chat") && key.contains("web"), "{key}")
        }
        other => panic!("unexpected diagnostic {other:?}"),
    }
}

fn outputs() -> Vec<Output> {
    vec![
        Output {
            name: r"\\.\DISPLAY1".to_string(),
            id: MON,
            primary: true,
            key: None,
            label: None,
        },
        Output {
            name: r"\\.\DISPLAY2".to_string(),
            id: MON2,
            primary: false,
            key: None,
            label: None,
        },
    ]
}

#[test]
fn named_workspaces_are_parsed_in_file_order() {
    let cfg = Config::parse(
        r#"
            [[workspace]]
            name = "web"

            [[workspace]]
            name = "chat"
            open-on-output = "\\\\.\\DISPLAY2"
        "#,
    );
    assert_eq!(
        cfg.workspaces,
        vec![named("web", None), named("chat", Some(r"\\.\DISPLAY2"))]
    );
    assert!(cfg.diagnostics.is_empty());
}

#[test]
fn named_workspaces_sit_at_the_top_of_their_own_monitors_list_in_config_order() {
    let ws = [
        named("web", None),
        named("chat", Some(r"\\.\DISPLAY2")),
        named("mail", Some(r"\\.\DISPLAY1")),
        named("music", Some(r"\\.\DISPLAY2")),
    ];
    let (places, diagnostics) = config::place_workspaces(&ws, &outputs());
    assert!(diagnostics.is_empty());
    assert_eq!(
        places,
        vec![
            (MON, 0, "web".to_string()),
            (MON2, 0, "chat".to_string()),
            (MON, 1, "mail".to_string()),
            (MON2, 1, "music".to_string()),
        ],
        "indices 0..n per monitor, in config order, and numbering is per monitor"
    );
}

#[test]
fn open_on_output_naming_a_monitor_that_is_not_there_falls_back_to_the_primary() {
    let ws = [named("web", Some(r"\\.\DISPLAY9")), named("chat", None)];
    let (places, diagnostics) = config::place_workspaces(&ws, &outputs());
    // The workspace still exists - the name is the reason it lives, and the missing
    // monitor is not a reason to refuse it.
    assert_eq!(
        places,
        vec![(MON, 0, "web".to_string()), (MON, 1, "chat".to_string())]
    );
    assert_eq!(diagnostics.len(), 1);
    match &diagnostics[0] {
        Diagnostic::ConfigIgnored { key } => {
            assert!(key.contains("DISPLAY9"), "{key}");
            assert!(key.contains("web"), "{key}");
        }
        other => panic!("unexpected diagnostic {other:?}"),
    }
}

#[test]
fn a_monitor_name_is_matched_without_regard_to_case_and_a_desktop_with_none_places_nothing() {
    for spelling in [r"\\.\display2", r"\\.\DISPLAY2", "DISPLAY2", " display2 "] {
        let ws = [named("web", Some(spelling))];
        let (places, diagnostics) = config::place_workspaces(&ws, &outputs());
        assert_eq!(places, vec![(MON2, 0, "web".to_string())], "{spelling:?}");
        assert!(diagnostics.is_empty(), "{spelling:?}");
    }
    let ws = [named("web", Some(r"\\.\DISPLAY2"))];
    // No monitors at all is not a case that produces a workspace on a monitor that
    // does not exist.
    assert_eq!(config::place_workspaces(&ws, &[]).0, Vec::new());
}

// --------------------------------------------------------------------------------
// The experimental toggle's arithmetic
// --------------------------------------------------------------------------------

#[test]
fn a_frame_that_did_not_change_size_is_a_move_and_not_a_resize() {
    let asked = Rect::new(0.0, 0.0, 400.0, 900.0);
    // Moved a long way, same size: an ordinary title-bar drag.
    assert_eq!(
        config::native_resize(Rect::new(700.0, 300.0, 400.0, 900.0), asked, 900.0),
        None
    );
    // A pixel of rounding is not a resize either.
    assert_eq!(
        config::native_resize(Rect::new(0.0, 0.0, 400.5, 900.0), asked, 900.0),
        None
    );
    // The horizontal border: a column width, and the height share left alone.
    assert_eq!(
        config::native_resize(Rect::new(0.0, 0.0, 700.0, 900.0), asked, 900.0),
        Some((700.0, None))
    );
    // The bottom border: a fraction of the viewport, never a pixel count.
    assert_eq!(
        config::native_resize(Rect::new(0.0, 0.0, 400.0, 450.0), asked, 900.0),
        Some((400.0, Some(0.5)))
    );
    // The corner: both.
    assert_eq!(
        config::native_resize(Rect::new(0.0, 0.0, 600.0, 450.0), asked, 900.0),
        Some((600.0, Some(0.5)))
    );
}

// --------------------------------------------------------------------------------
// The seam: config reaching the strip
// --------------------------------------------------------------------------------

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
    fn with(text: &str) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            clock: 1_000,
        };
        b.layout.configure(&Config::parse(text), &[]);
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
    }

    /// The window arrives where it was asked to - what the shell reports back.
    fn lands(&mut self, id: u64) {
        self.clock += 1;
        let at_ms = self.clock;
        let id = WindowId(id);
        let Some(Target::MoveAndSize(frame)) = self.placed.get(&id).copied() else {
            return;
        };
        self.feed(DomainEvent::WindowMoved { id, frame, at_ms });
    }

    fn key(&mut self, modifiers: u32, vk: u32) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Key {
            chord: chord(modifiers, vk),
            at_ms,
        })
    }

    fn rect(&self, id: u64) -> Option<Rect> {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => Some(*r),
            _ => None,
        }
    }

    fn parked(&self, id: u64) -> bool {
        matches!(
            self.placed.get(&WindowId(id)),
            Some(Target::MoveOnly { .. })
        )
    }

    /// The user takes a border and pulls: the same drag frame a title-bar drag opens.
    fn border_drag(&mut self, id: u64, to: Rect) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        let wid = WindowId(id);
        self.feed(DomainEvent::DragStarted { id: wid, at_ms });
        self.feed(DomainEvent::WindowMoved {
            id: wid,
            frame: to,
            at_ms: at_ms + 1,
        });
        self.feed(DomainEvent::DragEnded {
            id: wid,
            cause: DragEndCause::MoveSizeEnd,
            drop_point: (to.x, to.y),
            at_ms: at_ms + 2,
        })
    }
}

#[test]
fn a_rebound_chord_drives_the_strip_and_the_default_one_no_longer_does() {
    let mut b = Bench::with("[bindings]\nfocus-column-right = \"Alt+Shift+K\"\n");
    for (i, x) in [(1u64, 0.0), (2, 500.0), (3, 1000.0)] {
        b.born(i, x);
        b.lands(i);
    }
    b.feed(DomainEvent::FocusObserved {
        id: WindowId(1),
        monitor: MON,
        has_owner: false,
        at_ms: 900,
    });
    // The default spelling is the application's again: nothing happens on this side of
    // the hook.
    assert!(
        b.key(WIN, 0x27).is_empty(),
        "Win+Right is not ours any more"
    );
    // The new one is the verb, whole: focus steps right and the viewport follows.
    let out = b.key(ALT | SHIFT, 0x4B);
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Focus { id } if *id == WindowId(2))),
        "the rebound chord focused the next column: {out:?}"
    );
}

#[test]
fn a_workspace_named_in_config_is_alive_from_startup_and_empty() {
    let cfg = Config::parse(
        r#"
            [[workspace]]
            name = "web"

            [[workspace]]
            name = "chat"
        "#,
    );
    let mut b = Bench::with("");
    // The shell's half, exactly as `shell::config_io` performs it.
    let (places, diagnostics) = config::place_workspaces(
        &cfg.workspaces,
        &[Output {
            name: r"\\.\DISPLAY1".to_string(),
            id: MON,
            primary: true,
            key: None,
            label: None,
        }],
    );
    assert!(diagnostics.is_empty());
    for (mon, idx, name) in places {
        b.layout.name_workspace(mon, idx, &name);
    }

    b.born(1, 0.0);
    b.lands(1);
    assert!(
        !b.parked(1),
        "the window is on `web`, the workspace being shown"
    );

    // Down onto `chat` - which exists only because it is named, and is empty.
    b.key(WIN, 0x28);
    assert!(
        b.parked(1),
        "stepping onto the named empty workspace parks the strip"
    );
    // Down again: the unnamed empty one the invariant keeps at the bottom.
    b.key(WIN, 0x28);
    b.key(WIN, 0x26);
    assert!(
        b.parked(1),
        "`chat` is still between the bottom and home, so one step up is not home"
    );
    b.key(WIN, 0x26);
    assert!(!b.parked(1), "and one more step is");
}

#[test]
fn a_native_frame_resize_is_resistance_until_the_experimental_toggle_says_otherwise() {
    // The air is turned off for both benches below: this test is about the drag
    // frame, and the layout area has a file of its own to be measured in.
    const NO_AIR: &str = "[layout]\ngap = 0\nmargin = 0\n\
                          [appearance]\ntab-strip = 0\n";

    // Off: the drag frame closes and the model asks for its own width back.
    let mut off = Bench::with(NO_AIR);
    off.born(1, 0.0);
    off.lands(1);
    assert_eq!(off.rect(1).map(|r| r.w), Some(THIRD));
    let out = off.border_drag(1, Rect::new(0.0, 0.0, 700.0, 900.0));
    assert!(
        out.iter().any(|i| matches!(
            i,
            PlacementIntent::Batch(b)
                if b.entries().iter().any(|e| e.target == Target::MoveAndSize(
                    Rect::new(0.0, 0.0, THIRD, 900.0)))
        )),
        "the column's own width is asked for again: {out:?}"
    );
    assert_eq!(off.rect(1).map(|r| r.w), Some(THIRD));

    // On: the same gesture is a resize command, carried by the same drag frame.
    let mut on = Bench::with(&format!("{NO_AIR}[experimental]\nnative-resize = true\n"));
    on.born(1, 0.0);
    on.lands(1);
    on.border_drag(1, Rect::new(0.0, 0.0, 700.0, 900.0));
    assert_eq!(
        on.rect(1),
        Some(Rect::new(0.0, 0.0, 700.0, 900.0)),
        "the column took the width the border was dragged to"
    );

    // And the vertical axis of the same gesture is the window's height share.
    on.lands(1);
    on.border_drag(1, Rect::new(0.0, 0.0, 700.0, 450.0));
    assert_eq!(on.rect(1).map(|r| r.h), Some(450.0));
}

#[test]
fn the_default_width_hook_decides_what_a_new_column_is_born_at() {
    // Taken of the **layout area**, not of the work area: with the default 8/8 the
    // 1200-wide work area lends 1184, and a half of it is `0.5 * (1184 + 8) - 8`.
    let mut b = Bench::with("[window]\ndefault-width = \"1/2\"\n");
    b.born(1, 0.0);
    assert_eq!(b.rect(1).map(|r| r.w), Some(588.0));

    let mut f = Bench::with("[window]\ndefault-width = \"0.25\"\n");
    f.born(1, 0.0);
    assert_eq!(f.rect(1).map(|r| r.w), Some(290.0));

    // And with the air turned off it is the plain fraction of the whole work area,
    // which is what makes a nonzero gap a change of air and not of vocabulary.
    let mut n = Bench::with("[layout]\ngap = 0\nmargin = 0\n[window]\ndefault-width = \"1/2\"\n");
    n.born(1, 0.0);
    assert_eq!(n.rect(1).map(|r| r.w), Some(600.0));
}

#[test]
fn the_only_column_on_a_workspace_fills_the_strip_and_gives_the_width_back() {
    const NO_AIR: &str = "[layout]
gap = 0
margin = 0
";

    let mut b = Bench::with(&format!("{NO_AIR}[window]
full-width-when-alone = true
"));
    b.born(1, 0.0);
    assert_eq!(
        b.rect(1).map(|r| r.w),
        Some(1200.0),
        "alone on its workspace: the whole layout area"
    );

    b.born(2, 100.0);
    assert_eq!(
        (b.rect(1).map(|r| r.w), b.rect(2).map(|r| r.w)),
        (Some(400.0), Some(400.0)),
        "a neighbour appeared: the lent width is given back"
    );

    b.feed(DomainEvent::WindowVanished {
        id: WindowId(2),
        at_ms: 2_000,
    });
    assert_eq!(
        b.rect(1).map(|r| r.w),
        Some(1200.0),
        "alone again, and the rule is not a one-shot"
    );

    // A neighbour in the taskbar takes no room on the strip, so it is not a neighbour.
    b.born(3, 100.0);
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(3), minimized: true, at_ms: 3_000 });
    assert_eq!(b.rect(1).map(|r| r.w), Some(1200.0), "alone on screen is alone");
    b.feed(DomainEvent::MinimizedChanged { id: WindowId(3), minimized: false, at_ms: 3_001 });
    assert_eq!(b.rect(1).map(|r| r.w), Some(400.0), "back off the taskbar: width given back");

    // Off is the shipped position: nothing about a lone column is special without it.
    let mut off = Bench::with(NO_AIR);
    off.born(1, 0.0);
    assert_eq!(off.rect(1).map(|r| r.w), Some(400.0));
}

// --------------------------------------------------------------------------------
// Named columns
// --------------------------------------------------------------------------------

fn column(name: &str, tabbed: bool) -> config::NamedColumn {
    config::NamedColumn {
        name: name.to_string(),
        tabbed,
    }
}

#[test]
fn named_columns_are_declared_exactly_as_named_workspaces_are() {
    let cfg = Config::parse(
        r#"
            [[column]]
            name = "work"
            display = "tabbed"

            [[column]]
            name = "read"
            display = "normal"

            [[column]]
            name = "plain"
        "#,
    );
    assert_eq!(
        cfg.columns,
        vec![column("work", true), column("read", false), column("plain", false)],
        "in file order, and normal is what a column with no declaration is born as"
    );
    assert!(cfg.diagnostics.is_empty());
}

#[test]
fn a_column_declaration_carries_a_name_and_a_display_mode_and_nothing_else() {
    // No `width` here, and the omission is the decision: the column is seeded by the
    // `default-width` of the window that created it, so a third field would be a second
    // place to say one value. It is an unknown key like any other - named, stepped over,
    // and the declaration lives.
    let cfg = Config::parse(
        r#"
            [[column]]
            name = "work"
            width = "1/2"
            display = "sideways"
        "#,
    );
    assert_eq!(cfg.columns, vec![column("work", false)]);
    assert_eq!(
        cfg.diagnostics
            .iter()
            .map(|d| match d {
                Diagnostic::ConfigIgnored { key } => key.clone(),
                other => format!("{other:?}"),
            })
            .collect::<Vec<_>>(),
        vec!["column.width".to_string(), "column.display".to_string()]
    );
}

#[test]
fn a_column_with_no_name_is_not_a_declaration() {
    // An unnamed column is exactly what every ordinary column already is, so there is
    // nothing here to declare - the same answer a workspace with no name gets.
    let cfg = Config::parse("[[column]]\ndisplay = \"tabbed\"\n");
    assert!(cfg.columns.is_empty());
    assert!(matches!(
        cfg.diagnostics.as_slice(),
        [Diagnostic::ConfigIgnored { key }] if key == "column with no name"
    ));

    // And a `[column]` that is not a list of declarations at all is one ignored key.
    let cfg = Config::parse("[column]\nname = \"work\"\n");
    assert!(cfg.columns.is_empty());
    assert!(matches!(
        cfg.diagnostics.as_slice(),
        [Diagnostic::ConfigIgnored { key }] if key == "column"
    ));
}

#[test]
fn open_in_column_is_read_off_a_rule_and_a_malformed_one_is_stepped_over() {
    let cfg = Config::parse(
        r#"
            [[window-rule]]
            open-in-column = "work"
            match = { exe-ends-with = "term.exe" }

            [[window-rule]]
            open-in-column = 3
            match = { exe-ends-with = "notepad.exe" }
        "#,
    );
    assert_eq!(cfg.rules.len(), 2, "both rules live");
    assert_eq!(cfg.rules[0].properties.column.as_deref(), Some("work"));
    assert_eq!(
        cfg.rules[1].properties.column, None,
        "a property that could not be read narrows the rule and never widens it"
    );
    assert!(matches!(
        cfg.diagnostics.as_slice(),
        [Diagnostic::ConfigIgnored { key }] if key == "window-rule.open-in-column"
    ));
}

#[test]
fn open_on_output_is_read_off_a_rule_and_a_blank_one_is_stepped_over() {
    let cfg = Config::parse(
        r#"
            [[window-rule]]
            open-on-output = "\\\\.\\DISPLAY1"
            match = { exe-ends-with = "term.exe" }

            [[window-rule]]
            open-on-output = "   "
            match = { exe-ends-with = "notepad.exe" }
        "#,
    );
    assert_eq!(cfg.rules.len(), 2, "both rules live");
    assert_eq!(
        cfg.rules[0].properties.output.as_deref(),
        Some(r"\\.\DISPLAY1"),
        "stored as written; matching a device name is `model::classify`'s to do"
    );
    assert_eq!(
        cfg.rules[1].properties.output, None,
        "a blank name narrows the rule and never widens it"
    );
    assert!(matches!(
        cfg.diagnostics.as_slice(),
        [Diagnostic::ConfigIgnored { key }] if key == "window-rule.open-on-output"
    ));
}

#[test]
fn floating_size_and_position_are_read_off_a_rule_and_a_malformed_one_is_stepped_over() {
    let cfg = Config::parse(
        r#"
            [[window-rule]]
            floating = true
            floating-size = "1200x800"
            floating-position = "100,80"
            match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    assert_eq!(cfg.rules.len(), 1);
    assert_eq!(cfg.rules[0].properties.float_size, Some((1200, 800)));
    assert_eq!(cfg.rules[0].properties.float_pos, Some((100, 80)));

    // Whitespace around either half is tolerated, exactly as every other value is
    // trimmed before it is judged.
    let cfg = Config::parse(
        r#"
            [[window-rule]]
            floating-size = " 1200 x 800 "
            floating-position = " 100 , 80 "
            match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    assert_eq!(cfg.rules[0].properties.float_size, Some((1200, 800)));
    assert_eq!(cfg.rules[0].properties.float_pos, Some((100, 80)));

    // A value of the wrong shape is named and stepped over, and the rest of the rule -
    // both properties beside it - stands: the ordinary tolerance for a key beside
    // `match`, not the inverted one inside it.
    let cfg = Config::parse(
        r#"
            [[window-rule]]
            floating = true
            floating-size = "wide"
            floating-position = "100"
            match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    assert_eq!(cfg.rules.len(), 1, "the rule survives both");
    assert_eq!(cfg.rules[0].properties.floating, Some(true));
    assert_eq!(cfg.rules[0].properties.float_size, None);
    assert_eq!(cfg.rules[0].properties.float_pos, None);
    assert_eq!(
        cfg.diagnostics
            .iter()
            .map(|d| match d {
                Diagnostic::ConfigIgnored { key } => key.clone(),
                other => format!("{other:?}"),
            })
            .collect::<Vec<_>>(),
        vec![
            "window-rule.floating-size".to_string(),
            "window-rule.floating-position".to_string(),
        ]
    );
}

#[test]
fn a_rule_carrying_the_monitor_and_the_rectangle_round_trips() {
    let cfg = Config::parse(
        r#"
            [[window-rule]]
            floating = true
            open-on-output = "\\\\.\\DISPLAY2"
            floating-size = "640x480"
            floating-position = "0,0"
            match = { exe-ends-with = "player.exe" }
        "#,
    );
    assert_eq!(cfg.rules.len(), 1);
    let p = &cfg.rules[0].properties;
    assert_eq!(p.floating, Some(true));
    assert_eq!(p.output.as_deref(), Some(r"\\.\DISPLAY2"));
    assert_eq!(p.float_size, Some((640, 480)));
    assert_eq!(p.float_pos, Some((0, 0)));
    assert!(cfg.diagnostics.is_empty());
}

#[test]
fn relative_to_names_the_anchor_of_a_floating_position_and_absent_means_top_left() {
    use niriwin::model::rules::Anchor;
    let anchor = |line: &str| {
        Config::parse(&format!(
            "[[window-rule]]\nfloating = true\nfloating-position = \"16,16\"\n{line}\nmatch = {{ class-equals = \"Pip\" }}\n"
        ))
    };
    for (word, want) in [
        ("top-left", Anchor::TopLeft),
        ("top-right", Anchor::TopRight),
        ("bottom-left", Anchor::BottomLeft),
        ("bottom-right", Anchor::BottomRight),
        ("top", Anchor::Top),
        ("bottom", Anchor::Bottom),
        ("left", Anchor::Left),
        ("right", Anchor::Right),
    ] {
        let cfg = anchor(&format!("relative-to = \"{word}\""));
        assert_eq!(cfg.rules[0].properties.float_anchor, Some(want), "{word}");
        assert!(cfg.diagnostics.is_empty(), "{word}: {:?}", cfg.diagnostics);
    }
    assert_eq!(anchor("").rules[0].properties.float_anchor, None);

    // A word that is no anchor is named and stepped over; the rest of the rule stands.
    let cfg = anchor("relative-to = \"middle\"");
    assert_eq!(cfg.rules[0].properties.float_anchor, None);
    assert_eq!(cfg.rules[0].properties.float_pos, Some((16, 16)));
    assert!(matches!(
        cfg.diagnostics.as_slice(),
        [Diagnostic::ConfigIgnored { key }] if key == "window-rule.relative-to"
    ));
}

// ---------------------------------------------------------------------------------------
// The three movements (ticket 36)
// ---------------------------------------------------------------------------------------

#[test]
fn the_three_movements_default_to_the_shipped_spring() {
    let cfg = Config::parse("");
    let shipped = config::Animation::shipped();
    assert_eq!(cfg.animations.strip, shipped);
    assert_eq!(cfg.animations.workspace, shipped);
    assert_eq!(cfg.animations.overview, shipped);
    assert!(
        cfg.animations.respect_system,
        "the accessibility switch is honoured unless the user says otherwise"
    );
}

#[test]
fn each_movement_carries_its_own_two_knobs_and_its_own_switch() {
    // Both TOML spellings of a sub-table have to work, because both are what a person
    // writes: the section header and the inline table.
    let cfg = Config::parse(
        r#"
            [animations]
            respect-system-animation-setting = false
            workspace = { speed = 2.0, bounce = 0.5 }

            [animations.strip]
            speed = 0.25
            enabled = false
        "#,
    );
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert!(!cfg.animations.respect_system);
    assert_eq!(cfg.animations.strip.speed, 0.25);
    assert!(!cfg.animations.strip.enabled);
    assert_eq!(cfg.animations.strip.bounce, 0.0, "a knob nobody named keeps its default");
    assert_eq!(cfg.animations.workspace.speed, 2.0);
    assert_eq!(cfg.animations.workspace.bounce, 0.5);
    assert!(cfg.animations.workspace.enabled);
    assert_eq!(
        cfg.animations.overview,
        config::Animation::shipped(),
        "a movement the file did not mention is untouched"
    );
}

#[test]
fn a_knob_outside_its_range_is_reported_and_left_at_its_default() {
    // Reported and stepped over rather than clamped: clamping answers a number the user
    // did not type and says nothing about the one they did.
    let cfg = Config::parse(
        r#"
            [animations]
            strip = { speed = 40.0 }
            workspace = { bounce = -1 }
            overview = { speed = "fast", enabled = "yes", wobble = 3 }
            colour = "green"
        "#,
    );
    assert_eq!(cfg.animations.strip.speed, 1.0);
    assert_eq!(cfg.animations.workspace.bounce, 0.0);
    assert_eq!(cfg.animations.overview, config::Animation::shipped());
    let mut keys: Vec<String> = cfg
        .diagnostics
        .iter()
        .map(|d| match d {
            Diagnostic::ConfigIgnored { key } => key.clone(),
            other => format!("{other:?}"),
        })
        .collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "animations.colour".to_string(),
            "animations.overview.enabled".to_string(),
            "animations.overview.speed".to_string(),
            "animations.overview.wobble".to_string(),
            "animations.strip.speed".to_string(),
            "animations.workspace.bounce".to_string(),
        ]
    );
}

// --------------------------------------------------------------------------- the tones
//
// The palette's arithmetic (ticket 14), called directly - it is a pure function of five
// numbers and has no seam of its own. These replace the overview's old `halfway` unit
// test, which was this function with `t` nailed to a half.

/// One channel of a colour, so a test can say "red" without a shift in the assertion.
fn chan(c: u32, shift: u32) -> i32 {
    ((c >> shift) & 0xFF) as i32
}

/// A palette written light, which is the case with no branch to carry it: the same
/// formulas, read backwards by the numbers themselves.
fn daylight() -> config::Palette {
    config::Palette {
        background: 0xFF_FF_FF,
        foreground: 0x10_10_10,
        ..config::Palette::default()
    }
}

#[test]
fn a_channel_never_bleeds_into_its_neighbour() {
    use config::mix;
    // The extremes the old test asserted, at the ratio it was fixed to.
    assert_eq!(mix(0xFFFFFF, 0x000000, 0.5), 0x7F7F7F);
    assert_eq!(mix(0xFF0000, 0x0000FF, 0.5), 0x7F007F);
    assert_eq!(mix(0x123456, 0x123456, 0.5), 0x123456);
    // And at every ratio the ladder actually uses, on the pair that would bleed first.
    for t in [0.04, 0.05, 0.07, 0.10, 0.25, 0.60] {
        assert_eq!(mix(0x00FF00, 0xFF00FF, t) & 0x00FF00, mix(0xFF, 0x00, t) << 8);
        assert!(mix(0xFFFFFF, 0x000000, t) <= 0xFFFFFF);
    }
    // The two ends are the two colours themselves: `t` is a walk, not a wash.
    assert_eq!(mix(0x102030, 0xA0B0C0, 0.0), 0x102030);
    assert_eq!(mix(0x102030, 0xA0B0C0, 1.0), 0xA0B0C0);
}

#[test]
fn the_anchor_is_the_foreground_so_a_light_palette_inverts_itself() {
    let (dark, light) = (config::Palette::default(), daylight());
    for shift in [0, 8, 16] {
        let step = |p: &config::Palette| chan(p.surface(), shift) - chan(p.background, shift);
        assert!(step(&dark) > 0, "a dark page's card stands above it");
        assert!(step(&light) < 0, "a light page's card sinks below it");
        // And the stroke is the same step, deeper - on both, again with no branch.
        for p in [&dark, &light] {
            let (surface, stroke) = (
                chan(p.surface(), shift) - chan(p.background, shift),
                chan(p.stroke(), shift) - chan(p.background, shift),
            );
            assert!(stroke.abs() >= surface.abs(), "{surface} then {stroke}");
        }
    }
}

#[test]
fn pressed_is_shallower_than_hover_on_whatever_is_underneath() {
    let p = config::Palette::default();
    // Two different backings, because hover is relative: a card, and the page itself.
    for under in [p.background, p.surface(), p.accent] {
        for shift in [0, 8, 16] {
            let (hover, pressed) = (
                (chan(p.hover(under), shift) - chan(under, shift)).abs(),
                (chan(p.pressed(under), shift) - chan(under, shift)).abs(),
            );
            assert!(pressed <= hover, "under {under:#08x}: {pressed} vs {hover}");
        }
    }
    assert_ne!(p.hover(p.background), p.hover(p.surface()), "relative");
}

#[test]
fn secondary_is_quieter_than_foreground_and_disabled_is_quieter_still() {
    let p = config::Palette::default();
    for shift in [0, 8, 16] {
        let back = |c: u32| (chan(c, shift) - chan(p.background, shift)).abs();
        assert!(back(p.foreground) > back(p.secondary()));
        assert!(back(p.secondary()) > back(p.disabled()));
    }
}

// --------------------------------------------------------------------------------
// Shelf
// --------------------------------------------------------------------------------

#[test]
fn shelf_ships_with_its_defaults_and_reads_every_key() {
    use niriwin::model::config::ShelfButton;
    let s = Config::default().shelf;
    assert_eq!(
        (s.button, s.open_on_hold, s.clipboard_history, s.clipboard_size),
        (ShelfButton::Right, true, false, 25)
    );
    let cfg = Config::parse(
        "[shelf]\nbutton = \"workspaces\"\nopen-on-hold = false\ncolumns = 8\nrows = 1\n\
         clipboard-history = true\nclipboard-size = 100\n",
    );
    let s = cfg.shelf;
    assert_eq!(
        (s.button, s.open_on_hold, s.clipboard_history, s.clipboard_size),
        (ShelfButton::Workspaces, false, true, 100)
    );
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert_eq!(Config::parse("[shelf]\nbutton = \"centre\"\n").shelf.button, ShelfButton::Centre);
    // The master switch stays where it was.
    assert!(Config::parse("[content-drag]\nshelf = true\n").content_drag.shelf);
}

#[test]
fn a_shelf_value_out_of_range_is_named_and_keeps_its_default() {
    for (text, key) in [
        ("[shelf]\nbutton = \"left\"\n", "shelf.button"),
        ("[shelf]\nbutton = 1\n", "shelf.button"),
        ("[shelf]\nopen-on-hold = 1\n", "shelf.open-on-hold"),
        ("[shelf]\nclipboard-history = \"yes\"\n", "shelf.clipboard-history"),
        ("[shelf]\nclipboard-size = 9\n", "shelf.clipboard-size"),
        ("[shelf]\nclipboard-size = 101\n", "shelf.clipboard-size"),
        ("[shelf]\nglow = 1\n", "shelf.glow"),
        ("shelf = 1\n", "shelf"),
    ] {
        let cfg = Config::parse(text);
        assert_eq!(cfg.shelf, Config::default().shelf, "{text:?}");
        assert!(
            cfg.diagnostics.contains(&Diagnostic::ConfigIgnored { key: key.to_string() }),
            "{text:?} should have named {key}, said {:?}",
            cfg.diagnostics
        );
    }
}

#[test]
fn the_overview_mouse_choices_default_to_ours_and_read_both_words_or_name_a_bad_one() {
    use config::{LeftDrag, LoadHold, ShiftWheel};
    let d = Config::default();
    assert_eq!((d.overview_left_drag, d.overview_shift_wheel, d.overview_load_hold), (LeftDrag::Ours, ShiftWheel::Focus, LoadHold::Ring));
    let cfg = Config::parse("[layout]\noverview-left-drag = \"niri\"\noverview-shift-wheel = \"carry\"\noverview-load-hold = \"niri\"\n");
    assert_eq!((cfg.overview_left_drag, cfg.overview_shift_wheel, cfg.overview_load_hold), (LeftDrag::Niri, ShiftWheel::Carry, LoadHold::Niri));
    let cfg = Config::parse("[layout]\noverview-left-drag = \"both\"\n");
    assert_eq!(cfg.overview_left_drag, LeftDrag::Ours);
    assert!(cfg.diagnostics.contains(&Diagnostic::ConfigIgnored { key: "layout.overview-left-drag".to_string() }));
}

#[test]
fn choice_words_ignore_case_and_padding_like_the_rest_of_the_reader() {
    let cfg = Config::parse("[layout]
overview-left-drag = \" Niri \"
overview-shift-wheel = \"CARRY\"
");
    assert_eq!((cfg.overview_left_drag, cfg.overview_shift_wheel), (niriwin::model::config::LeftDrag::Niri, niriwin::model::config::ShiftWheel::Carry));
    assert_eq!(niriwin::model::rules::Anchor::parse("Bottom-Right"), Some(niriwin::model::rules::Anchor::BottomRight));
}

#[test]
fn drag_thumbnail_scale_defaults_to_two_fifths_reads_a_fraction_and_refuses_the_rest() {
    assert_eq!(Config::default().drag_thumbnail_scale, 0.4);
    for (text, want) in [("0.5", 0.5), ("1", 1.0), ("1.0", 1.0), ("0.05", 0.05)] {
        let cfg = Config::parse(&format!("[layout]\ndrag-thumbnail-scale = {text}\n"));
        assert_eq!(cfg.drag_thumbnail_scale, want, "{text}");
    }
    for text in ["0", "-0.2", "1.5", "\"big\""] {
        let cfg = Config::parse(&format!("[layout]\ndrag-thumbnail-scale = {text}\n"));
        assert_eq!(cfg.drag_thumbnail_scale, 0.4, "{text}");
        assert!(cfg.diagnostics.contains(&Diagnostic::ConfigIgnored { key: "layout.drag-thumbnail-scale".to_string() }), "{text}");
    }
}

#[test]
fn center_focused_column_defaults_to_never_and_reads_niris_three_words() {
    use config::CenterFocusedColumn;
    assert_eq!(Config::default().center_focused_column, CenterFocusedColumn::Never);
    for (word, want) in [("always", CenterFocusedColumn::Always), (" On-Overflow ", CenterFocusedColumn::OnOverflow), ("never", CenterFocusedColumn::Never)] {
        let cfg = Config::parse(&format!("[layout]\ncenter-focused-column = \"{word}\"\n"));
        assert_eq!(cfg.center_focused_column, want, "{word}");
    }
    let cfg = Config::parse("[layout]\ncenter-focused-column = \"sometimes\"\n");
    assert_eq!(cfg.center_focused_column, CenterFocusedColumn::Never);
    assert!(cfg.diagnostics.contains(&Diagnostic::ConfigIgnored { key: "layout.center-focused-column".to_string() }));
}

/// Audit 2026-11 (F-LAY-4): a birth size with a zero or negative side is not a size. It
/// used to be stored as typed and fed the floating fit a negative scale, making a window
/// thousands of pixels negative tall; now it is named and stepped over like "wide".
#[test]
fn a_floating_size_with_a_side_of_zero_or_below_is_ignored() {
    for bad in ["-100x500", "0x0", "800x0", "800x-1"] {
        let cfg = Config::parse(&format!(
            "[[window-rule]]\nfloating = true\nfloating-size = \"{bad}\"\nmatch = {{ class-equals = \"X\" }}\n"
        ));
        assert_eq!(cfg.rules[0].properties.float_size, None, "{bad} was kept");
        assert!(
            cfg.diagnostics.iter().any(|d| matches!(d, Diagnostic::ConfigIgnored { key } if key == "window-rule.floating-size")),
            "{bad} was not named"
        );
    }
    // A position may well be negative: a monitor left of the primary.
    let cfg = Config::parse("[[window-rule]]\nfloating-position = \"-1200,40\"\nmatch = { class-equals = \"X\" }\n");
    assert_eq!(cfg.rules[0].properties.float_pos, Some((-1200, 40)));
}

/// Audit 2026-11 (F-CFG-3): words are case-insensitive (Configuration-Introduction.md);
/// `shelf.button` compared exactly, so "Right" was refused while "right" worked.
#[test]
fn the_shelf_button_word_is_case_insensitive_like_every_other_word() {
    use niriwin::model::config::ShelfButton;
    for (word, want) in [("Right", ShelfButton::Right), ("CENTRE", ShelfButton::Centre), ("workspaces", ShelfButton::Workspaces)] {
        let cfg = Config::parse(&format!("[shelf]\nbutton = \"{word}\"\n"));
        assert_eq!(cfg.shelf.button, want, "{word}");
    }
}
