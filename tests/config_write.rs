//! **Saving**: the surgical write, and the retired key.
//!
//! Everything here is a **pure function driven directly**, which the spec names as its own
//! item rather than as a second seam: *the surgical config write - a document plus a key
//! path and a value in, a document out; comments, key order and formatting around the
//! edited value survive; a file that is not valid TOML is returned untouched*. Nothing
//! below reads a private field, sleeps, or touches a file - the I/O around these functions
//! is four lines in `config_io::save` and has nothing in it to hold down.
//!
//! Two properties are asserted over and over and they are the whole ticket:
//!
//! * **byte-identical around the edit.** Not "parses to the same thing" - the assertions
//!   are on whole strings, because a comment that survived semantically and died
//!   typographically is a comment the user lost.
//! * **no output from input that could not be read.** Every entry point answers `None` for
//!   text that is not TOML. That is not a courtesy; it is the only thing standing between
//!   a save and a config file the program never understood.
//!
//! The round trip - a `Config` saved and read back - is what holds the two key tables
//! together: `configurator::edit` says what a key path *means*, `configurator::save` says
//! how the file *spells* it, and they are written in two different files. A key that lost
//! its twin shows up here as a value that came back wrong.

use niriwin::model::config::{self, Config, DefaultWidth};
use niriwin::model::intents::Diagnostic;
use niriwin::model::width::WidthPreset;
use niriwin::model::settings::{self as configurator, edit, save, Kind, Val, Value};

// ------------------------------------------------------------------- the surgical write

/// The file a person actually writes: comments above, a comment beside, alignment nobody
/// asked the program to keep and everybody notices losing.
const HAND_WRITTEN: &str = "\
# my settings, do not regenerate
[layout]
gap    = 8      # tight
margin = 8

[appearance]
# the one colour I care about
accent = \"#E0A020\"
ring   = 4
";

#[test]
fn one_value_replaced_and_everything_around_it_byte_identical() {
    let out = config::write_key(HAND_WRITTEN, "layout.gap", "32").unwrap();
    assert_eq!(
        out,
        "\
# my settings, do not regenerate
[layout]
gap    = 32      # tight
margin = 8

[appearance]
# the one colour I care about
accent = \"#E0A020\"
ring   = 4
"
    );
}

#[test]
fn a_comment_above_the_edited_key_survives_with_the_key_order() {
    let out = config::write_key(HAND_WRITTEN, "appearance.accent", "\"#20A0E0\"").unwrap();
    assert!(out.contains("# the one colour I care about\naccent = \"#20A0E0\""));
    // Key order is the file's, not the program's: `accent` is still above `ring`, and
    // `[layout]` is still above `[appearance]`.
    assert!(out.find("[layout]") < out.find("[appearance]"));
    assert!(out.find("accent") < out.find("ring"));
    assert_eq!(out.lines().count(), HAND_WRITTEN.lines().count());
}

#[test]
fn writing_the_same_value_changes_not_one_byte() {
    let out = config::write_key(HAND_WRITTEN, "layout.gap", "8").unwrap();
    assert_eq!(out, HAND_WRITTEN);
}

#[test]
fn a_file_that_is_not_toml_is_not_rewritten_at_all() {
    let broken = "[layout\ngap = 8\n";
    assert_eq!(config::write_key(broken, "layout.gap", "32"), None);
    assert!(!config::parses(broken));
    // ...and the same refusal at the door a save comes through, which is where it
    // actually protects anything.
    assert_eq!(save(&Config::default(), broken), None);
}

#[test]
fn a_value_that_is_not_toml_is_refused_too() {
    // The one way a caller could hand the writer nonsense. It answers with the same
    // `None` an unreadable file gets, so a bad spelling loses the write and not the file.
    assert_eq!(config::write_key(HAND_WRITTEN, "layout.gap", "= ="), None);
    assert_eq!(config::write_key(HAND_WRITTEN, "layout.gap", ""), None);
}

#[test]
fn a_missing_section_is_created_and_a_missing_key_added() {
    let out = config::write_key(HAND_WRITTEN, "bar.height", "48").unwrap();
    assert!(out.starts_with(HAND_WRITTEN));
    assert!(out.contains("[bar]"));
    assert_eq!(config::Config::parse(&out).top_height(), 48.0);

    let inside = config::write_key(HAND_WRITTEN, "layout.something-new", "1").unwrap();
    assert!(inside.contains("something-new = 1"));
    // Added inside the section that already existed, not in a second `[layout]`.
    assert_eq!(inside.matches("[layout]").count(), 1);
}

