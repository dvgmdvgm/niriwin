//! **The settings table, in the model** (`configurator-port/01`).
//!
//! Every fact the configurator shows about a setting - its card, label, note, control
//! kind, bounds, choices, setter and validation - is one declaration in
//! `niriwin::model::settings`, so the Slint window that replaces the Direct2D one reads the
//! same table the old one did. Asserted here through the model's own public functions and
//! nothing else: no Win32, no widget, no pixel.

use std::collections::BTreeSet;

use niriwin::model::config::Config;
use niriwin::model::settings::{
    apply_preset, detect_preset, edit, entries, kind_of, preset_edits, save, saved_keys,
    value_of, Dirty, Kind, PresetAxis, PresetUndo, Row, Val, Value, CANCEL, CARDS, CHROME, COLOURS,
    COLUMNS, CONTENT_DRAG, CORNER_EFFECTS, DENSITY, FLOATING, FOCUS, FRAME, OPACITY, HOT_CORNERS, KEYBOARD, MOTION,
    MOTION_OVERVIEW, MOTION_STRIP, MOTION_SYSTEM, MOTION_WORKSPACES, MOUSE, NAMED_COLUMNS, NAMED_WORKSPACES, OVERVIEW,
    OVERVIEW_MOUSE, PALETTE, PROGRAM, SHELF, SHELL, STRIP, WORKSPACES,
};

const AXES: [PresetAxis; 3] = [PresetAxis::Palette, PresetAxis::Density, PresetAxis::Motion];

fn text(s: &str) -> Value {
    Value::Text(s.to_string())
}

/// One value of each key's own kind that the key must refuse - malformed for its kind, or
/// outside the range the key declares. Named per kind, not per key, except where a key
/// carries a range of its own.
fn refused(id: &str, kind: Kind) -> Vec<Value> {
    let mut out = match kind {
        Kind::Switch => vec![text("true"), Value::Chosen("on")],
        Kind::Pixels => vec![text("-1"), text("1.5"), text("wide"), Value::Flag(true)],
        Kind::Number => vec![text("fast"), Value::Flag(true)],
        Kind::Whole(_) => vec![text("-1"), text("1.5"), text("wide"), Value::Flag(true)],
        Kind::Colour => vec![text("#GGGGGG"), text("red-ish"), Value::Flag(true)],
        Kind::Choice(_) => vec![Value::Chosen("no-such-word"), Value::Flag(true)],
        Kind::Line => vec![text(""), text("7/8, 9/10"), Value::Flag(true)],
    };
    match id {
        "mouse.px-per-unit" => out.extend([text("0"), text("-2")]),
        "keyboard.mask-vk" => out.extend([text("256"), text("-1")]),
        "keyboard.keytip-alphabet" => out.extend([text("a"), text("ab;")]),
        "layout.floating-width" | "layout.floating-height" => out.push(text("0")),
        "content-drag.hold-ms" => out.extend([text("149"), text("2001")]),
        "shelf.clipboard-size" => out.extend([text("9"), text("101")]),
        // Free text: empty is a value (automatic), so only the wrong type is refused.
        "frame.weather-location" | "frame.avatar" => out = vec![Value::Flag(true), Value::Chosen("metric")],
        // Empty is a value here too: never by itself, no rule, no tile.
        "frame.night-light-hours" | "frame.quiet-hours" => out = vec![text("25:00-07:00"), text("dusk"), Value::Flag(true)],
        "frame.power-programs" | "frame.program-habits" | "frame.quick-tiles" => out = vec![Value::Flag(true)],
        // A list of names: empty is the empty list.
        "frame.tray-pinned" | "frame.tray-hidden" | "frame.tray-order" => out = vec![Value::Flag(true), Value::Chosen("metric")],
        "frame.opacity" => out.extend([text("1.5"), text("-0.1")]),
        "frame.workspaces" => out.extend([text("0"), text("11")]),
        "frame.step" => out.extend([text("0"), text("101")]),
        "frame.scale" => out.extend([text("0.4"), text("2.1")]),
        "animations.scale" => out.extend([text("-1"), text("4.1")]),
        "frame.scheme-source" => out.extend([text(""), text("#12345")]),
        _ if id.ends_with(".speed") => out.extend([text("0.1"), text("99")]),
        _ if id.ends_with(".bounce") => out.extend([text("-0.5"), text("2")]),
        _ => {}
    }
    out
}

