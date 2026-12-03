//! The diagnostic table, as law: eleven consumers, five of them escalating, and one
//! grep key at the head of every line - plus the two pure classifiers the escalation's
//! **surfaces** are built out of (ticket 39).
//!
//! Every half is a pure function - `Diagnostic::escalates` decides an audience,
//! `log::diagnostic_line` writes a sentence, `tray::announces` decides a shape and
//! `tray::tip` ranks the two lasting states - so they are called directly. Everything
//! else this ticket built is below the testable seam and is named in its `## Result`:
//! the Win32 balloon, the tooltip and the glyph's pixels. Rotation is deliberately
//! absent for the same kind of reason: it is a rename below the seam, and testing it
//! would mean owning a file on disk to prove `std::fs::rename` renames.

use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Diagnostic;
use niriwin::model::predicate::RefusalReason;
use niriwin::shell::{log, tray};

const WHO: &str = "0x1234 Notepad";

/// The whole table, in the order the doc comment on `Diagnostic` numbers it.
fn the_eleven_consumers() -> Vec<Diagnostic> {
    vec![
        Diagnostic::NoHardwareDevice,
        Diagnostic::Refused {
            id: WindowId(1),
            reason: RefusalReason::Elevated,
            identity: WHO.to_string(),
        },
        Diagnostic::Dormant { ours: false },
        Diagnostic::FloatingLayerSunken {
            monitor: MonitorId(1),
        },
        Diagnostic::StruckOut {
            id: WindowId(2),
            rect: Rect::new(0.0, 0.0, 640.0, 480.0),
        },
        Diagnostic::BatchFailed {
            generation: 7,
            id: Some(WindowId(3)),
        },
        Diagnostic::ConfigIgnored {
            key: "borders".to_string(),
        },
        Diagnostic::ConfigRetired {
            key: "border-width".to_string(),
            replacement: "focus-ring.width".to_string(),
        },
        Diagnostic::RuleDropped {
            key: "app-id".to_string(),
        },
        Diagnostic::RuleTargetMissing {
            target: "open-on-output \"DP-9\"".to_string(),
        },
        Diagnostic::RuleApplied {
            id: WindowId(4),
            matched: "class=Notepad".to_string(),
            applied: "floating".to_string(),
        },
    ]
}

#[test]
fn the_consumer_table_is_closed_at_eleven_of_which_exactly_five_escalate() {
    let table = the_eleven_consumers();
    assert_eq!(table.len(), 11, "the table is closed at eleven");

    // Deliberately without a wildcard arm: a twelfth consumer stops compiling right
    // here, which is the only thing "closed" can be worth in a language with enums.
    //
    // Rows 1 and 4 are the two the issue-10 table marked as escalating and this one
    // answers `false` for. Both already reach the person through a surface authored
    // elsewhere - the message box in `gpu::refuse_to_start` and the bar's own sunken
    // indicator - and neither inherits the escalation channel, so saying `true` would
    // announce one fact twice, in two places.
    let owed_the_person = |d: &Diagnostic| match d {
        Diagnostic::NoHardwareDevice => false,
        Diagnostic::Refused { .. } => false,
        Diagnostic::Dormant { .. } => true,
        Diagnostic::FloatingLayerSunken { .. } => false,
        Diagnostic::StruckOut { .. } => false,
        Diagnostic::BatchFailed { .. } => false,
        Diagnostic::ConfigIgnored { .. } => true,
        Diagnostic::ConfigRetired { .. } => true,
        Diagnostic::RuleDropped { .. } => true,
        Diagnostic::RuleTargetMissing { .. } => true,
        Diagnostic::RuleApplied { .. } => false,
    };

    for d in &table {
        assert_eq!(d.escalates(), owed_the_person(d), "{d:?}");
    }
    assert_eq!(table.iter().filter(|d| d.escalates()).count(), 5);
}

#[test]
fn every_diagnostic_line_opens_with_its_grep_key() {
    for d in the_eleven_consumers() {
        let line = log::diagnostic_line(&d, WHO);
        let key = line.split_whitespace().next().unwrap_or_default();
        assert!(
            !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c == ':' || c == '-'),
            "the first word is the key, lower case: {line:?}"
        );
    }
}