#[test]
fn an_inline_table_is_descended_like_any_other_table() {
    // `[animations]` is the one section the file writes both ways, and the movement is
    // usually an inline table. A three-segment path has to walk into it.
    let text = "[animations]\nstrip = { speed = 1.0, bounce = 0.0, enabled = true }\n";
    let out = config::write_key(text, "animations.strip.bounce", "0.5").unwrap();
    assert_eq!(
        out,
        "[animations]\nstrip = { speed = 1.0, bounce = 0.5, enabled = true }\n"
    );
    assert_eq!(Config::parse(&out).animations.strip.bounce, 0.5);
}

#[test]
fn a_path_whose_parent_is_not_a_table_stops_the_write() {
    let text = "layout = 3\n";
    assert_eq!(config::write_key(text, "layout.gap", "8"), None);
}

#[test]
fn an_empty_path_names_nothing_a_file_can_hold() {
    assert_eq!(config::write_key(HAND_WRITTEN, "", "1"), None);
    assert_eq!(config::write_key(HAND_WRITTEN, "layout.", "1"), None);
    assert!(!config::holds_key(HAND_WRITTEN, ""));
}

#[test]
fn holds_key_answers_for_the_whole_path_and_not_the_last_word() {
    assert!(config::holds_key(HAND_WRITTEN, "layout.gap"));
    assert!(config::holds_key(HAND_WRITTEN, "layout"));
    assert!(!config::holds_key(HAND_WRITTEN, "bar.height"));
    assert!(!config::holds_key(HAND_WRITTEN, "appearance.gap"));
    assert!(!config::holds_key("[layout\n", "layout.gap"));
}

// -------------------------------------------------------------------------- one save

#[test]
fn a_save_of_untouched_defaults_writes_nothing_at_all() {
    // The whole of "never regenerates the file": the shipped value of every key is
    // already what the program does, so an empty file stays an empty file.
    assert_eq!(save(&Config::default(), "").as_deref(), Some(""));
}

#[test]
fn a_three_line_config_comes_back_three_lines_plus_what_changed() {
    let cfg = Config {
        gap: 32.0,
        ..Config::default()
    };
    let out = save(&cfg, HAND_WRITTEN).unwrap();
    assert!(out.starts_with("# my settings, do not regenerate\n[layout]\ngap    = 32"));
    // Not one key of the twenty-seven the schema holds was added: the rest are at their
    // defaults and the file did not name them.
    assert!(!out.contains("[bar]"));
    assert!(!out.contains("[mouse]"));
    assert!(!out.contains("px-per-unit"));
    assert_eq!(out.lines().count(), HAND_WRITTEN.lines().count());
}

#[test]
fn a_key_the_file_already_names_is_written_even_at_its_default() {
    // `ring = 4` is the shipped value. The user said it out loud, so the save keeps
    // saying it - and says it byte for byte, which is the only way to keep a comment.
    let out = save(&Config::default(), HAND_WRITTEN).unwrap();
    assert_eq!(out, HAND_WRITTEN);
}

/// One config with **every scalar key moved off its default**, which is what makes the
/// round trip below an assertion about the whole table rather than about six keys.
fn moved() -> Config {
    let mut cfg = Config {
        mask_vk: 0x07,
        mouse_mod: niriwin::model::input::CTRL,
        px_per_unit: 2.5,
        native_resize: true,
        default_width: DefaultWidth::Preset(WidthPreset::TwoThirds),
        width_cycle: vec![WidthPreset::Half, WidthPreset::Full],
        full_width_when_alone: true,
        chord_sheet: false,
        gap: 12.0,
        margin: config::Margin::all(20.0),
        ..Config::default()
    };
    cfg.palette.background = 0x01_02_03;
    cfg.palette.foreground = 0x04_05_06;
    cfg.palette.accent = 0x07_08_09;
    cfg.palette.muted = 0x0A_0B_0C;
    cfg.palette.alarm = 0x0D_0E_0F;
    cfg.follow_wallpaper = true;
    cfg.ring = 0.0;
    cfg.tab_strip = 30.0;
    cfg.shell_file.state[0] = Some(niriwin::model::shell_config::EdgeState::Off);
    cfg.shell_file.thickness[0] = Some(48.0);
    cfg.animations.scale = 2.0;
    cfg.animations.respect_system = false;
    cfg.animations.strip.speed = 2.0;
    cfg.animations.strip.bounce = 0.5;
    cfg.animations.strip.enabled = false;
    cfg.animations.workspace.speed = 0.5;
    cfg.animations.workspace.bounce = 1.0;
    cfg.animations.overview.enabled = false;
    cfg.binds = vec![
        ("focus-column-left".to_string(), config::parse_chord("Ctrl+J")),
        ("focus-workspace 3".to_string(), config::parse_chord("Alt+3")),
        ("workspace-down".to_string(), None),
    ];
    cfg
}

