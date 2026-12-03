//! **The launcher's data and search** (`.scratch/caelestia-shell/spec.md`, stories 57-69):
//! fzf-style ranking, action mode, the calculator.

use std::collections::HashMap;

use niriwin::model::launcher::{calc, format, items, positions, search, ActionId, App, Item};

fn app(name: &str) -> App {
    App { id: format!("id.{name}"), name: name.into(), detail: String::new() }
}

fn apps(names: &[&str]) -> Vec<App> {
    names.iter().map(|n| app(n)).collect()
}

fn names(list: &[App], idx: &[usize]) -> Vec<String> {
    idx.iter().map(|&i| list[i].name.clone()).collect()
}

fn none() -> HashMap<String, u32> {
    HashMap::new()
}

// ------------------------------------------------------------------ ranking

#[test]
fn a_prefix_beats_a_scattered_match() {
    let list = apps(&["Microsoft Edge Insider Rendering Engine", "Firefox", "Fax Reader"]);
    let got = search(&list, &none(), "fire", 7);
    assert_eq!(names(&list, &got)[0], "Firefox");
}

#[test]
fn a_word_start_beats_the_middle_of_a_word() {
    let list = apps(&["Notepad", "Paint"]);
    let got = search(&list, &none(), "pa", 7);
    assert_eq!(names(&list, &got), ["Paint", "Notepad"]);
}

#[test]
fn letters_out_of_order_do_not_match() {
    let list = apps(&["Firefox"]);
    assert!(search(&list, &none(), "xof", 7).is_empty());
}

#[test]
fn matching_ignores_case() {
    let list = apps(&["Visual Studio Code"]);
    assert_eq!(search(&list, &none(), "VSC", 7), [0]);
}

#[test]
fn words_in_any_order_each_match() {
    let list = apps(&["Visual Studio Code", "Visual Studio"]);
    assert_eq!(names(&list, &search(&list, &none(), "code vis", 7)), ["Visual Studio Code"]);
}

#[test]
fn launch_counts_break_score_ties() {
    let list = apps(&["Terminal Preview", "Terminal Canary"]);
    let mut counts = HashMap::new();
    counts.insert("id.Terminal Canary".to_string(), 3);
    let got = search(&list, &counts, "term", 7);
    assert_eq!(names(&list, &got), ["Terminal Canary", "Terminal Preview"]);
}

#[test]
fn the_shorter_name_wins_a_tie() {
    let list = apps(&["Calculator Plus", "Calculator"]);
    let got = search(&list, &none(), "calc", 7);
    assert_eq!(names(&list, &got), ["Calculator", "Calculator Plus"]);
}

#[test]
fn an_empty_query_lists_by_count_then_name() {
    let list = apps(&["bb", "C", "a", "dddd"]);
    let mut counts = HashMap::new();
    counts.insert("id.dddd".to_string(), 5);
    let got = search(&list, &counts, "  ", 7);
    assert_eq!(names(&list, &got), ["dddd", "a", "bb", "C"]);
}

