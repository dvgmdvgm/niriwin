//! **Naming any action**, and the default chord table the Win convention leaves behind.
//!
//! Three things live here, and all three are pure functions - no seam to drive, no
//! Win32, no sleeping, no private field:
//!
//! * the **dictionary** is the action list rather than the rows of the chord table, so
//!   a verb that ships with no default chord is still nameable;
//! * the **argument** of a verb that takes one lives in the binding key, counts from
//!   one, and is a small number so the action type stays `Copy`;
//! * the **default table** is the Win convention in full, row by row.

use niriwin::model::actions::{self, Action};
use niriwin::model::config::{self, Config};
use niriwin::model::input::{
    chord, vk_digit, Bindings, ALT, WIN, CTRL, SHIFT, VK_A, VK_C, VK_DOWN, VK_E, VK_END, VK_F, VK_H, VK_HOME,
    VK_LEFT, VK_M, VK_NEXT, VK_OEM_COMMA, VK_OEM_PERIOD, VK_P, VK_PRIOR, VK_Q, VK_R, VK_RIGHT,
    VK_T, VK_UP, VK_V, VK_W, VK_D, VK_X,
};

/// The verbs this version knows and gives no chord to. They are the whole reason
/// the dictionary stopped being the table's rows.
const UNBOUND: [Action; 24] = [
    // The shell-taskbar system verbs: the shell performs them, a chord is the user's to give.
    Action::VolumeUp,
    Action::VolumeDown,
    Action::ToggleMute,
    Action::BrightnessUp,
    Action::BrightnessDown,
    Action::ToggleNightLight,
    Action::MediaPlayPause,
    Action::MediaNext,
    Action::MediaPrevious,
    // The shell's skin; a chord is the user's to give.
    Action::NextSkin,
    // The Frame shell's utilities drawer opens on its corner; a chord is the user's to give.
    Action::ToggleUtilities,
    // The canvas zoom is bare `=` and `-` inside overview, and the wheel; a chord for
    // it is the user's to give.
    Action::OverviewZoomIn,
    Action::OverviewZoomOut,
    Action::ToggleLauncher,
    Action::SwitchFocusBetweenFloatingAndTiling,
    Action::ToggleFullWidth,
    Action::MoveWindowToMonitorLeft,
    Action::MoveWindowToMonitorRight,
    Action::FocusMonitorLeft,
    Action::FocusMonitorRight,
    Action::FocusWorkspacePrevious,
    Action::ExpandColumnToAvailableWidth,
    Action::FocusColumn(0),
    Action::FocusMonitor(0),
];

/// How the config spells one verb on the left of a binding line: the name, plus the
/// **1-based** index when the verb takes one.
fn binding_key(verb: Action) -> String {
    match verb.arity() {
        0 => verb.as_str().to_string(),
        _ => format!("\"{} 1\"", verb.as_str()),
    }
}

#[test]
fn the_dictionary_is_the_action_list_and_not_the_rows_of_the_chord_table() {
    let names: Vec<&str> = actions::vocabulary().map(|(n, _)| n).collect();
    assert_eq!(names.len(), 70, "every verb this version can perform");
    assert_eq!(
        actions::vocabulary().filter(|(_, a)| *a == 1).count(),
        5,
        "five of the forty-nine take an index"
    );

    let mut sorted = names.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), names.len(), "no name is claimed twice");
    for name in &names {
        assert!(
            name.chars().all(|c| c.is_ascii_lowercase() || c == '-'),
            "{name} is not kebab-case"
        );
    }

    // Nothing the table holds is outside the list: a verb that reached a default chord
    // without reaching the dictionary would be spellable and unnameable at once.
    //
    // Membership is by **name**, because an index-taking verb stands in the dictionary
    // as one entry and in the table as one row per index: the dictionary answers "may
    // the config write this word", never "which number is in it".
    let b = Bindings::new();
    for (_, action) in b.rows() {
        assert!(
            names.contains(&action.as_str()),
            "{action} has a row but no dictionary entry"
        );
    }

    // And the other direction is where the two lists differ, which is the point.
    for verb in UNBOUND {
        assert!(names.contains(&verb.as_str()), "{verb} is nameable");
        assert!(
            !b.rows().any(|(_, a)| a.as_str() == verb.as_str()),
            "{verb} ships with no chord"
        );
    }
}