#[test]
fn every_key_the_file_can_hold_survives_a_save_and_a_read() {
    let cfg = moved();
    let out = save(&cfg, "").unwrap();
    let back = Config::parse(&out);

    // Not one spelling the writer produced was refused by the reader. This is the
    // assertion that the two tables speak one grammar: a value spelled here that the
    // file would not take shows up as a diagnostic and nowhere else.
    assert_eq!(back.diagnostics, Vec::new(), "in:\n{out}");

    assert_eq!(back.mask_vk, cfg.mask_vk);
    assert_eq!(back.mouse_mod, cfg.mouse_mod);
    assert_eq!(back.px_per_unit, cfg.px_per_unit);
    assert_eq!(back.native_resize, cfg.native_resize);
    assert_eq!(back.default_width, cfg.default_width);
    assert_eq!(back.width_cycle, cfg.width_cycle);
    assert_eq!(back.full_width_when_alone, cfg.full_width_when_alone);
    assert_eq!(back.chord_sheet, cfg.chord_sheet);
    assert_eq!(back.gap, cfg.gap);
    assert_eq!(back.margin, cfg.margin);
    assert_eq!(back.palette, cfg.palette);
    assert_eq!(back.ring, cfg.ring);
    assert_eq!(back.tab_strip, cfg.tab_strip);
    assert_eq!(back.shell_file, cfg.shell_file);
    assert_eq!(back.animations, cfg.animations);
    // Bindings included: the argument travels in the key, `none` is a binding and not
    // the absence of one, and a key that needs quoting gets quoted.
    assert!(out.contains("\"focus-workspace 3\" = \"Alt+3\""));
    assert_eq!(back.binds, cfg.binds);
}

#[test]
fn a_second_save_of_the_same_value_is_a_fixed_point() {
    let cfg = moved();
    let once = save(&cfg, HAND_WRITTEN).unwrap();
    assert_eq!(save(&cfg, &once).as_deref(), Some(&*once));
    // ...and the hand-written comments are still there after both of them.
    assert!(once.contains("# my settings, do not regenerate"));
    assert!(once.contains("# the one colour I care about"));
    assert!(once.contains("gap    = 12      # tight"));
}

#[test]
fn a_fraction_default_width_is_spelled_as_a_number() {
    let cfg = Config {
        default_width: DefaultWidth::Fraction(0.4),
        ..Config::default()
    };
    let out = save(&cfg, "").unwrap();
    assert_eq!(Config::parse(&out).default_width, DefaultWidth::Fraction(0.4));
}

#[test]
fn the_rules_section_is_still_not_written_here() {
    // `[[window-rule]]` is the one list-shaped section this writer never touches: a rule
    // carries no key a second read could match it by, and `look/33` gave it a file of its
    // own instead. A save leaves whatever `FILE` said about it exactly as it stands.
    let text = "[[window-rule]]\nfloating = true\nmatch = { class-equals = \"Pip\" }\n";
    let mut cfg = Config::parse(text);
    cfg.rules.clear();
    let out = save(&cfg, text).unwrap();
    assert_eq!(out, text);
}

// ------------------------------------------------- the two sections a name can address
//
// The two list-shaped sections that **are** written, because each entry carries a `name` -
// the identity `[[window-rule]]` has never had. Everything below is about that one
// difference: a save matches an entry the file already holds by its name, edits it in
// place, and leaves every byte the user wrote around it alone.