#[test]
fn the_limit_holds() {
    let list = apps(&["a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "a9"]);
    assert_eq!(search(&list, &none(), "a", 7).len(), 7);
    assert_eq!(search(&list, &none(), "", 3).len(), 3);
}

#[test]
fn positions_mark_the_matched_letters() {
    assert_eq!(positions("Firefox", "fire"), [0, 1, 2, 3]);
    assert_eq!(positions("Visual Studio Code", "vsc"), [0, 7, 14]);
    assert!(positions("Firefox", "zz").is_empty());
}

// ------------------------------------------------------------------ action mode

fn actions(query: &str, dangerous: bool) -> Vec<ActionId> {
    items(&[], &none(), query, dangerous, 99)
        .into_iter()
        .map(|i| match i {
            Item::Action(a) => a,
            other => panic!("not an action: {other:?}"),
        })
        .collect()
}

#[test]
fn a_bare_prompt_lists_the_safe_actions() {
    use ActionId::*;
    assert_eq!(actions(">", false), [Calc, Lock, Sleep, Settings]);
}

#[test]
fn dangerous_actions_appear_only_when_enabled() {
    assert!(!actions(">", false).iter().any(|a| a.dangerous()));
    let all = actions(">", true);
    for a in [ActionId::Shutdown, ActionId::Reboot, ActionId::Logout] {
        assert!(all.contains(&a), "{a:?}");
    }
    assert!(actions(">shut", false).is_empty());
    assert_eq!(actions(">shut", true)[0], ActionId::Shutdown);
}

#[test]
fn actions_filter_fuzzily() {
    assert_eq!(actions(">lk", false)[0], ActionId::Lock);
    assert_eq!(actions(">calc", false), [ActionId::Calc]);
}

#[test]
fn actions_carry_icon_name_and_description() {
    let a = ActionId::Lock;
    assert_eq!((a.id(), a.icon(), a.name()), ("lock", "lock", "Lock"));
    assert_eq!(a.description(), "Lock the current session");
    assert_eq!(ActionId::Reboot.icon(), "cached");
}

#[test]
fn autocomplete_actions_rewrite_the_query() {
    assert_eq!(ActionId::Calc.rewrite().as_deref(), Some(">calc "));
    assert_eq!(ActionId::Lock.rewrite(), None);
}

#[test]
fn calc_gives_one_live_item() {
    assert_eq!(items(&[], &none(), ">calc 2+2", false, 7), [Item::Calc(Ok(4.0))]);
    assert!(matches!(items(&[], &none(), ">calc 2+", false, 7)[..], [Item::Calc(Err(_))]));
}

#[test]
fn a_plain_query_lists_apps() {
    let list = apps(&["Firefox", "Paint"]);
    assert_eq!(items(&list, &none(), "pai", false, 7), [Item::App(1)]);
}

// ------------------------------------------------------------------ calculator

fn ok(expr: &str, want: f64) {
    let got = calc(expr).unwrap_or_else(|e| panic!("{expr}: {e}"));
    assert!((got - want).abs() < 1e-9, "{expr} = {got}, want {want}");
}

#[test]
fn calc_numbers() {
    ok("42", 42.0);
    ok("1e3", 1000.0);
    ok("2.5E-1", 0.25);
    ok(".5", 0.5);
    assert!(calc("1_000").is_err());
}

#[test]
fn calc_precedence_and_associativity() {
    ok("2+3*4", 14.0);
    ok("(2+3)*4", 20.0);
    ok("10-4-3", 3.0);
    ok("2^3^2", 512.0);
    ok("-2^2", -4.0);
    ok("2*-3", -6.0);
    ok("8/2/2", 2.0);
}

#[test]
fn calc_percent() {
    ok("7 % 3", 1.0);
    ok("50%", 0.5);
    ok("200 * 15%", 30.0);
}

#[test]
fn calc_names_and_functions() {
    ok("pi", std::f64::consts::PI);
    ok("e", std::f64::consts::E);
    ok("sqrt(16)", 4.0);
    ok("abs(-3)", 3.0);
    ok("ln(e)", 1.0);
    ok("log(1000)", 3.0);
    ok("log2(8)", 3.0);
    ok("exp(0)", 1.0);
    ok("sin(0)+cos(0)+tan(0)", 1.0);
    ok("asin(1)", std::f64::consts::FRAC_PI_2);
    ok("acos(1)+atan(0)", 0.0);
    ok("floor(2.7)+ceil(2.1)+round(2.5)", 8.0);
    ok("min(3, 1, 2)", 1.0);
    ok("max(3, 1, 2)", 3.0);
}

#[test]
fn calc_implicit_multiplication() {
    ok("2pi", 2.0 * std::f64::consts::PI);
    ok("2(3)", 6.0);
    ok("(1+1)(2+2)", 8.0);
}

#[test]
fn calc_errors() {
    for bad in ["", "2+", "(1", "1)", "foo", "1/0", "sqrt(-1)", "min()", "2 $ 3"] {
        assert!(calc(bad).is_err(), "{bad:?} should fail");
    }
}

#[test]
fn format_trims_and_rounds() {
    assert_eq!(format(4.0), "4");
    assert_eq!(format(0.1 + 0.2), "0.3");
    assert_eq!(format(1.0 / 3.0), "0.3333333333");
    assert_eq!(format(1234567.0), "1234567");
    assert_eq!(format(-2.5), "-2.5");
    assert_eq!(format(1e20), "1e20");
    assert_eq!(format(-0.0), "0");
    assert_eq!(format(2.0f64.sqrt() * 1e-8), "1.414213562e-8");
}