/// A legal value that is not the shipped one - the same kind-driven vocabulary
/// `config_write.rs` uses, so no key is spelled out twice.
fn moved(id: &str, kind: Kind, now: &Val) -> Value {
    if id == "keyboard.keytip-alphabet" {
        return text("jkl");
    }
    match (kind, now) {
        (Kind::Switch, _) => Value::Flag(!matches!(now, Val::Flag(true))),
        // A scale narrower than one step either way (the frame's opacity) moves to its middle.
        (Kind::Pixels | Kind::Number | Kind::Whole(_), Val::Num(n))
            if {
                let (lo, hi) = niriwin::model::settings::slider_bounds(id);
                n + 1.0 > f64::from(hi) && n - 1.0 < f64::from(lo)
            } =>
        {
            let (lo, hi) = niriwin::model::settings::slider_bounds(id);
            text(&format!("{}", f64::from(lo + hi) / 2.0))
        }
        // A token that ships on its ceiling (the bar's opacity) steps down instead.
        (Kind::Whole(_), Val::Num(n)) if f64::from(niriwin::model::settings::slider_bounds(id).1) <= *n => {
            text(&format!("{}", n - 1.0))
        }
        (Kind::Pixels | Kind::Number | Kind::Whole(_), Val::Num(n)) => text(&format!("{}", n + 1.0)),
        (Kind::Colour, _) => text("#0A0B0C"),
        (Kind::Choice(options), _) => {
            Value::Chosen(options.iter().copied().find(|o| *now != Val::Word(o)).unwrap())
        }
        (Kind::Line, _) if id == "bar.widgets" => text("[ { kind = \"clock\", zone = \"left\" } ]"),
        (Kind::Line, _) if id.ends_with("-hours") => text("22:00-07:30"),
        (Kind::Line, _) if id == "frame.power-programs" => text("game.exe=performance"),
        (Kind::Line, _) if id == "frame.program-habits" => text("game.exe=focus+awake"),
        (Kind::Line, _) if id == "frame.quick-tiles" => text("dnd, wifi"),
        (Kind::Line, _) if id.starts_with("bar.") => text("#0A0B0C"),
        (Kind::Line, _) => text("1/2, full"),
        (_, other) => panic!("{id} holds {other:?}"),
    }
}

#[test]
fn every_table_key_refuses_a_malformed_or_out_of_range_value_and_leaves_the_config_alone() {
    let shipped = Config::default();
    for id in saved_keys() {
        let kind = kind_of(&id).unwrap();
        for bad in refused(&id, kind) {
            let mut cfg = shipped.clone();
            assert!(!edit(&mut cfg, &id, &bad), "{id} accepted {bad:?}");
            assert_eq!(cfg, shipped, "{id} refused {bad:?} but still changed the config");
        }
    }
}

#[test]
fn every_table_key_edits_and_its_surgical_save_keeps_the_rest_of_the_file() {
    // A hand-written file with a comment, a blank line and an unrelated key: a save of any
    // one table key changes that key's line and nothing the person wrote.
    let hand = "# mine\n\n[general]\nunrelated = \"kept\"\n";
    let shipped = Config::default();
    for id in saved_keys() {
        let kind = kind_of(&id).unwrap();
        // A one-word choice (the bar's only preset) is not a choice: nothing to move to.
        if matches!(kind, Kind::Choice(o) if o.len() == 1) { continue; }
        let was = value_of(&shipped, &id).unwrap();
        let mut cfg = shipped.clone();
        assert!(edit(&mut cfg, &id, &moved(&id, kind, &was)), "{id} refused a legal value");
        let now = value_of(&cfg, &id).unwrap();
        assert_ne!(now, was, "{id} did not move");

        let out = save(&cfg, hand).expect("the file is TOML");
        assert!(out.starts_with("# mine\n\n"), "{id} lost the comment:\n{out}");
        assert!(out.contains("unrelated = \"kept\""), "{id} lost an unrelated key:\n{out}");
        assert_eq!(value_of(&Config::parse(&out), &id), Some(now), "{id} did not survive:\n{out}");
    }
}

#[test]
fn a_walker_over_the_table_reaches_every_card_in_the_section_map_order() {
    let mut seen: Vec<&str> = Vec::new();
    for e in entries() {
        if seen.last() != Some(&e.card) {
            assert!(!seen.contains(&e.card), "{} is split in two", e.card);
            seen.push(e.card);
        }
    }
    assert_eq!(seen, CARDS.to_vec());
    // Appearance, Layout, Workspaces, Motion, Overview, Shelf, Input, Program - then the Bar
    // tab's three cards and the Shell tab's seven.
    assert_eq!(
        &CARDS[..26],
        &[
            PALETTE, COLOURS, FOCUS, OPACITY, CHROME, DENSITY, STRIP, COLUMNS, FLOATING, WORKSPACES, NAMED_WORKSPACES,
            NAMED_COLUMNS, MOTION, MOTION_STRIP, MOTION_WORKSPACES, MOTION_OVERVIEW, MOTION_SYSTEM, OVERVIEW,
            HOT_CORNERS, CORNER_EFFECTS, OVERVIEW_MOUSE, SHELF, MOUSE, KEYBOARD, CONTENT_DRAG, PROGRAM,
        ]
    );
    assert_eq!(&CARDS[26..29], &niriwin::model::settings::BAR_CARDS);
    assert_eq!(&CARDS[29..], &niriwin::model::settings::SHELL_CARDS);
}