#[test]
fn a_named_column_made_in_the_configurator_survives_a_save_and_a_read() {
    // The bug this closes: the list was edited live, saved, and gone on the next start,
    // because nothing wrote it. This walks the whole door the user walks - the record
    // row's own text form, through `edit`, through `save`, back through the parser.
    let mut cfg = Config::default();
    assert!(edit(&mut cfg, "column", &Value::Text("work:tabbed, web".to_string())));

    let out = save(&cfg, "").expect("an empty file is TOML");
    let back = Config::parse(&out);
    assert_eq!(back.diagnostics, Vec::new(), "wrote:\n{out}");
    assert_eq!(back.columns, cfg.columns, "wrote:\n{out}");
    assert_eq!(back.columns.len(), 2, "wrote:\n{out}");
}

#[test]
fn a_named_workspace_survives_a_save_and_a_read_device_name_and_all() {
    // `open-on-output` is a device name - `\\.\DISPLAY1`, three of whose characters are
    // backslashes. Hand-rolled quotes spell that as `\D`, which is not an escape TOML has,
    // so the file stops parsing: the round trip through the real parser is the assertion.
    let mut cfg = Config::default();
    assert!(edit(
        &mut cfg,
        "workspace",
        &Value::Text(r"web@\\.\DISPLAY1, notes".to_string())
    ));

    let out = save(&cfg, "").expect("an empty file is TOML");
    let back = Config::parse(&out);
    assert_eq!(back.diagnostics, Vec::new(), "wrote:\n{out}");
    assert_eq!(back.workspaces, cfg.workspaces, "wrote:\n{out}");
    assert_eq!(back.workspaces[0].output.as_deref(), Some(r"\\.\DISPLAY1"));
}

#[test]
fn an_entry_the_save_keeps_keeps_the_comments_written_around_it() {
    // The surgical law, applied to an array of tables through the one thing an array of
    // tables here does have: a name. The entry the user kept is matched by it and edited
    // in place, so the comment above it, the comment beside it and the alignment all
    // stand - and so does every byte outside the section.
    let text = "\
# my settings
[layout]
gap = 8

[[column]]
# the one I actually use
name    = \"work\"    # side note
display = \"tabbed\"

[bar]
height = 28
";
    let mut cfg = Config::parse(text);
    // The user turns that column normal in the configurator, and touches nothing else.
    cfg.columns[0].tabbed = false;

    let out = save(&cfg, text).unwrap();
    assert!(out.contains("# the one I actually use"), "{out}");
    assert!(out.contains("name    = \"work\"    # side note"), "{out}");
    // The file named `display`, so the save goes on naming it: the line keeps its place
    // and only the word on it changes.
    assert!(out.contains("display = \"normal\""), "{out}");
    assert!(out.starts_with("# my settings\n[layout]\ngap = 8\n"), "{out}");
    assert!(!out.contains("height = 28") && out.trim_end().ends_with("[shell.top]\nthickness = 28"), "the old key moved to the edge: {out}");
    assert_eq!(Config::parse(&out).columns, cfg.columns);
}

#[test]
fn a_deleted_entry_goes_and_the_ones_around_it_stay_as_they_were() {
    let text = "\
[[column]]
name = \"work\"

[[column]]
# keep me
name = \"web\"

[[column]]
name = \"notes\"
";
    let mut cfg = Config::parse(text);
    cfg.columns.remove(0);

    let out = save(&cfg, text).unwrap();
    assert!(!out.contains("work"), "{out}");
    assert!(out.contains("# keep me"), "{out}");
    assert_eq!(Config::parse(&out).columns, cfg.columns, "{out}");
}

#[test]
fn a_section_the_file_never_named_is_not_grown_when_there_is_nothing_to_say() {
    // The other half of "never regenerates the file", said for the two sections that are
    // now written: an install that never opens these rows never grows either heading.
    let out = save(&Config::default(), HAND_WRITTEN).unwrap();
    assert_eq!(out, HAND_WRITTEN);
}

