//! `hold-focus`: a rule that keeps the foreground on the window it catches until the
//! person moves it themselves. Two halves: the file and the editor carry the flag like
//! every other predicate property, and one pure verdict decides whether a foreground
//! change away from a held window is taken back.

use niriwin::model::config::Config;
use niriwin::model::predicate::{takes_focus_back, HOLD_GRACE_MS};
use niriwin::model::rule_editor::{effects_set, rules_toml, RuleEffect};
use niriwin::model::rules::{evaluate, Properties, Rule};
use niriwin::model::attrs::Identity;
use niriwin::model::settings::{edit, Value};

const HELD: &str = r#"
    [[window-rule]]
    hold-focus = true
    match = { exe-ends-with = "game.exe" }
    "#;

fn game() -> Identity {
    Identity {
        class: Some("UnrealWindow".to_string()),
        exe: Some(r"C:\Games\game.exe".to_string()),
        title: Some("Level 1".to_string()),
    }
}

#[test]
fn the_file_reads_it_and_the_rules_hand_it_to_the_window_they_catch() {
    let cfg = Config::parse(HELD);
    assert!(cfg.rules[0].properties.hold_focus);
    assert_eq!(cfg.rules[0].properties.predicates(), vec!["hold-focus"]);
    let out = evaluate(&game(), &cfg.rules);
    assert!(out.hold_focus);
    assert_eq!(out.diagnostic().unwrap().1, "hold-focus");
}

#[test]
fn a_title_rule_may_hold_focus_latched_per_window() {
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        hold-focus = true
        match = { title-contains = "Level" }
        "#,
    );
    assert!(cfg.rules[0].properties.hold_focus, "kept; latched per window at birth");
}

#[test]
fn the_editor_sets_it_writes_it_and_reads_it_back() {
    let mut cfg = Config::parse("");
    cfg.rules.push(Rule { criteria: Vec::new(), properties: Properties::default(), any_of: Vec::new(), exceptions: Vec::new(), parent_any_of: Vec::new(), origin: None, name: None });
    assert!(RuleEffect::ALL.contains(&RuleEffect::HoldFocus));
    let on = Value::Ruled { index: 0, inner: Box::new(Value::Flag(true)) };
    assert!(edit(&mut cfg, "rule.hold-focus", &on));
    let text = rules_toml(&cfg);
    assert!(text.contains("hold-focus = true"), "{text}");
    let back = Config::parse(&text);
    assert!(back.rules[0].properties.hold_focus);
    assert_eq!(effects_set(&back.rules[0].properties), vec![RuleEffect::HoldFocus]);
}

#[test]
fn a_foreground_taken_by_nobody_the_person_asked_for_is_taken_back() {
    // A background program raised itself: no switch by the person at all.
    assert!(takes_focus_back(true, false, None));
    // The person switched long ago - that is not what moved the foreground now.
    assert!(takes_focus_back(true, false, Some(HOLD_GRACE_MS + 1)));
}

#[test]
fn the_person_and_the_program_itself_may_always_move_it() {
    // Alt+Tab, Win, a click outside it, a NiriWin chord - just now.
    assert!(!takes_focus_back(true, false, Some(0)));
    assert!(!takes_focus_back(true, false, Some(HOLD_GRACE_MS)));
    // The game's own second window - its launcher, its settings - is still the game.
    assert!(!takes_focus_back(true, true, None));
    // The held window is gone, hidden or minimized: there is nothing to hold.
    assert!(!takes_focus_back(false, false, None));
}