#[test]
fn a_verb_with_no_default_chord_can_still_be_given_one() {
    let before = Bindings::new().len();
    for verb in UNBOUND {
        let mut b = Bindings::new();
        let cfg = Config::parse(&format!(
            "[bindings]\n{} = \"Ctrl+Alt+Shift+F24\"\n",
            binding_key(verb)
        ));
        assert!(cfg.apply_bindings(&mut b).is_empty(), "{verb} is a verb");
        assert_eq!(b.action(chord(CTRL | ALT | SHIFT, 0x87)), Some(verb));
        assert_eq!(b.len(), before + 1, "{verb} had no row to replace");
    }
}

#[test]
fn the_argument_lives_in_the_binding_key_and_counts_from_one() {
    // A verb that takes nothing is named on its own, spaces around it and all.
    assert_eq!(config::parse_action("exit"), Some(Action::Exit));
    assert_eq!(config::parse_action("  exit  "), Some(Action::Exit));

    // Everything else this version can be handed is the same answer: it cannot do what
    // that line asks. A nullary verb given an index, an index that is not a counting
    // number, an index too large to be one, and a verb this version has no word for.
    for key in [
        "exit 1",
        "exit 0",
        "exit two",
        "exit 300",
        "exit -1",
        "exit 1 2",
        // The index form, handed everything an index cannot be: nothing at all, zero,
        // a number too big to be one, and a word.
        "focus-workspace",
        "focus-workspace 0",
        "focus-workspace 300",
        "focus-workspace three",
        "fly-to-the-moon",
        "",
    ] {
        assert_eq!(config::parse_action(key), None, "{key:?}");
    }

    // And the form that works: the index is the number the user typed, one less.
    assert_eq!(
        config::parse_action("focus-workspace 3"),
        Some(Action::FocusWorkspace(2))
    );
    assert_eq!(
        config::parse_action("  move-window-to-workspace   1  "),
        Some(Action::MoveWindowToWorkspace(0))
    );

    // Arity is the dictionary's answer and not a second list kept beside it: a verb
    // resolves with exactly the argument it declares, and with no other.
    for (name, arity) in actions::vocabulary() {
        let bare = Action::from_name(name, None);
        let indexed = Action::from_name(name, Some(1));
        match arity {
            0 => assert!(bare.is_some() && indexed.is_none(), "{name} takes nothing"),
            _ => assert!(bare.is_none() && indexed.is_some(), "{name} takes an index"),
        }
    }
}

