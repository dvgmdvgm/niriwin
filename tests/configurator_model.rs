//! **The Rules, Bindings and contrast logic, below the Win32 line** (`configurator-port/02`).
//!
//! Every function here is a pure function of a `Config` (or a `Palette`) and the one piece
//! of state the window holds, [`RuleUndo`] - so it is asserted straight through the model,
//! the way `settings_table.rs` asserts the settings table. No widget, no sleep, no Win32.

use niriwin::model::config::{Config, Palette};
use niriwin::model::rule_editor::{RuleUndo, RULE_DELETE, RULE_UNDO};
use niriwin::model::rules::{Properties, Rule};
use niriwin::model::settings::{binding_lines, contrast_lines, edit, filtered_bindings, verb_of};

fn named(name: &str) -> Rule {
    Rule { criteria: Vec::new(), properties: Properties::default(), any_of: Vec::new(), exceptions: Vec::new(), parent_any_of: Vec::new(), origin: None, name: Some(name.to_string()) }
}

fn three_rules() -> Config {
    Config { rules: vec![named("a"), named("b"), named("c")], ..Config::default() }
}

// ------------------------------------------------------------------ one edit, several keys

/// A button may write two keys as one intent: one effect, so one snapshot and one undo step.
#[test]
fn an_edit_all_writes_every_key_in_one_effect() {
    use niriwin::model::configurator::{Intent, Session};
    use niriwin::model::settings::Value;
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let effect = session.apply(
        &mut cfg,
        &Intent::EditAll(vec![("shell.left.state", Value::Chosen("band")), ("shell.top.state", Value::Chosen("off"))]),
    );
    assert!(effect.changed && !cfg.shell_settings().edges[0].state.is_on());
    assert_eq!(session.snapshot(&cfg).dirty, 2, "both keys are counted, in the one effect");
}

// ------------------------------------------------------------------ rule delete / undo

/// Delete takes the rule out at once and stashes it; Undo puts it back at the index it
/// stood at - not at the end - and the edits both produce cross the one door and land the
/// same result on a second copy of the config (the pump's copy).
#[test]
fn a_deleted_rule_comes_back_in_place_through_undo() {
    let mut cfg = three_rules();
    let mut pump = cfg.clone();
    let mut undo = RuleUndo::new();

    let deleted = undo.delete(&mut cfg, 1).expect("rule 1 exists");
    assert_eq!(cfg.rules, vec![named("a"), named("c")]);
    assert_eq!(undo.stashed(), Some(&named("b")));
    assert!(edit(&mut pump, RULE_DELETE, &deleted));
    assert_eq!(pump.rules, cfg.rules);

    let (at, restored) = undo.undo(&mut cfg).expect("something was stashed");
    assert_eq!(at, 1);
    assert_eq!(cfg.rules, vec![named("a"), named("b"), named("c")]);
    assert_eq!(undo.stashed(), None, "one level: the stash is spent");
    assert!(edit(&mut pump, RULE_UNDO, &restored));
    assert_eq!(pump.rules, cfg.rules);
}

#[test]
fn deleting_a_rule_that_is_not_there_stashes_nothing() {
    let mut cfg = three_rules();
    let mut undo = RuleUndo::new();
    assert_eq!(undo.delete(&mut cfg, 3), None);
    assert_eq!(cfg.rules.len(), 3);
    assert_eq!(undo.stashed(), None);
}

/// One level: a second delete overwrites the first stash.
#[test]
fn a_second_delete_overwrites_the_first_stash() {
    let mut cfg = three_rules();
    let mut undo = RuleUndo::new();
    undo.delete(&mut cfg, 0);
    undo.delete(&mut cfg, 0);
    assert_eq!(undo.stashed(), Some(&named("b")));
    undo.undo(&mut cfg);
    assert_eq!(cfg.rules, vec![named("b"), named("c")]);
}

/// Save (and the next rule-shaped act) clears the stash: there is nothing to undo after it.
#[test]
fn save_clears_the_rule_undo() {
    let mut cfg = three_rules();
    let mut undo = RuleUndo::new();
    undo.delete(&mut cfg, 2);
    assert!(undo.clear(), "clear reports that it dropped a stash");
    assert_eq!(undo.stashed(), None);
    assert_eq!(undo.undo(&mut cfg), None);
    assert_eq!(cfg.rules, vec![named("a"), named("b")]);
    assert!(!undo.clear(), "nothing left to drop");
}

// ------------------------------------------------------------------- the bindings rail