/// Every key on the card the section map names, in the order it names them.
#[test]
fn each_key_sits_on_the_card_of_the_section_map_under_its_old_id() {
    let on = |card: &str| -> Vec<&str> { entries().iter().filter(|e| e.card == card).map(|e| e.id).collect() };
    let m = |movement: &str| -> Vec<String> {
        ["enabled", "speed", "bounce"].iter().map(|k| format!("animations.{movement}.{k}")).collect()
    };
    for (card, ids) in [
        (PALETTE, vec!["presets.palette"]),
        (
            COLOURS,
            vec![
                "appearance.background", "appearance.foreground", "appearance.accent", "appearance.muted",
                "appearance.alarm", "appearance.follow-wallpaper", "appearance.contrast",
            ],
        ),
        (FOCUS, vec!["appearance.ring", "appearance.floating-ring", "appearance.sticky-ring"]),
        (OPACITY, vec!["window.active-opacity", "window.inactive-opacity"]),
        (CHROME, vec!["appearance.tab-strip", "window.corners"]),
        (DENSITY, vec!["presets.density"]),
        (
            STRIP,
            vec![
                "layout.gap", "layout.margin-left", "layout.margin-right", "layout.margin-top",
                "layout.margin-bottom", "layout.center-focused-column",
            ],
        ),
        (COLUMNS, vec!["window.default-width", "window.width-cycle", "window.full-width-when-alone"]),
        (FLOATING, vec!["layout.floating-width", "layout.floating-height"]),
        (WORKSPACES, vec!["layout.stay-on-empty-workspace", "layout.open-on-pointer-monitor"]),
        (NAMED_WORKSPACES, vec!["workspace"]),
        (NAMED_COLUMNS, vec!["column"]),
        (MOTION, vec!["presets.motion"]),
        (OVERVIEW, vec!["layout.overview-zoom"]),
        (
            HOT_CORNERS,
            vec![
                "hot-corners.top-left", "hot-corners.top-right", "hot-corners.bottom-left",
                "hot-corners.bottom-right",
            ],
        ),
        (
            CORNER_EFFECTS,
            vec![
                "hot-corner-effects.ripple", "hot-corner-effects.glow", "hot-corner-effects.sweep",
                "hot-corner-effects.arc", "hot-corner-effects.sparks", "hot-corner-effects.wash",
            ],
        ),
        (
            OVERVIEW_MOUSE,
            vec!["layout.overview-left-drag", "layout.overview-shift-wheel", "layout.overview-load-hold"],
        ),
        (MOUSE, vec!["mouse.mod", "mouse.px-per-unit", "experimental.native-resize"]),
        (KEYBOARD, vec!["keyboard.keytip-alphabet", "keyboard.chord-sheet", "keyboard.mask-vk"]),
        (CONTENT_DRAG, vec!["content-drag.keyboard", "content-drag.guess", "content-drag.hold-ms"]),
        (SHELL, vec!["frame.skin", "frame.scale"]),
        (
            FRAME,
            vec!["frame.rounding", "frame.smoothing"],
        ),
    ] {
        assert_eq!(on(card), ids, "{card}");
    }
    for (card, movement) in [(MOTION_STRIP, "strip"), (MOTION_WORKSPACES, "workspace"), (MOTION_OVERVIEW, "overview")] {
        assert_eq!(on(card), m(movement), "{card}");
    }
    assert_eq!(on(MOTION_SYSTEM), ["animations.respect-system-animation-setting", "animations.scale"]);
    // No bar switch, no bar height, no frame thickness, bar width or second animation scale:
    // the top edge's state and each edge's thickness are `shell.<side>.state|thickness`.
    let all: Vec<&str> = entries().iter().map(|e| e.id).collect();
    for gone in ["bar.enabled", "bar.height", "frame.thickness", "frame.bar-width", "frame.anim-scale"] {
        assert!(!all.contains(&gone) && !saved_keys().iter().any(|k| k == gone), "{gone} is an old key");
    }
    let edge_keys = niriwin::model::shell_config::keys();
    for side in ["top", "left", "right", "bottom"] {
        for k in ["state", "thickness"] {
            assert!(edge_keys.contains(&format!("shell.{side}.{k}")), "shell.{side}.{k}");
        }
    }
    assert!(entries().iter().all(|e| e.id != "content-drag.overview"), "its row is retired");
    // Each id is on exactly one card.
    let mut ids: Vec<&str> = entries().iter().map(|e| e.id).collect();
    let all = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), all, "a key is drawn twice");
}