#[test]
fn the_default_table_is_the_alt_convention_in_full() {
    // The grammar, and the whole of what a user has to learn: `Win+X` addresses focus,
    // `Win+Shift+X` the same thing a column at a time, `Ctrl+Win+X` a window at a time.
    let want: [(u32, u32, &str); 41] = [
        // The Frame shell's drawers (ADR 0009).
        (WIN, VK_D, "toggle-dashboard"),
        (WIN, VK_X, "toggle-session"),
        (CTRL | WIN, VK_PRIOR, "move-window-up"),
        (CTRL | WIN, VK_NEXT, "move-window-down"),
        (WIN, VK_HOME, "focus-column-first"),
        (WIN, VK_END, "focus-column-last"),
        (WIN | SHIFT, VK_HOME, "move-column-to-first"),
        (WIN | SHIFT, VK_END, "move-column-to-last"),
        (WIN, VK_OEM_COMMA, "consume-or-expel-window-left"),
        (WIN | SHIFT, VK_OEM_COMMA, "expel-window-to-left"),
        (WIN, VK_C, "center-column"),
        (WIN | SHIFT, VK_R, "reset-column-width"),
        (WIN | SHIFT, VK_Q, "close-window"),
        (WIN, VK_M, "minimize-window"),
        (WIN, VK_LEFT, "focus-column-left"),
        (WIN, VK_RIGHT, "focus-column-right"),
        (WIN | SHIFT, VK_LEFT, "move-column-left"),
        (WIN | SHIFT, VK_RIGHT, "move-column-right"),
        (WIN, VK_PRIOR, "focus-window-up"),
        (WIN, VK_NEXT, "focus-window-down"),
        (WIN, VK_UP, "workspace-up"),
        (WIN, VK_DOWN, "workspace-down"),
        (WIN | SHIFT, VK_UP, "move-column-to-workspace-up"),
        (WIN | SHIFT, VK_DOWN, "move-column-to-workspace-down"),
        (WIN | SHIFT, VK_PRIOR, "move-window-to-workspace-up"),
        (WIN | SHIFT, VK_NEXT, "move-window-to-workspace-down"),
        (WIN | SHIFT, VK_M, "move-column-to-monitor-right"),
        (CTRL | WIN, VK_M, "move-column-to-monitor-left"),
        (WIN, VK_OEM_PERIOD, "consume-or-expel-window-right"),
        (WIN | SHIFT, VK_OEM_PERIOD, "expel-window-to-right"),
        (WIN, VK_W, "toggle-tabbed-mode"),
        (WIN, VK_F, "toggle-window-floating"),
        (WIN | SHIFT, VK_F, "toggle-floating-layer"),
        (CTRL | WIN, VK_F, "fullscreen-window"),
        // The two verbs of ticket 34, on the first row of the grammar: both address the
        // window under focus, and both leave the strip's geometry alone.
        (WIN, VK_P, "toggle-window-pinned"),
        (WIN, VK_V, "toggle-shelf-panel"),
        (WIN, VK_A, "toggle-overview"),
        (WIN, VK_H, "keytip-click"),
        (WIN, VK_T, "width-wider"),
        (WIN | SHIFT, VK_T, "width-narrower"),
        (WIN | SHIFT, VK_E, "exit"),
    ];
    let mut want: Vec<(u32, u32, &str)> = want.to_vec();
    want.sort_unstable();

    let b = Bindings::new();
    // The digit row is the same three grammars over an index instead of a direction, so
    // it is asserted as arithmetic rather than as thirty more literal rows.
    let mut got: Vec<(u32, u32, &str)> = b
        .rows()
        .filter(|(c, _)| !(0x30..=0x39).contains(&c.vk))
        .map(|(c, a)| (c.modifiers, c.vk, a.as_str()))
        .collect();
    got.sort_unstable();

    assert_eq!(got, want);
}

#[test]
fn the_digit_row_carries_the_three_index_verbs_and_counts_ten_of_each() {
    let b = Bindings::new();
    // `1` is the first workspace and `0` is the tenth: the digit the user presses is
    // 1-based and the index inside the action is not, which is the one conversion in
    // the program and it happens exactly here.
    for n in 1..=10u8 {
        let vk = vk_digit(n);
        assert_eq!(
            b.action(chord(WIN, vk)),
            Some(Action::FocusWorkspace(n - 1)),
            "Win+{n}"
        );
        assert_eq!(
            b.action(chord(WIN | SHIFT, vk)),
            Some(Action::MoveColumnToWorkspace(n - 1))
        );
        assert_eq!(
            b.action(chord(CTRL | WIN, vk)),
            Some(Action::MoveWindowToWorkspace(n - 1))
        );
    }
    assert_eq!(vk_digit(10), 0x30, "the tenth index is the zero key");
    // Forty-one named rows plus three grammars over ten digits.
    assert_eq!(b.len(), 71);
}