#[test]
fn clearing_every_entry_takes_the_section_with_it() {
    // Deleting the last row and saving empties the file rather than leaving a stale entry
    // standing - the same thing `look/33` had to say about the last window rule.
    let text = "[layout]\ngap = 8\n\n[[column]]\nname = \"work\"\n";
    let mut cfg = Config::parse(text);
    cfg.columns.clear();

    let out = save(&cfg, text).unwrap();
    assert!(!out.contains("[[column]]"), "{out}");
    assert!(out.contains("gap = 8"), "{out}");
    assert_eq!(Config::parse(&out).columns, Vec::new());
}

#[test]
fn a_section_whose_slot_is_not_an_array_of_tables_stops_the_write() {
    // The same refusal `write_key` gives a path whose parent is not a table: the file
    // parses, but it does not hold what this writer would have to replace, so nothing is
    // written at all rather than a heading being invented over the top of it.
    let mut cfg = Config::default();
    cfg.columns.push(config::NamedColumn { name: "work".to_string(), tabbed: false });
    assert_eq!(save(&cfg, "column = 3\n"), None);
}

#[test]
fn the_save_button_is_not_a_config_key_and_changes_no_value() {
    // Saving is a *separate act from applying*, and this is that separation asserted
    // from the other end: the button's row goes through the same `edit` every other row
    // does and answers "nothing changed", so no `Configured` event follows a save and
    // the live model is untouched by pressing it.
    let mut cfg = moved();
    let before = save(&cfg, "").unwrap();
    assert!(!edit(&mut cfg, "general.save", &Value::Pressed));
    assert_eq!(save(&cfg, "").as_deref(), Some(&*before));
}

// ------------------------------------------------------------------- the retired key

#[test]
fn an_unknown_key_is_unknown_and_not_retired() {
    // The risk the retired branch actually carries: that it starts answering for keys
    // that never had a meaning to lose. A key this version never knew says the only
    // thing it can say - "this means nothing here".
    let cfg = Config::parse("[layout]\ngap = 8\nwibble = 3\n");
    assert_eq!(
        cfg.diagnostics,
        vec![Diagnostic::ConfigIgnored {
            key: "layout.wibble".to_string()
        }]
    );
    assert_eq!(config::retired("layout.wibble"), None);
    // A key the schema reads is never retired either - that would be a key retired and
    // alive at once.
    for key in ["layout.gap", "appearance.accent", "bar.enabled", "mouse.mod"] {
        assert_eq!(config::retired(key), None, "{key}");
    }
}

#[test]
fn a_retired_key_names_its_replacement_and_is_its_own_diagnostic() {
    // **The table is empty**: v1 renamed nothing and re-meant nothing, which is exactly
    // what append-only promises. This test is therefore vacuous today and deliberately
    // data-driven, so that the day one line is added to `RETIRED` it is covered without
    // anybody remembering to come back here.
    for (key, replacement) in config::RETIRED {
        let section = key.split_once('.').map_or(*key, |(s, _)| s);
        let leaf = key.rsplit('.').next().unwrap();
        let cfg = Config::parse(&format!("[{section}]\n{leaf} = 1\n"));
        assert!(
            cfg.diagnostics.contains(&Diagnostic::ConfigRetired {
                key: key.to_string(),
                replacement: replacement.to_string(),
            }),
            "{key} did not report itself retired: {:?}",
            cfg.diagnostics
        );
        // The replacement has to be a key some reader answers to, or the diagnostic
        // sends the user somewhere the program does not go.
        assert_eq!(config::retired(replacement), None, "{replacement}");
    }
}

/// A retired **binding** is the case the two lines in `RETIRED` were actually added for:
/// the name is spelled with a real chord beside it, which is how it stands in the file
/// of anybody who wrote `consume-window = "Alt+Comma"` before the verb grew a hand. The
/// row is reported through the binding reader rather than the section reader, so it
/// needs its own line here.
#[test]
fn a_retired_binding_names_its_replacement_with_a_chord_beside_it() {
    let cfg = Config::parse("[bindings]\nconsume-window = \"Alt+Comma\"\n");
    let mut bindings = niriwin::model::input::Bindings::new();
    let out = cfg.apply_bindings(&mut bindings);
    assert_eq!(
        out,
        vec![Diagnostic::ConfigRetired {
            key: "bindings.consume-window".to_string(),
            replacement: "bindings.consume-window-from-right".to_string(),
        }]
    );
    // And the line bound nothing: the chord it named still does what the default table
    // says it does, which is the other half of "the user has to be told".
    assert_eq!(
        bindings.action(niriwin::model::input::chord(
            niriwin::model::input::WIN,
            niriwin::model::input::VK_OEM_COMMA
        )),
        Some(niriwin::model::actions::Action::ConsumeOrExpelWindowLeft)
    );
}