#[test]
fn the_rows_that_are_not_config_keys_are_declared_in_the_table_too() {
    let row = |id: &str| entries().iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} missing"));

    // Presets: one axis on each of three cards (Appearance, Layout, Motion).
    for (id, axis) in [
        ("presets.palette", PresetAxis::Palette),
        ("presets.density", PresetAxis::Density),
        ("presets.motion", PresetAxis::Motion),
    ] {
        assert_eq!(row(id).row, Row::Preset(axis));
    }
    // Named records: workspaces and columns.
    for id in ["workspace", "column"] {
        assert_eq!(row(id).row, Row::Records);
    }
    // Program: the homeless three and the icon-font line.
    assert_eq!(row("autostart").row, Row::Toggle);
    assert_eq!(row("general.open-log").row, Row::Button);
    assert_eq!(row("general.dump-refusals").row, Row::Button);
    assert_eq!(row("program.icon-font").row, Row::Label);
    for id in ["autostart", "general.open-log", "general.dump-refusals", "program.icon-font"] {
        assert_eq!(row(id).card, PROGRAM);
    }
    // Animations: every movement by every knob, as writable keys.
    for m in ["strip", "workspace", "overview"] {
        for k in ["enabled", "speed", "bounce"] {
            let id = format!("animations.{m}.{k}");
            assert!(matches!(row(&id).row, Row::Key(_)), "{id}");
            assert!(!row(&id).label.is_empty() && !row(&id).note.is_empty(), "{id}");
        }
    }
}

#[test]
fn the_writable_rows_of_the_table_are_exactly_the_saved_keys() {
    let keyed: BTreeSet<String> = entries()
        .iter()
        .filter_map(|e| match e.row {
            Row::Key(kind) => {
                assert_eq!(kind_of(e.id), Some(kind), "{}", e.id);
                Some(e.id.to_string())
            }
            // The bar's preset tiles and widget editor write a key of their own each.
            Row::BarPreset | Row::BarWidgets => Some(e.id.to_string()),
            _ => None,
        })
        .collect();
    let saved: BTreeSet<String> = saved_keys().into_iter().collect();
    assert_eq!(keyed, saved);
    for e in entries() {
        if matches!(e.row, Row::Key(_)) {
            assert!(!e.label.is_empty() && !e.note.is_empty(), "{} has no label or note", e.id);
        }
    }
}

// ----------------------------------------------------------------------- presets

#[test]
fn a_preset_travels_as_ordinary_edits_through_the_one_door() {
    for axis in AXES {
        for index in 0..4 {
            let mut target = Config::default();
            apply_preset(axis, index, &mut target);
            let Some(expected) = detect_preset(axis, &target) else { continue };
            // Start from somewhere else on the axis, then replay the preset's edits.
            let mut cfg = Config::default();
            apply_preset(axis, if index == 0 { 1 } else { 0 }, &mut cfg);
            for (id, value) in preset_edits(axis, &target) {
                assert!(edit(&mut cfg, id, &value), "{axis:?} {id} {value:?}");
            }
            assert_eq!(detect_preset(axis, &cfg), Some(expected), "{axis:?} #{index}");
        }
    }
}

#[test]
fn a_preset_press_arms_a_revert_for_its_own_axis_only() {
    let mut undo = PresetUndo::new();
    let before = Config::default();
    let mut cfg = before.clone();
    undo.press(PresetAxis::Palette, 1, &mut cfg);
    assert_eq!(detect_preset(PresetAxis::Palette, &cfg), Some(1));
    assert!(undo.available(PresetAxis::Palette));
    assert!(!undo.available(PresetAxis::Density));
    assert!(!undo.available(PresetAxis::Motion));

    assert!(undo.revert(PresetAxis::Palette, &mut cfg));
    assert_eq!(cfg, before);
    assert!(!undo.available(PresetAxis::Palette), "one level only");
    assert!(!undo.revert(PresetAxis::Palette, &mut cfg));
}

#[test]
fn pressing_the_axis_again_replaces_its_revert() {
    let mut undo = PresetUndo::new();
    let mut cfg = Config::default();
    undo.press(PresetAxis::Density, 0, &mut cfg);
    let after_first = cfg.clone();
    undo.press(PresetAxis::Density, 2, &mut cfg);
    assert!(undo.revert(PresetAxis::Density, &mut cfg));
    assert_eq!(cfg, after_first, "Revert goes back one press, not to the start");
}

#[test]
fn save_clears_every_axis_revert() {
    let mut undo = PresetUndo::new();
    let mut cfg = Config::default();
    for axis in AXES {
        undo.press(axis, 1, &mut cfg);
    }
    undo.clear();
    for axis in AXES {
        assert!(!undo.available(axis), "{axis:?}");
    }
}

// ----------------------------------------------------------------------- dirty tracking

