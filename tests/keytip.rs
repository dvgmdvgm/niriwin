//! KeyTips at the model's edge (`.scratch/keytips/spec.md`, R1-R6 and R8's geometry): the
//! labels, the alphabet, the mode's state machine, the hook gate's verdict, the Q3 rectangle
//! filter and the badge anchor. No Win32 - the scan, the overlay and the click are live.

use niriwin::model::actions::{self, Action};
use niriwin::model::config::Config;
use niriwin::model::events::Chord;
use niriwin::model::geom::Rect;
use niriwin::model::input::{
    chord, Bindings, Gate, Verdict, ALT, WIN, CTRL, SHIFT, VK_BACK, VK_ESCAPE, VK_LEFT, VK_RETURN,
};
use niriwin::model::keytip::{
    self, alphabet, badge_at, earns_keytip, labels, Mode, Out, DEFAULT_ALPHABET,
};

fn abc() -> Vec<char> {
    vec!['a', 'b', 'c']
}

fn key(c: char) -> Chord {
    chord(0, c.to_ascii_uppercase() as u32)
}

fn shifted(c: char) -> Chord {
    chord(SHIFT, c.to_ascii_uppercase() as u32)
}

// ----------------------------------------------------------------------------- R1

#[test]
fn keytip_click_is_a_nullary_verb_bound_to_win_h() {
    assert_eq!(Action::from_name("keytip-click", None), Some(Action::KeytipClick));
    assert_eq!(Action::KeytipClick.arity(), 0);
    assert!(actions::vocabulary().any(|(n, _)| n == "keytip-click"));
    assert_eq!(Bindings::new().action(chord(WIN, 0x48)), Some(Action::KeytipClick));
}

#[test]
fn keytip_click_round_trips_through_the_bindings_table() {
    let cfg = Config::parse("[bindings]\nkeytip-click = \"Ctrl+Alt+K\"\n");
    let mut b = Bindings::new();
    assert!(cfg.apply_bindings(&mut b).is_empty());
    assert_eq!(b.action(chord(CTRL | ALT, 0x4B)), Some(Action::KeytipClick));
    assert_eq!(b.action(chord(WIN, 0x48)), None, "the default spelling moved");
}

// ----------------------------------------------------------------------------- R2

#[test]
fn labels_are_distinct_equal_length_and_as_short_as_the_count_allows() {
    assert!(labels(0, &abc()).is_empty());
    assert_eq!(labels(1, &abc()), ["a"]);
    assert_eq!(labels(3, &abc()), ["a", "b", "c"]);
    assert_eq!(labels(4, &abc()), ["aa", "ab", "ac", "ba"]);
    let nine = labels(9, &abc());
    assert_eq!(nine.len(), 9);
    assert!(nine.iter().all(|l| l.len() == 2));
    let ten = labels(10, &abc());
    assert!(ten.iter().all(|l| l.len() == 3));
    let mut unique = ten.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), 10);
}

// ----------------------------------------------------------------------------- R3

#[test]
fn the_default_alphabet_is_win_vinds_home_row_first() {
    assert_eq!(DEFAULT_ALPHABET, "asdghklqwertyuiopzxcvbnmfj");
    assert_eq!(Config::default().keytip_alphabet, DEFAULT_ALPHABET);
    assert_eq!(alphabet(DEFAULT_ALPHABET).map(|a| a.len()), Some(26));
}

#[test]
fn an_alphabet_needs_two_distinct_keys_each_a_letter_or_a_digit() {
    assert_eq!(alphabet("JkL"), Some(vec!['j', 'k', 'l']));
    assert_eq!(alphabet("aab"), Some(vec!['a', 'b']), "repeats collapse");
    assert_eq!(alphabet("a1"), Some(vec!['a', '1']));
    assert_eq!(alphabet("aaa"), None);
    assert_eq!(alphabet("a"), None);
    assert_eq!(alphabet(""), None);
    assert_eq!(alphabet("ab;"), None, "no layout-independent key for ';'");
    assert_eq!(alphabet("abф"), None);
}