#[test]
fn the_three_lines_that_name_a_window_are_the_only_ones_given_an_identity() {
    for d in the_eleven_consumers() {
        let names_a_window = matches!(
            d,
            Diagnostic::Refused { .. } | Diagnostic::StruckOut { .. } | Diagnostic::RuleApplied { .. }
        );
        // A handle on its own is not an explanation, and an identity glued onto a line
        // that has no window in it is worse - it reads as if one were involved.
        assert_eq!(
            log::diagnostic_line(&d, WHO).contains(WHO),
            names_a_window,
            "{d:?}"
        );
    }
}

// ---------------------------------------------------------------------------------
// Ticket 39: the escalation's two shapes, and the rank of the two lasting states.
// ---------------------------------------------------------------------------------

#[test]
fn the_balloon_takes_every_escalation_but_the_one_that_lasts() {
    for d in the_eleven_consumers() {
        // A state holds for as long as it is true and is carried by a standing signal;
        // an event happened once and is announced once. Announcing dormancy would fire
        // again on every change of desktop, and a standing signal for a config key the
        // program read once at startup would be lit forever or never.
        let lasts = matches!(d, Diagnostic::Dormant { .. });
        assert_eq!(tray::announces(&d), d.escalates() && !lasts, "{d:?}");
    }
    // Four of the five: the misconfigurations, three caught reading the file and one at
    // the birth of a window. There is nothing to deduplicate per rule - one balloon per
    // session is stricter than any deduplication, and the list is in the log.
    let announced = the_eleven_consumers()
        .iter()
        .filter(|d| tray::announces(d))
        .count();
    assert_eq!(announced, 4);
}

#[test]
fn deafness_is_not_in_the_model_s_vocabulary_and_the_balloon_never_carries_it() {
    // The table is still eleven and `escalates` is still five: this ticket read the
    // predicate and widened nothing. Deafness is measured and shown entirely by the
    // shell, so there is no diagnostic here that could name it - which is exactly what
    // makes it unreachable from `announces`, without a rule saying so.
    let table = the_eleven_consumers();
    assert_eq!(table.len(), 11);
    assert_eq!(table.iter().filter(|d| d.escalates()).count(), 5);
    assert!(!table
        .iter()
        .any(|d| log::diagnostic_line(d, WHO).to_lowercase().contains("deaf")));
}

#[test]
fn dormancy_outranks_deafness_wherever_both_hold() {
    // While dormant no hotkey does anything regardless of who holds the foreground, so
    // naming the foreground would explain the wrong cause.
    assert_eq!(tray::tip(true, true), tray::tip(true, false));
    assert_ne!(tray::tip(false, true), tray::tip(false, false));
    assert_ne!(tray::tip(true, false), tray::tip(false, true));
}

#[test]
fn the_tip_explains_and_never_proposes_a_remedy() {
    let tips = [
        tray::tip(false, false),
        tray::tip(false, true),
        tray::tip(true, false),
    ];
    for t in tips {
        // The ceiling of `szTip`, so no state can silently lose its tail.
        assert!(!t.is_empty() && t.encode_utf16().count() < 128, "{t:?}");
        assert!(t.starts_with("NiriWin"), "{t:?}");
        // An administrator restart is never proposed on account of deafness: elevation
        // changes which windows the program may touch at all, and that is the person's
        // decision rather than a consequence of how often they were deaf.
        let lower = t.to_lowercase();
        assert!(!lower.contains("administrator") && !lower.contains("restart"), "{t:?}");
    }
    // Three distinct sentences: two states that look identical from outside would make
    // the tip worthless at the one moment it is read.
    assert_eq!(std::collections::HashSet::from(tips).len(), 3);
}

#[test]
fn no_two_consumers_say_the_same_sentence() {
    let mut lines: Vec<String> = the_eleven_consumers()
        .iter()
        .map(|d| log::diagnostic_line(d, WHO))
        .collect();
    lines.sort();
    lines.dedup();
    // Eleven distinct lines: an incident is read by matching a sentence to a cause, and
    // two causes wearing one sentence is a dead end in exactly that reading.
    assert_eq!(lines.len(), 11);
}
