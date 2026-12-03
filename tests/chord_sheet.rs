//! The chord sheet at the model's edge (`.scratch/hotkey-overlay/spec.md`, ticket 01): the
//! rows a held modifier set leads to, and the hold-for-400-ms machine. No Win32 - the hook,
//! the window and the drawing are live (`live-acceptance.md`).

use niriwin::model::chord_sheet::{sheet, Machine, Out, Silence, DELAY_MS};
use niriwin::model::config::Config;
use niriwin::model::input::{Bindings, ALT, CTRL, SHIFT, WIN};

fn rows(b: &Bindings, held: u32) -> Vec<(String, String)> {
    sheet(b, held)
        .map(|s| s.rows.into_iter().map(|r| (r.key, r.verb)).collect())
        .unwrap_or_default()
}

fn has(rows: &[(String, String)], key: &str, verb: &str) -> bool {
    rows.iter().any(|(k, v)| k == key && v == verb)
}

fn parsed(text: &str) -> Bindings {
    let mut b = Bindings::new();
    assert!(Config::parse(text).apply_bindings(&mut b).is_empty());
    b
}

#[test]
fn rows_are_the_exact_held_set_only() {
    let r = rows(&Bindings::new(), WIN);
    assert!(has(&r, "Left", "focus-column-left"));
    assert!(!has(&r, "Left", "move-column-left"), "Win+Shift+Left is not a Win row");
    assert!(rows(&Bindings::new(), WIN | SHIFT).iter().any(|(_, v)| v == "move-column-left"));
}

#[test]
fn the_top_line_spells_the_held_set() {
    assert_eq!(sheet(&Bindings::new(), WIN | SHIFT).unwrap().title, "Win+Shift");
    assert_eq!(sheet(&Bindings::new(), CTRL | WIN).unwrap().title, "Win+Ctrl");
}

#[test]
fn a_set_with_nothing_under_it_shows_nothing() {
    assert!(sheet(&Bindings::new(), SHIFT).is_none());
    assert!(sheet(&Bindings::new(), CTRL).is_none());
    assert!(sheet(&Bindings::new(), ALT).is_none(), "the Win scheme binds nothing on Alt");
    assert!(sheet(&Bindings::new(), 0).is_none());
}

#[test]
fn each_digit_group_is_one_row() {
    let b = Bindings::new();
    let alt = rows(&b, WIN);
    assert!(has(&alt, "1…0", "focus-workspace N"));
    assert_eq!(alt.iter().filter(|(k, _)| k.contains('…')).count(), 1);
    assert!(has(&rows(&b, WIN | SHIFT), "1…0", "move-column-to-workspace N"));
    assert!(has(&rows(&b, CTRL | WIN), "1…0", "move-window-to-workspace N"));
}

#[test]
fn rows_follow_the_action_list_with_digits_last() {
    let alt = rows(&Bindings::new(), WIN);
    let at = |verb: &str| alt.iter().position(|(_, v)| v == verb).unwrap();
    assert_eq!(at("focus-column-left"), 0);
    assert!(at("focus-column-left") < at("focus-column-right"));
    assert!(at("focus-column-right") < at("width-wider"));
    assert_eq!(at("focus-workspace N"), alt.len() - 1);
    assert_eq!(alt, rows(&Bindings::new(), WIN), "the same every time");
}

#[test]
fn rebinding_none_and_a_verb_with_no_default_come_out_right() {
    let b = parsed(
        "[bindings]\nfocus-column-left = \"Win+J\"\nfocus-column-right = \"none\"\ntoggle-full-width = \"Win+B\"\n",
    );
    let r = rows(&b, WIN);
    assert!(has(&r, "J", "focus-column-left"));
    assert!(!has(&r, "Left", "focus-column-left"));
    assert!(!r.iter().any(|(_, v)| v == "focus-column-right"));
    assert!(has(&r, "B", "toggle-full-width"));
}

// --------------------------------------------------------------------- the machine

#[test]
fn shown_after_400_ms_and_not_at_399() {
    let b = Bindings::new();
    let mut m = Machine::new();
    assert_eq!(m.held(&b, WIN, 1000), Out::Nothing);
    assert_eq!(m.deadline(), Some(1000 + DELAY_MS));
    assert_eq!(m.tick(&b, 1000 + 399), Out::Nothing);
    assert!(matches!(m.tick(&b, 1000 + 400), Out::Show(s) if s.title == "Win"));
    assert_eq!(m.deadline(), None);
}