#[test]
fn a_bad_alphabet_in_the_file_is_refused_and_the_default_kept() {
    let good = Config::parse("[keyboard]\nkeytip-alphabet = \"jkl\"\n");
    assert_eq!(good.keytip_alphabet, "jkl");
    let bad = Config::parse("[keyboard]\nkeytip-alphabet = \"j\"\n");
    assert_eq!(bad.keytip_alphabet, DEFAULT_ALPHABET);
    assert!(!bad.diagnostics.is_empty(), "the refusal is reported like any bad value");
}

// ----------------------------------------------------------------------------- R4

/// Three targets in reading order a, b, c - but handed over scrambled, so the labels have
/// to come from the rectangles and not from the order of the list.
fn showing() -> (Mode, u64) {
    let mut m = Mode::new(abc());
    let scan = m.start();
    let rects = [
        Rect::new(50.0, 100.0, 10.0, 10.0), // second row -> "c"
        Rect::new(90.0, 0.0, 10.0, 10.0),   // first row, right -> "b"
        Rect::new(10.0, 0.0, 10.0, 10.0),   // first row, left -> "a"
    ];
    assert_eq!(m.scanned(scan, &rects), Out::Redraw);
    (m, scan)
}

#[test]
fn labels_go_out_in_reading_order() {
    let (m, _) = showing();
    assert_eq!(m.labels(), ["c", "b", "a"]);
}

#[test]
fn a_whole_label_clicks_its_target_left_or_right_by_the_last_shift() {
    let (mut m, _) = showing();
    let k = m.key(key('b'));
    assert!(k.consumed);
    assert_eq!(k.out, Out::Click { target: 1, right: false });
    assert!(!m.active());

    let (mut m, _) = showing();
    assert_eq!(m.key(shifted('a')).out, Out::Click { target: 2, right: true });
}

#[test]
fn a_prefix_extends_only_toward_a_label_and_backspace_takes_one_back() {
    let mut m = Mode::new(abc());
    let scan = m.start();
    let rects: Vec<Rect> = (0..4).map(|i| Rect::new(i as f64 * 20.0, 0.0, 10.0, 10.0)).collect();
    m.scanned(scan, &rects); // aa ab ac ba
    assert_eq!(m.key(key('c')).out, Out::Nothing, "no label starts with c");
    assert_eq!(m.prefix(), "");
    let k = m.key(key('b'));
    assert!(k.consumed);
    assert_eq!(k.out, Out::Redraw);
    assert_eq!(m.prefix(), "b");
    assert_eq!(m.key(key('b')).out, Out::Nothing, "bb matches nothing");
    assert_eq!(m.key(chord(0, VK_BACK)).out, Out::Redraw);
    assert_eq!(m.prefix(), "");
    let k = m.key(chord(0, VK_BACK));
    assert!(k.consumed);
    assert_eq!(k.out, Out::Nothing, "backspace on an empty prefix does nothing");
    assert!(m.active());
    m.key(key('a'));
    assert_eq!(m.key(key('c')).out, Out::Click { target: 2, right: false });
}

#[test]
fn esc_ends_the_mode_and_is_consumed() {
    let (mut m, _) = showing();
    let k = m.key(chord(0, VK_ESCAPE));
    assert!(k.consumed);
    assert_eq!(k.out, Out::Ended);
    assert!(!m.active());
}

#[test]
fn any_other_key_ends_the_mode_and_passes_through() {
    for other in [
        chord(0, VK_RETURN),
        chord(WIN, VK_LEFT),
        chord(CTRL, 0x41),
        chord(ALT, 0x41),
        chord(0, 0x5A), // 'z' is not in this alphabet
        chord(SHIFT, VK_BACK),
    ] {
        let (mut m, _) = showing();
        let k = m.key(other);
        assert!(!k.consumed, "{other:?}");
        assert_eq!(k.out, Out::Ended, "{other:?}");
        assert!(!m.active());
    }
}

#[test]
fn an_interruption_ends_the_mode_from_any_state() {
    let (mut m, _) = showing();
    assert!(m.interrupt());
    assert!(!m.active());
    assert!(!m.interrupt(), "nothing to end twice");
    let mut m = Mode::new(abc());
    m.start();
    assert!(m.interrupt());
}