#[test]
fn the_dirty_count_rises_on_edit_and_resets_on_save_and_on_cancel() {
    let mut dirty = Dirty::new();
    assert_eq!(dirty.count(), 0);
    assert_eq!(dirty.summary(), "All edits saved");

    dirty.note("layout.gap", &text("16"));
    assert_eq!(dirty.count(), 1);
    dirty.note("layout.gap", &text("18"));
    assert_eq!(dirty.count(), 1, "one key, touched twice, is one edit");
    dirty.note("layout.margin-left",&text("4"));
    assert_eq!(dirty.count(), 2);
    assert_eq!(dirty.summary(), "2 unsaved edits");

    // Navigation, a button press and autostart (applied to the Startup folder at once)
    // are not unsaved edits.
    dirty.note("bindings", &Value::Selected(3));
    dirty.note("general.open-log", &Value::Pressed);
    dirty.note("autostart", &Value::Flag(true));
    assert_eq!(dirty.count(), 2);

    // Save.
    dirty.clear();
    assert_eq!(dirty.count(), 0);

    // Cancel: the restore itself crosses as an edit, and is cleared with the rest.
    dirty.note("appearance.ring", &text("3"));
    dirty.note(CANCEL, &Value::Whole(Box::new(Config::default())));
    dirty.clear();
    assert_eq!(dirty.count(), 0);
    assert_eq!(dirty.summary(), "All edits saved");
}


// ------------------------------------------------------------ the width-cycle chips
//
// `configurator-port/04`: the chips of `window.width-cycle`. Full width is always the
// last rung (`config.rs`, `read_cycle`), so the "full" chip is pinned: it neither moves
// nor goes, and nothing moves past it. What the chips offer is exactly what the key keeps.

use niriwin::model::settings::{width_chips, width_cycle_edit, Chip, ChipOp};

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| s.to_string()).collect()
}

#[test]
fn a_chip_offers_only_the_moves_the_cycle_keeps() {
    let chips = width_chips(&words(&["1/3", "1/2", "full"]));
    assert_eq!(
        chips,
        vec![
            Chip { word: "1/3".into(), left: false, right: true, remove: true },
            Chip { word: "1/2".into(), left: true, right: false, remove: true },
            Chip { word: "full".into(), left: false, right: false, remove: false },
        ]
    );
}

#[test]
fn reorder_add_and_remove_each_spell_the_new_cycle() {
    let cycle = words(&["1/3", "1/2", "full"]);
    assert_eq!(width_cycle_edit(&cycle, ChipOp::MoveRight(0)), Some(text("1/2, 1/3, full")));
    assert_eq!(width_cycle_edit(&cycle, ChipOp::MoveLeft(1)), Some(text("1/2, 1/3, full")));
    assert_eq!(width_cycle_edit(&cycle, ChipOp::Remove(0)), Some(text("1/2, full")));
    // The first width the cycle is missing, in preset order, joins before full.
    assert_eq!(width_cycle_edit(&cycle, ChipOp::Add), Some(text("1/3, 1/2, 2/3, full")));
    assert_eq!(width_cycle_edit(&words(&["2/3", "full"]), ChipOp::Add), Some(text("2/3, 1/3, full")));
}

#[test]
fn a_move_the_chip_does_not_offer_says_nothing() {
    let cycle = words(&["1/3", "1/2", "full"]);
    assert_eq!(width_cycle_edit(&cycle, ChipOp::MoveLeft(0)), None, "first cannot go left");
    assert_eq!(width_cycle_edit(&cycle, ChipOp::MoveRight(1)), None, "nothing passes full");
    assert_eq!(width_cycle_edit(&cycle, ChipOp::MoveLeft(2)), None, "full stays last");
    assert_eq!(width_cycle_edit(&cycle, ChipOp::Remove(2)), None, "full never goes");
    assert_eq!(width_cycle_edit(&cycle, ChipOp::Remove(9)), None);
    assert_eq!(width_cycle_edit(&words(&["1/3", "1/2", "2/3", "full"]), ChipOp::Add), None);
}

#[test]
fn every_chip_edit_is_one_the_key_accepts_unchanged() {
    let cfg = Config::default();
    let cycle: Vec<String> = cfg.width_cycle.iter().map(|p| niriwin::model::settings::width_word(*p).to_string()).collect();
    for op in [ChipOp::MoveRight(0), ChipOp::Remove(0), ChipOp::Add] {
        let Some(value) = width_cycle_edit(&cycle, op) else { continue };
        let Value::Text(spelled) = &value else { panic!("a chip edit is text") };
        let mut c = cfg.clone();
        assert!(edit(&mut c, "window.width-cycle", &value), "{op:?} accepted");
        assert_eq!(
            value_of(&c, "window.width-cycle").unwrap().shown(),
            *spelled,
            "{op:?}: the key keeps exactly what the chips said"
        );
    }
}

// ------------------------------------------------ named records (configurator-port/06)
//
// The Named card's two record lists. A record row shows what `workspace_records` says and
// every press is one `workspace_edit` / `column_edit`: the whole list, replaced, through
// the one edit door. A name is any text at all - commas and Cyrillic included - because
// the list crosses the door as records, not as a spelled line.

mod records {
    use niriwin::model::config::{Config, NamedColumn, NamedWorkspace, Output};
    use niriwin::model::ids::MonitorId;
    use niriwin::model::settings::{column_edit, edit, workspace_edit, workspace_records, RecordOp, Value};

    fn ws(name: &str, output: Option<&str>, slot: Option<usize>) -> NamedWorkspace {
        NamedWorkspace { name: name.into(), output: output.map(str::to_string), slot }
    }