#[test]
fn delay_is_four_hundred() {
    assert_eq!(DELAY_MS, 400);
}

#[test]
fn releasing_everything_hides_it_and_a_quick_tap_never_shows() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    m.tick(&b, 400);
    assert_eq!(m.held(&b, 0, 900), Out::Hide);
    assert_eq!(m.held(&b, 0, 901), Out::Nothing);

    m.held(&b, WIN, 2000);
    assert_eq!(m.held(&b, 0, 2100), Out::Nothing, "released while waiting: no flash");
    assert_eq!(m.tick(&b, 2500), Out::Nothing);
}

#[test]
fn a_set_with_no_rows_never_waits() {
    let b = Bindings::new();
    let mut m = Machine::new();
    assert_eq!(m.held(&b, SHIFT, 0), Out::Nothing);
    assert_eq!(m.deadline(), None);
    assert_eq!(m.tick(&b, 500), Out::Nothing);
}

#[test]
fn a_chord_pressed_while_waiting_cancels_it_until_full_release() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    m.pressed();
    assert_eq!(m.tick(&b, 400), Out::Nothing, "a quick chord does not flash");
    assert_eq!(m.held(&b, WIN, 450), Out::Nothing, "hidden stays hidden while held");
    m.held(&b, 0, 500);
    m.held(&b, WIN, 600);
    assert!(matches!(m.tick(&b, 1000), Out::Show(_)), "a fresh hold shows again");
}

#[test]
fn a_changed_set_while_showing_switches_rows_at_once() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    m.tick(&b, 400);
    assert!(matches!(m.held(&b, WIN | SHIFT, 410), Out::Show(s) if s.title == "Win+Shift"));
    assert!(matches!(m.held(&b, WIN, 420), Out::Show(s) if s.title == "Win"));
    assert_eq!(m.held(&b, SHIFT, 430), Out::Hide, "nothing under Shift alone");
}

// ------------------------------------------------------------ ticket 02: follows the hand

#[test]
fn shift_added_then_released_swaps_rows_both_ways() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    m.tick(&b, 400);
    assert!(matches!(m.held(&b, WIN | SHIFT, 500), Out::Show(s) if s.title == "Win+Shift"));
    assert!(matches!(m.held(&b, WIN, 600), Out::Show(s) if s.title == "Win"));
    assert_eq!(m.deadline(), None, "no new delay");
}

#[test]
fn a_key_press_hides_from_showing_and_it_stays_hidden_until_full_release() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    m.tick(&b, 400);
    assert_eq!(m.pressed(), Out::Hide);
    assert_eq!(m.held(&b, WIN | SHIFT, 500), Out::Nothing);
    assert_eq!(m.held(&b, WIN, 510), Out::Nothing);
    assert_eq!(m.tick(&b, 5000), Out::Nothing);
    assert_eq!(m.held(&b, 0, 6000), Out::Nothing, "full release: nothing left to hide");
    m.held(&b, WIN, 7000);
    assert!(matches!(m.tick(&b, 7400), Out::Show(_)), "back to Idle: a fresh hold shows");
}

#[test]
fn a_key_pressed_under_a_set_with_no_rows_still_blocks_the_next_set() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, SHIFT, 0); // nothing under Shift: Idle
    m.pressed(); // Shift+A
    m.held(&b, WIN | SHIFT, 100);
    assert_eq!(m.deadline(), None, "does not wait");
    assert_eq!(m.tick(&b, 1000), Out::Nothing);
}

#[test]
fn typing_with_nothing_held_does_not_block_the_next_hold() {
    let b = Bindings::new();
    let mut m = Machine::new();
    assert_eq!(m.pressed(), Out::Nothing);
    m.held(&b, WIN, 0);
    assert!(matches!(m.tick(&b, 400), Out::Show(_)));
}

// ------------------------------------------------------- ticket 03: no Start menu after it

const WIN_ALT: [u32; 5] = [0x5B, 0x5C, 0x12, 0xA4, 0xA5];

fn shown_machine(b: &Bindings) -> Machine {
    let mut m = Machine::new();
    m.held(b, WIN, 0);
    assert!(matches!(m.tick(b, 400), Out::Show(_)));
    m
}

#[test]
fn a_win_or_alt_release_is_masked_only_after_the_sheet_was_shown() {
    let b = Bindings::new();
    let m = shown_machine(&b);
    let mut tap = Machine::new();
    tap.held(&b, WIN, 0);
    for vk in WIN_ALT {
        assert!(m.masks_release(vk), "vk {vk:#x}");
        assert!(!tap.masks_release(vk), "a plain tap still opens Start");
    }
}