/// The rail lists every action at every arity, each with its chord or `none`.
#[test]
fn the_bindings_rail_lists_every_action_and_arity_with_its_chord() {
    let lines = binding_lines(&Config::default());
    assert!(lines.iter().any(|l| l.starts_with("focus-workspace 1 = ")), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("focus-workspace 9 = ")), "{lines:?}");
    assert!(lines.iter().all(|l| l.contains(" = ") && !l.ends_with(" = ")), "{lines:?}");
}

/// The filter matches the action's name - never the chord beside it - case-insensitively.
#[test]
fn the_bindings_filter_matches_by_action_name() {
    let lines = binding_lines(&Config::default());
    let hits = filtered_bindings(&lines, "  WORKSPACE ");
    assert!(!hits.is_empty());
    for &i in &hits {
        assert!(verb_of(&lines[i]).contains("workspace"), "{}", lines[i]);
    }
    let misses: Vec<usize> = (0..lines.len()).filter(|i| !hits.contains(i)).collect();
    for i in misses {
        assert!(!verb_of(&lines[i]).contains("workspace"), "{}", lines[i]);
    }
    // A chord's own spelling is not an action name.
    assert_eq!(filtered_bindings(&lines, "="), Vec::<usize>::new());
    assert_eq!(filtered_bindings(&lines, "").len(), lines.len());
}

// -------------------------------------------------------------------- the contrast note

#[test]
fn the_contrast_note_appears_for_a_low_contrast_palette_and_goes_when_fixed() {
    let readable = Palette { background: 0x00_00_00, foreground: 0xFF_FF_FF, accent: 0x00_00_00, ..Palette::default() };
    assert_eq!(contrast_lines(&readable), Vec::<String>::new(), "white on black reads");

    let low = Palette { foreground: 0x20_20_20, ..readable }; // dark grey on black
    let lines = contrast_lines(&low);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("Foreground on background is "), "{lines:?}");
    assert!(lines[1].starts_with("Text on accent is "), "{lines:?}");

    // Only the accent pair short: one line, and it names that pair.
    let accent_only = Palette { accent: 0xE0_E0_E0, ..readable };
    assert_eq!(contrast_lines(&accent_only).len(), 1);
    assert!(contrast_lines(&accent_only)[0].starts_with("Text on accent is "));

    // Fixed: the note is gone - nothing was stored, it is recomputed from the palette.
    let fixed = Palette { foreground: 0xFF_FF_FF, ..low };
    assert_eq!(contrast_lines(&fixed), Vec::<String>::new(), "fixed: the note is gone");
}

// ------------------------------------------------------------------ open windows (review B4)

/// A window a person would call open: readable, visible, uncloaked - and not a shell surface
/// (the desktop) or a tool window (the taskbar, a floating palette).
#[test]
fn open_windows_leave_out_shell_surfaces_and_tool_windows() {
    use niriwin::model::attrs::{WindowAttrs, WS_EX_TOOLWINDOW};
    use niriwin::model::ids::WindowId;
    let ordinary = WindowAttrs { readable: true, visible: true, ..WindowAttrs::unreadable(WindowId(1)) };
    assert!(ordinary.is_open());
    assert!(!WindowAttrs { is_shell_window: true, ..ordinary.clone() }.is_open());
    assert!(!WindowAttrs { ex_style: WS_EX_TOOLWINDOW, ..ordinary.clone() }.is_open());
    assert!(!WindowAttrs { cloaked: true, ..ordinary }.is_open());
}

/// Audit 2026-11 (F-CFG-2): Cancel is "go back to the last saved state" (Settings-Window.md).
/// "Start with Windows" applies at once - it is a shortcut, not a key - and Cancel left it
/// as toggled. Cancel now asks the shell to put it back; Apply keeps it.
#[test]
fn cancel_puts_start_with_windows_back_and_apply_keeps_it() {
    use niriwin::model::configurator::{Act, Intent, Session};
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let on = session.apply(&mut cfg, &Intent::SetAutostart(true));
    assert_eq!(on.act, Some(Act::SetAutostart(true)));
    session.apply(&mut cfg, &Intent::SetAutostart(false));
    session.apply(&mut cfg, &Intent::SetAutostart(true));
    let cancel = session.apply(&mut cfg, &Intent::Cancel);
    assert_eq!(cancel.autostart, Some(false), "Cancel restores what it was before the session touched it");

    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::SetAutostart(true));
    session.apply(&mut cfg, &Intent::Apply);
    let cancel = session.apply(&mut cfg, &Intent::Cancel);
    assert_eq!(cancel.autostart, None, "after Apply there is nothing to put back");
}