    fn col(name: &str, tabbed: bool) -> NamedColumn {
        NamedColumn { name: name.into(), tabbed }
    }

    fn monitors() -> Vec<Output> {
        vec![
            Output { name: r"\\.\DISPLAY1".into(), id: MonitorId(1), primary: true, key: None, label: None },
            Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: false, key: None, label: None },
        ]
    }

    fn workspaces(v: Option<Value>) -> Vec<NamedWorkspace> {
        match v {
            Some(Value::Workspaces(list)) => list,
            other => panic!("a workspace edit, got {other:?}"),
        }
    }

    fn columns(v: Option<Value>) -> Vec<NamedColumn> {
        match v {
            Some(Value::Columns(list)) => list,
            other => panic!("a column edit, got {other:?}"),
        }
    }

    #[test]
    fn a_record_row_shows_its_name_slot_and_monitor_with_the_primary_first() {
        let list = vec![ws("web", Some(r"\\.\DISPLAY2"), Some(2)), ws("chat", None, None)];
        let rows = workspace_records(&list, &monitors());
        assert_eq!(rows[0].name, "web");
        assert_eq!(rows[0].slot, Some(2));
        // The monitors connected now, the primary marked - the mark is the list's, not the file's.
        assert_eq!(rows[0].outputs, vec!["Primary monitor", r"\\.\DISPLAY1 (primary)", r"\\.\DISPLAY2"]);
        assert_eq!(
            workspaces(workspace_edit(&list, &monitors(), RecordOp::Output(0, 1)))[0].output.as_deref(),
            Some(r"\\.\DISPLAY1"),
            "choosing the marked primary stores its bare device name"
        );
        assert_eq!(rows[0].output, 2);
        assert!(!rows[0].unfamiliar);
        assert_eq!(rows[0].slots.len(), 10);
        assert_eq!(rows[0].slots[2], "3 \u{00B7} web", "a slot list names each slot's holder on the record's monitor");
        // No slot in the file: shown where it sits today, the primary's first free slot.
        assert_eq!(rows[1].slot, Some(0));
        assert_eq!(rows[1].output, 0, "no monitor named is the primary");
    }

    const KEY: &str = "SAM LC27G7xT H4ZNB02126";

    fn keyed() -> Vec<Output> {
        vec![
            Output { name: r"\\.\DISPLAY1".into(), id: MonitorId(1), primary: true, key: Some(KEY.into()), label: None },
            Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: false, key: None, label: None },
        ]
    }

    #[test]
    fn picking_a_keyed_monitor_writes_its_key_and_a_device_row_round_trips() {
        let list = vec![ws("web", None, Some(2))];
        assert_eq!(
            workspaces(workspace_edit(&list, &keyed(), RecordOp::Output(0, 1)))[0].output.as_deref(),
            Some(KEY),
            "the saved text names the key"
        );
        // A keyless monitor keeps its device name.
        assert_eq!(
            workspaces(workspace_edit(&list, &keyed(), RecordOp::Output(0, 2)))[0].output.as_deref(),
            Some(r"\\.\DISPLAY2")
        );
        // A `DISPLAYn` row nobody re-picked is shown as written, kept, and untouched by a rename.
        let old = vec![ws("web", Some(r"\\.\DISPLAY1"), Some(2))];
        // ... and it is no alarm, because that monitor is connected.
        let row = &workspace_records(&old, &keyed())[0];
        assert_eq!(row.outputs.last().unwrap(), r"\\.\DISPLAY1");
        assert!(!row.unfamiliar);
        assert_eq!(row.output, row.outputs.len() - 1);
        // The bare spelling and another case name it too.
        let bare = vec![ws("web", Some("display1"), Some(2))];
        assert!(!workspace_records(&bare, &keyed())[0].unfamiliar);
        let renamed = workspaces(workspace_edit(&old, &keyed(), RecordOp::Rename(0, "x".into())));
        assert_eq!(renamed[0].output.as_deref(), Some(r"\\.\DISPLAY1"));
        // A key of a monitor not connected is shown as the key itself.
        let away = vec![ws("web", Some("DEL U2720 ABC"), Some(2))];
        assert_eq!(workspace_records(&away, &keyed())[0].outputs.last().unwrap(), "DEL U2720 ABC (unfamiliar)");
    }

    #[test]
    fn a_stored_key_is_matched_case_insensitively_and_trimmed() {
        let list = vec![ws("web", Some(" sam lc27g7xt h4znb02126 "), Some(2))];
        let row = &workspace_records(&list, &keyed())[0];
        assert!(!row.unfamiliar);
        assert_eq!(row.output, 1, "the keyed monitor's own entry, not an appended copy");
        assert_eq!(row.outputs.len(), 3);
    }

    #[test]
    fn a_monitor_not_connected_now_is_kept_and_marked_never_replaced() {
        let list = vec![ws("away", Some(r"\\.\DISPLAY9"), Some(4))];
        let rows = workspace_records(&list, &monitors());
        assert_eq!(rows[0].outputs.last().map(String::as_str), Some(r"\\.\DISPLAY9 (unfamiliar)"));
        assert_eq!(rows[0].output, rows[0].outputs.len() - 1);
        assert!(rows[0].unfamiliar);

        // Renaming the record keeps the monitor it named, connected or not.
        let renamed = workspaces(workspace_edit(&list, &monitors(), RecordOp::Rename(0, "далеко".into())));
        assert_eq!(renamed, vec![ws("далеко", Some(r"\\.\DISPLAY9"), Some(4))]);
        // Re-picking the unfamiliar entry itself is no loss either.
        let k = rows[0].output;
        assert_eq!(workspace_edit(&list, &monitors(), RecordOp::Output(0, k)), None, "the value it already has says nothing");
    }

    #[test]
    fn each_workspace_press_is_the_whole_list_with_one_thing_changed() {
        let list = vec![ws("web", None, Some(0)), ws("chat", None, None)];
        let m = monitors();

        assert_eq!(
            workspaces(workspace_edit(&list, &m, RecordOp::Output(1, 2))),
            vec![ws("web", None, Some(0)), ws("chat", Some(r"\\.\DISPLAY2"), None)]
        );
        assert_eq!(
            workspaces(workspace_edit(&vec![ws("a", Some(r"\\.\DISPLAY2"), None)], &m, RecordOp::Output(0, 0))),
            vec![ws("a", None, None)],
            "option 0 is the primary, which the file spells by saying nothing"
        );
        assert_eq!(workspaces(workspace_edit(&list, &m, RecordOp::Slot(1, 7))), vec![ws("web", None, Some(0)), ws("chat", None, Some(7))]);
        assert_eq!(workspaces(workspace_edit(&list, &m, RecordOp::Remove(0))), vec![ws("chat", None, None)]);
        assert_eq!(
            workspaces(workspace_edit(&list, &m, RecordOp::Rename(0, "  mail, web  ".into()))),
            vec![ws("mail, web", None, Some(0)), ws("chat", None, None)],
            "trimmed, and a comma is just a character"
        );
    }

    #[test]
    fn add_names_a_new_workspace_on_the_primarys_first_free_slot() {
        let list = vec![ws("Workspace 1", None, Some(0)), ws("chat", None, None)];
        let added = workspaces(workspace_edit(&list, &monitors(), RecordOp::Add));
        assert_eq!(added.len(), 3);
        assert_eq!(added[2], ws("Workspace 2", None, Some(2)), "slot 1 and 2 are taken, the name is the next unused");
    }

    #[test]
    fn a_press_the_list_cannot_take_says_nothing() {
        let list = vec![ws("web", None, Some(0))];
        let m = monitors();
        for op in [
            RecordOp::Rename(0, "   ".into()),
            RecordOp::Rename(0, "web".into()),
            RecordOp::Remove(3),
            RecordOp::Slot(0, 10),
            RecordOp::Slot(0, 0),
            RecordOp::Output(0, 9),
            RecordOp::Tabbed(0, true),
        ] {
            assert_eq!(workspace_edit(&list, &m, op.clone()), None, "{op:?}");
        }
        assert_eq!(column_edit(&[col("a", false)], RecordOp::Slot(0, 1)), None);
        assert_eq!(column_edit(&[col("a", false)], RecordOp::Rename(0, "".into())), None);
    }

    #[test]
    fn each_column_press_is_the_whole_list_with_one_thing_changed() {
        let list = vec![col("work", false), col("notes", true)];
        assert_eq!(columns(column_edit(&list, RecordOp::Tabbed(0, true))), vec![col("work", true), col("notes", true)]);
        assert_eq!(columns(column_edit(&list, RecordOp::Rename(1, "заметки".into()))), vec![col("work", false), col("заметки", true)]);
        assert_eq!(columns(column_edit(&list, RecordOp::Remove(0))), vec![col("notes", true)]);
        assert_eq!(columns(column_edit(&list, RecordOp::Add)), vec![col("work", false), col("notes", true), col("Column 1", false)]);
    }

    #[test]
    fn the_edit_door_takes_record_lists_and_refuses_a_nameless_record() {
        let mut cfg = Config::default();
        assert!(edit(&mut cfg, "workspace", &Value::Workspaces(vec![ws("рабочий, 1", None, Some(0))])));
        assert_eq!(cfg.workspaces, vec![ws("рабочий, 1", None, Some(0))]);
        assert!(edit(&mut cfg, "column", &Value::Columns(vec![col("a", true)])));
        assert_eq!(cfg.columns, vec![col("a", true)]);

        assert!(!edit(&mut cfg, "workspace", &Value::Workspaces(vec![ws(" ", None, None)])));
        assert!(!edit(&mut cfg, "column", &Value::Columns(vec![col("", false)])));
        assert!(!edit(&mut cfg, "workspace", &Value::Columns(vec![col("a", false)])), "the wrong list for the key");
        assert_eq!(cfg.workspaces.len(), 1, "a refused list leaves the old one");
    }

    #[test]
    fn a_cyrillic_name_with_a_comma_round_trips_through_save() {
        let mut cfg = Config::default();
        assert!(edit(&mut cfg, "workspace", &Value::Workspaces(vec![ws("почта, чат", Some(r"\\.\DISPLAY2"), Some(3))])));
        assert!(edit(&mut cfg, "column", &Value::Columns(vec![col("заметки", true)])));
        let text = niriwin::model::settings::save(&cfg, "").expect("saves");
        let back = Config::parse(&text);
        assert_eq!(back.workspaces, cfg.workspaces, "{text}");
        assert_eq!(back.columns, cfg.columns, "{text}");
    }
}