#[test]
fn other_releases_are_never_masked() {
    let m = shown_machine(&Bindings::new());
    for vk in [0x10, 0xA0, 0x11, 0xA2, 0x41, 0x25] {
        assert!(!m.masks_release(vk), "vk {vk:#x}");
    }
}

#[test]
fn a_silence_hide_still_owes_the_mask() {
    let b = Bindings::new();
    let mut m = shown_machine(&b);
    assert_eq!(m.silenced(facts(|s| s.overview = true)), Out::Hide);
    assert!(m.masks_release(0x12), "releasing after a silence-hide must not open the menu bar");
}

#[test]
fn a_hide_from_a_set_with_no_rows_still_owes_the_mask() {
    let b = Bindings::new();
    let mut m = shown_machine(&b);
    assert_eq!(m.held(&b, SHIFT, 500), Out::Hide);
    assert!(m.masks_release(0x12));
}

#[test]
fn a_press_or_a_full_release_clears_the_mask() {
    let b = Bindings::new();
    let mut m = shown_machine(&b);
    m.pressed();
    assert!(!m.masks_release(0x12));
    let mut m = shown_machine(&b);
    m.held(&b, 0, 900);
    assert!(!m.masks_release(0x12));
}

#[test]
fn a_press_in_the_step_of_an_expired_deadline_never_shows() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    m.pressed();
    assert_eq!(m.tick(&b, 500), Out::Nothing);
    assert!(!m.masks_release(0x12));
}

#[test]
fn a_release_with_the_deadline_expired_shows_nothing_and_owes_nothing() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.held(&b, WIN, 0);
    assert_eq!(m.held(&b, 0, 500), Out::Nothing);
    assert_eq!(m.tick(&b, 500), Out::Nothing);
    assert!(!m.masks_release(0x12));
}

// ------------------------------------------------------- ticket 04: silent where chords aren't ours

fn facts(f: impl Fn(&mut Silence)) -> Silence {
    let mut s = Silence::default();
    f(&mut s);
    s
}

fn each_fact() -> [(&'static str, Silence); 4] {
    [
        ("overview", facts(|s| s.overview = true)),
        ("keytips", facts(|s| s.keytips = true)),
        ("inhibits", facts(|s| s.inhibits = true)),
        ("ours", facts(|s| s.ours = true)),
    ]
}

#[test]
fn a_silencing_fact_keeps_idle_from_waiting() {
    let b = Bindings::new();
    for (name, s) in each_fact() {
        let mut m = Machine::new();
        assert_eq!(m.silenced(s), Out::Nothing);
        assert_eq!(m.held(&b, WIN, 0), Out::Nothing, "{name}");
        assert_eq!(m.deadline(), None, "{name}");
        assert_eq!(m.tick(&b, 1000), Out::Nothing, "{name}");
    }
}

#[test]
fn a_fact_arriving_while_waiting_cancels_the_wait() {
    let b = Bindings::new();
    for (name, s) in each_fact() {
        let mut m = Machine::new();
        m.held(&b, WIN, 0);
        assert_eq!(m.silenced(s), Out::Nothing, "{name}");
        assert_eq!(m.deadline(), None, "{name}");
        assert_eq!(m.tick(&b, 1000), Out::Nothing, "{name}");
    }
}

#[test]
fn a_fact_arriving_while_showing_hides_until_full_release() {
    let b = Bindings::new();
    for (name, s) in each_fact() {
        let mut m = Machine::new();
        m.held(&b, WIN, 0);
        m.tick(&b, 400);
        assert_eq!(m.silenced(s), Out::Hide, "{name}");
        assert_eq!(m.silenced(Silence::default()), Out::Nothing, "{name}: lifting alone shows nothing");
        assert_eq!(m.held(&b, WIN | SHIFT, 500), Out::Nothing, "{name}");
        assert_eq!(m.tick(&b, 5000), Out::Nothing, "{name}");
        m.held(&b, 0, 6000);
        m.held(&b, WIN, 7000);
        assert!(matches!(m.tick(&b, 7400), Out::Show(_)), "{name}: a fresh hold shows again");
    }
}

#[test]
fn silence_lifted_before_the_hold_began_lets_it_wait() {
    let b = Bindings::new();
    let mut m = Machine::new();
    m.silenced(facts(|s| s.overview = true));
    m.silenced(Silence::default());
    m.held(&b, WIN, 0);
    assert!(matches!(m.tick(&b, 400), Out::Show(_)));
}