#[test]
fn while_scanning_letters_are_held_and_esc_still_leaves() {
    let mut m = Mode::new(abc());
    m.start();
    let k = m.key(key('a'));
    assert!(k.consumed);
    assert_eq!(k.out, Out::Nothing);
    assert!(m.active());
    assert_eq!(m.key(chord(0, VK_ESCAPE)).out, Out::Ended);
}

#[test]
fn a_stale_or_late_scan_is_dropped() {
    let mut m = Mode::new(abc());
    let old = m.start();
    m.interrupt();
    let new = m.start();
    assert_ne!(old, new);
    assert_eq!(m.scanned(old, &[Rect::new(0.0, 0.0, 5.0, 5.0)]), Out::Nothing);
    assert!(m.labels().is_empty());
    // The deadline retires the scan; its result, arriving after, is dropped.
    assert!(m.expire(new));
    assert!(!m.active());
    assert_eq!(m.scanned(new, &[Rect::new(0.0, 0.0, 5.0, 5.0)]), Out::Nothing);
    assert!(!m.expire(new), "an expiry for a finished scan does nothing");
}

#[test]
fn an_empty_scan_ends_the_mode_with_nothing_to_show() {
    let mut m = Mode::new(abc());
    let scan = m.start();
    assert_eq!(m.scanned(scan, &[]), Out::Empty);
    assert!(!m.active());
}

// ----------------------------------------------------------------------------- R5

#[test]
fn the_gate_takes_exactly_the_modes_keys_and_ends_the_mode_on_anything_else() {
    let b = Bindings::new();
    let gate = Gate {
        keytips: keytip::gate_keys(&abc()),
        ..Gate::default()
    };
    let taken = Verdict {
        swallow: true,
        queue: true,
        ..Verdict::default()
    };
    for c in [key('a'), shifted('c'), chord(0, VK_BACK), chord(0, VK_ESCAPE)] {
        assert_eq!(b.lookup(c, gate), taken, "{c:?}");
    }
    // Not the mode's: exactly the verdict it has without the mode, plus the word that
    // ends the mode - and never queued on that account, so a chord the rules hand to the
    // application (`inhibit-binds`) is not also run by us.
    for c in [chord(0, VK_RETURN), key('z'), chord(CTRL, 0x41), chord(WIN, VK_LEFT)] {
        let alone = b.lookup(c, Gate::default());
        assert_eq!(b.lookup(c, gate), Verdict { ends_keytips: true, ..alone }, "{c:?}");
    }
    let inhibited = Gate { inhibits: true, ..gate };
    assert_eq!(b.lookup(chord(WIN, VK_LEFT), inhibited), Verdict { ends_keytips: true, ..Verdict::default() });
    // With the mode down a bare letter is nobody's.
    assert_eq!(b.lookup(key('a'), Gate::default()), Verdict::default());
}

// -------------------------------------------------------------------- R6 and R8 geometry

#[test]
fn a_control_earns_a_keytip_only_when_non_empty_and_wholly_inside_its_window() {
    let win = Rect::new(-1000.0, 100.0, 800.0, 600.0);
    assert!(earns_keytip(Rect::new(-990.0, 110.0, 50.0, 20.0), win), "negative screen x is fine");
    assert!(earns_keytip(win, win), "touching every edge is still inside");
    assert!(!earns_keytip(Rect::new(-990.0, 110.0, 0.0, 20.0), win));
    assert!(!earns_keytip(Rect::new(-990.0, 110.0, 50.0, 0.0), win));
    assert!(!earns_keytip(Rect::new(-240.0, 110.0, 50.0, 20.0), win), "spills past the right edge");
    assert!(!earns_keytip(Rect::new(-990.0, 90.0, 50.0, 20.0), win), "spills over the top");
}

#[test]
fn a_badge_sits_on_the_top_left_corner_and_stays_on_its_monitor() {
    let mon = Rect::new(0.0, 0.0, 1920.0, 1080.0);
    assert_eq!(badge_at(Rect::new(100.0, 200.0, 80.0, 30.0), (24.0, 18.0), mon), (100.0, 200.0));
    assert_eq!(badge_at(Rect::new(1910.0, 1075.0, 8.0, 4.0), (24.0, 18.0), mon), (1896.0, 1062.0));
    assert_eq!(badge_at(Rect::new(-30.0, -5.0, 80.0, 30.0), (24.0, 18.0), mon), (0.0, 0.0));
}