// ---------------------------------------------------------------- swatches (ticket 07)

#[test]
fn a_role_offers_its_own_colour_from_each_palette_preset_once() {
    use niriwin::model::settings::{palette_presets, role_swatches};
    let accents: Vec<u32> = palette_presets().iter().map(|p| p.palette.accent).collect();
    let offered = role_swatches("appearance.accent");
    assert!(!offered.is_empty());
    assert!(offered.iter().all(|c| accents.contains(c)), "only the presets' accents");
    assert!(accents.iter().all(|c| offered.contains(c)), "every preset's accent");
    let unique: BTreeSet<u32> = offered.iter().copied().collect();
    assert_eq!(unique.len(), offered.len(), "no colour twice");
    assert_eq!(role_swatches("appearance.floating-ring"), offered, "the ring's swatches are the accents");
    assert_eq!(role_swatches("appearance.background")[0], palette_presets()[0].palette.background);
    assert!(role_swatches("layout.gap").is_empty(), "not a colour role");
}

/// **The Motion demo travels on the program's own spring** (story 31, spec-review c5): each
/// preset's path is the spring its speed and bounce tune, sampled once per demo frame from
/// the old slot (0) to the new one (1). Normal glides in, Fast arrives sooner, Springy
/// overshoots and settles, No motion jumps.
#[test]
fn the_motion_demo_travels_on_the_programs_own_spring() {
    use niriwin::model::settings::{motion_demo, motion_presets, DEMO_FRAME, DEMO_TRAVEL};
    use niriwin::model::spring::{tuning, Spring};

    let paths: Vec<Vec<f32>> = (0..motion_presets().len()).map(motion_demo).collect();
    assert_eq!(paths[0], vec![1.0], "No motion jumps");
    for (i, p) in paths.iter().enumerate().skip(1) {
        assert!(p.len() > 5, "{i}: a motion, not a jump");
        assert_eq!(*p.last().unwrap(), 1.0, "{i}: it ends on the new slot");
    }
    assert!(paths[1].iter().all(|x| *x <= 1.0), "Normal never overshoots");
    assert!(paths[2].len() < paths[1].len(), "Fast arrives sooner");
    assert!(paths[3].iter().any(|x| *x > 1.0), "Springy overshoots");

    // Frame for frame, the spring the strip moves on.
    let m = &motion_presets()[3];
    let mut s = Spring::<1>::new([0.0], [DEMO_TRAVEL], tuning(m.strip.speed as f32, m.strip.bounce as f32));
    for (n, at) in paths[3].iter().take(10).enumerate() {
        s.step(DEMO_FRAME);
        assert_eq!(*at, s.pos()[0] / DEMO_TRAVEL, "frame {n}");
    }
    assert!(motion_demo(99).is_empty(), "no such preset");
}