// ------------------------------------------------------------------------- the key table

/// A value for one key that is **not** its shipped value, in the only vocabulary the two
/// tables hand out: the widget kind. There is no per-key list here on purpose - a list of
/// twenty-seven keys in a test is the place a key would be spelled out one more time.
fn moved_off_default(id: &str, kind: Kind, now: &Val) -> Value {
    match kind {
        Kind::Switch => Value::Flag(!matches!(now, Val::Flag(true))),
        Kind::Pixels | Kind::Number | Kind::Whole(_) => match now {
            // A scale narrower than one step either way (the frame's opacity) moves to its middle.
            Val::Num(n)
                if n + 1.0 > f64::from(configurator::slider_bounds(id).1)
                    && n - 1.0 < f64::from(configurator::slider_bounds(id).0) =>
            {
                let (lo, hi) = configurator::slider_bounds(id);
                Value::Text(format!("{}", f64::from(lo + hi) / 2.0))
            }
            // One step up is inside every range the schema has: the ranges are wide and
            // no shipped value sits on a ceiling.
            // A token that ships on its ceiling (the bar's opacity) steps down instead.
            Val::Num(n) if f64::from(configurator::slider_bounds(id).1) <= *n => Value::Text(format!("{}", n - 1.0)),
            Val::Num(n) => Value::Text(format!("{}", n + 1.0)),
            other => panic!("{id} draws a number and holds {other:?}"),
        },
        // Not one of the palette's five shipped roles, so every colour key moves.
        Kind::Colour => Value::Text("#0A0B0C".to_string()),
        Kind::Choice(options) => Value::Chosen(
            options
                .iter()
                .copied()
                .find(|o| *now != Val::Word(o))
                .unwrap_or_else(|| panic!("{id} has one rung and cannot move")),
        ),
        // Two line-shaped keys: the KeyTip alphabet, and the width cycle, whose file
        // spelling is the only thing it takes. A third such key would fail the edit below
        // rather than pass quietly.
        Kind::Line if id == "keyboard.keytip-alphabet" => Value::Text("jkl".to_string()),
        // The bar's colour tokens take a colour or a palette word; its widget list, a list.
        Kind::Line if id.ends_with("-hours") => Value::Text("22:00-07:30".into()),
        Kind::Line if id == "frame.power-programs" => Value::Text("game.exe=performance".into()),
        Kind::Line if id == "frame.program-habits" => Value::Text("game.exe=focus+awake".into()),
        Kind::Line if id == "frame.quick-tiles" => Value::Text("dnd, wifi".into()),
        Kind::Line if id == "bar.widgets" => Value::Text("[ { kind = \"clock\", zone = \"left\" } ]".to_string()),
        Kind::Line if id.starts_with("bar.") => Value::Text("#0A0B0C".to_string()),
        Kind::Line => Value::Text("1/2, full".to_string()),
    }
}