#[test]
fn the_shelf_card_holds_seven_rows_in_order_with_the_master_switch_first_and_a_note_each() {
    let ids: Vec<&str> = entries().iter().filter(|e| e.card == SHELF).map(|e| e.id).collect();
    assert_eq!(
        ids,
        [
            "content-drag.shelf",
            "shelf.button",
            "shelf.open-on-hold",
            "shelf.clipboard-history",
            "shelf.clipboard-size"
        ]
    );
    assert!(entries().iter().filter(|e| e.card == CONTENT_DRAG).all(|e| e.id != "content-drag.shelf"));
    assert!(entries().iter().filter(|e| e.card == SHELF).all(|e| !e.note.is_empty()));
    let note = entries().iter().find(|e| e.id == "shelf.clipboard-history").unwrap().note;
    assert!(note.contains("memory") && note.contains("private"), "{note}");
}

#[test]
fn saving_writes_shelf_only_when_one_of_its_keys_differs() {
    let shipped = save(&Config::default(), "").unwrap();
    assert!(!shipped.contains("[shelf]"), "{shipped}");
    let mut cfg = Config::default();
    assert!(edit(&mut cfg, "shelf.button", &Value::Chosen("centre")));
    let out = save(&cfg, "").unwrap();
    assert!(out.contains("[shelf]") && out.contains("button = \"centre\""), "{out}");
    assert_eq!(Config::parse(&out).shelf, cfg.shelf);
}