#[test]
fn every_writable_key_is_drawn_edited_saved_and_read_back() {
    // **The failure the key table exists to close**: a key the configurator draws and
    // edits but the save list forgot is edited live and never reaches disk. Here it
    // cannot be written down - the page, the edit, the spelling and the save are four
    // projections of one declaration - and this walks all four for every key to say so
    // out loud. The twenty-six scalar keys are rows of the table; the nine animation knobs
    // are the movement-by-knob product, and both come out of one enumeration.
    let shipped = Config::default();
    let keys = configurator::saved_keys();
    // 58, the bar's preset, widget list and twenty-two style tokens (ADR 0008), and the
    // twenty-seven `[frame]` keys (the pill's count and the tray's mode are
    // settings of a widget now), the six hot-corner effects, and the two
    // `window.active-opacity` / `window.inactive-opacity` keys.
    assert_eq!(keys.len(), 116, "the writable schema");
    let mut seen: Vec<&str> = Vec::new();
    for id in &keys {
        assert!(!seen.contains(&&**id), "{id} is declared twice");
        seen.push(id);

        let kind = configurator::kind_of(id).unwrap_or_else(|| panic!("{id} draws as nothing"));
        // A one-word choice (the bar's only preset) is not a choice: nothing to move to.
        if matches!(kind, Kind::Choice(o) if o.len() == 1) { continue; }
        let was = configurator::value_of(&shipped, id).expect("a writable key has a value");
        let mut cfg = shipped.clone();
        assert!(
            edit(&mut cfg, id, &moved_off_default(id, kind, &was)),
            "{id} refused a value of its own kind"
        );
        let now = configurator::value_of(&cfg, id).expect("still a writable key");
        assert_ne!(now, was, "{id} did not move off its default");

        // Saved into an empty file, so nothing but this key can account for the line.
        let out = save(&cfg, "").expect("an empty file is TOML");
        let back = Config::parse(&out);
        assert_eq!(back.diagnostics, Vec::new(), "{id} wrote:
{out}");
        assert_eq!(
            configurator::value_of(&back, id),
            Some(now),
            "{id} was drawn and edited but did not survive the file:
{out}"
        );
    }
}

// ---------------------------------------- what a whole-file writer must not quietly do

#[test]
fn a_comment_at_the_end_of_the_file_stays_at_the_end_of_the_file() {
    // The text after the last key belongs to no table, and the encoder writes it last -
    // so a section appended by a save slides in above it, and a comment written under one
    // heading comes to sit under another. The shipped config ends in exactly this shape:
    // a `[window]` holding nothing but commented-out examples.
    let text = "\
[window]
# default-width = \"1/3\"     # the one I keep meaning to set
";
    let mut cfg = Config::parse(text);
    cfg.columns.push(config::NamedColumn { name: "work".to_string(), tabbed: true });

    let out = save(&cfg, text).unwrap();
    let comment = out.find("# default-width").expect("the comment survived");
    let heading = out.find("[[column]]").expect("the section was written");
    assert!(comment < heading, "the comment was pushed below the new heading:\n{out}");
    assert!(out.starts_with(text), "the file the user wrote is untouched:\n{out}");
    assert_eq!(Config::parse(&out).columns, cfg.columns);
}

#[test]
fn a_windows_file_keeps_its_line_endings() {
    // The document model normalises `\r\n` to `\n` as it writes, so a save used to hand
    // back a file whose every line had changed and whose diff said nothing about the one
    // value that moved. What the user wrote includes how their lines end.
    let text = "# tuned by hand\r\n[layout]\r\ngap    = 8\r\nmargin = 8\r\n";
    let cfg = Config {
        gap: 32.0,
        ..Config::default()
    };
    let out = save(&cfg, text).unwrap();
    assert_eq!(out.matches('\n').count(), out.matches("\r\n").count(), "{out:?}");
    assert_eq!(out, "# tuned by hand\r\n[layout]\r\ngap    = 32\r\nmargin = 8\r\n");
}

#[test]
fn a_windows_file_nothing_changed_in_is_not_rewritten_at_all() {
    // The consequence that matters downstream: `config_io::save` decides "nothing to
    // save" by comparing the text it read with the text it got back. While every line
    // ending changed, that comparison was never equal and every press wrote the file.
    let text = "[layout]\r\ngap = 8\r\n";
    assert_eq!(save(&Config::parse(text), text).as_deref(), Some(text));
}

#[test]
fn an_entry_this_version_could_not_read_is_kept_rather_than_deleted() {
    // A block with a typo where its name should be is not a declaration: the reader steps
    // over it, so it reaches no live value and no live value can ask for it back. Dropping
    // it would destroy a person's text on the strength of one mistyped key - the one thing
    // the whole writing contract exists to forbid.
    let text = "\
[[column]]
# I typed the key wrong, and this sentence is still mine
nmae = \"work\"

[[column]]
name = \"web\"
";
    let cfg = Config::parse(text);
    assert_eq!(cfg.columns.len(), 1, "the nameless block is no declaration");

    let out = save(&cfg, text).unwrap();
    assert!(out.contains("# I typed the key wrong, and this sentence is still mine"), "{out}");
    assert!(out.contains("nmae = \"work\""), "{out}");
    assert!(out.contains("name = \"web\""), "{out}");
}

#[test]
fn a_column_the_file_leaves_at_its_default_is_not_given_a_line_saying_so() {
    // `normal` is what a column with no declaration at all is born as, so writing it into
    // a file that never named the key would be regenerating the schema - and would leave
    // `config_io::save` unable to ever answer "nothing to save" for that file again.
    let text = "[[column]]\nname = \"work\"\n";
    let cfg = Config::parse(text);
    assert_eq!(save(&cfg, text).as_deref(), Some(text));
}

#[test]
fn clearing_the_monitor_takes_the_key_out_of_the_file() {
    // The other half of `Written::Absent`: a workspace the user cleared the monitor on has
    // to reach the file as a key that is not there, because absence is the only way the
    // file can say "the primary one".
    let text = "\
[[workspace]]
name = \"web\"
open-on-output = \"\\\\\\\\.\\\\DISPLAY1\"
";
    let mut cfg = Config::parse(text);
    assert_eq!(cfg.workspaces[0].output.as_deref(), Some(r"\\.\DISPLAY1"), "read back");
    cfg.workspaces[0].output = None;

    let out = save(&cfg, text).unwrap();
    assert!(!out.contains("open-on-output"), "{out}");
    assert!(out.contains("name = \"web\""), "{out}");
    assert_eq!(Config::parse(&out).workspaces, cfg.workspaces);
}

#[test]
fn a_heading_standing_between_two_entries_is_not_moved_by_a_save() {
    // The encoder orders the document by the position each table was *parsed* at, not by
    // this array - so rebuilding the array onto one shared position drags anything the
    // user wrote between two entries out to the far side of them. A rule standing between
    // two named workspaces is legal TOML that both readers accept, and it is a section
    // this writer promises never to touch at all.
    let text = "\
[[workspace]]
name = \"web\"

[[window-rule]]
floating = true
match = { class-equals = \"Pip\" }

[[workspace]]
name = \"notes\"
";
    let cfg = Config::parse(text);
    assert_eq!(cfg.workspaces.len(), 2);
    assert_eq!(cfg.rules.len(), 1);

    // Nothing was edited, so nothing at all may move.
    assert_eq!(save(&cfg, text).as_deref(), Some(text));
}

#[test]
fn an_entry_appended_to_such_a_section_lands_in_it_and_still_moves_nothing() {
    // The other half: a *new* entry carries no position of its own, so it has to be given
    // the last one the section used. Given none, it drifts to wherever the encoder last
    // was - which is above the heading standing in the middle.
    let text = "\
[[column]]
name = \"work\"

[bar]
height = 32
";
    let mut cfg = Config::parse(text);
    cfg.columns.push(config::NamedColumn { name: "web".to_string(), tabbed: false });

    let out = save(&cfg, text).unwrap();
    assert_eq!(out.matches("[[column]]").count(), 2, "{out}");
    // The new entry joins its own section, above the heading that followed it.
    assert!(!out.contains("[bar]"), "an emptied old section is gone: {out}");
    assert!(out.find("name = \"work\"") < out.find("name = \"web\""), "{out}");
    assert!(!out.contains("height"), "the preset's own height is not written, and the old key is gone: {out}");
    assert_eq!(Config::parse(&out).columns, cfg.columns, "{out}");
}

#[test]
fn one_stray_windows_line_does_not_convert_the_other_sixty() {
    // The endings are restored by majority, not by presence: a file that is LF throughout
    // but for one line is an LF file, and rewriting all of it to match the stray line is
    // the very whole-file rewrite this is here to prevent. The stray carriage return is
    // the one byte that cannot be kept - the document model eats it on the way through -
    // and losing one line ending is the smaller of the two losses on offer.
    let text = "[layout]\ngap = 8\r\nmargin = 8\n";
    let out = save(&Config::parse(text), text).unwrap();
    assert_eq!(out, "[layout]\ngap = 8\nmargin = 8\n", "{out:?}");
}

#[test]
fn the_shelf_section_is_written_only_when_one_of_its_keys_differs_from_the_default() {
    assert!(!save(&Config::default(), "").unwrap().contains("[shelf]"));
    let mut cfg = Config::default();
    cfg.shelf.clipboard_size += 1;
    let out = save(&cfg, "").unwrap();
    assert!(out.contains("[shelf]"), "{out}");
    assert_eq!(Config::parse(&out).shelf.clipboard_size, cfg.shelf.clipboard_size);
}
