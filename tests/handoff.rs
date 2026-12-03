//! The persistent strip, as text (ticket 35).
//!
//! The file is a pure function of the model - text in, data out - so it is tested
//! directly and not through the seam. Two different questions are asked of it, and
//! conflating them is the mistake this file exists to catch:
//!
//! * **The format is believed whole.** Either the file is understood entirely, or
//!   nothing of it is believed and adoption runs fresh from the desktop. Every case of
//!   that kind below asserts the same shape of answer - `None`, not "some of it".
//! * **Reality is checked line by line**, and *not here*. A seat naming a monitor
//!   nobody has, or a program that is not the one that owns the handle today, parses
//!   perfectly well and the file still stands; the drop happens in the model, at the
//!   moment the seat would have been consumed.
//!
//! The uptime header is the honesty boundary and is tested as what it is: an ordinary
//! comparison of two numbers, with the layout surviving the manager's death and never a
//! reboot.

use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::layout::Seat;
use niriwin::model::width::{AssignedWidth, WidthPreset};
use niriwin::shell::lifecycle::{format_handoff, parse_handoff, Handoff};

/// The machine has been up for an hour. Every file below was written before now.
const NOW: u64 = 3_600_000;
const WRITTEN_AT: u64 = 1_800_000;

fn sample() -> Handoff {
    Handoff {
        keys: Vec::new(),
        seats: vec![
            Seat {
                window: WindowId(0x1234),
                monitor: MonitorId(7),
                workspace: 0,
                column: 0,
                entry_x: 0.0,
                width: Some(AssignedWidth::Preset(WidthPreset::OneThird)),
                exe: Some(r"C:\Windows\System32\notepad.exe".to_string()),
                fullscreen: false,
            },
            // The second window of the *same* column - the fact today's file would lose.
            Seat {
                window: WindowId(0x9abc),
                monitor: MonitorId(7),
                workspace: 0,
                column: 0,
                entry_x: 0.0,
                width: Some(AssignedWidth::Preset(WidthPreset::OneThird)),
                exe: None,
                fullscreen: false,
            },
            Seat {
                window: WindowId(0x5678),
                monitor: MonitorId(7),
                workspace: 2,
                column: 1,
                entry_x: 341.5,
                width: Some(AssignedWidth::Custom(412.25)),
                exe: Some(r"C:\Program Files\Some Editor\editor.exe".to_string()),
                fullscreen: false,
            },
            // A float: no width and no coordinate, because its seat is written for the
            // sake of its workspace and says nothing else.
            Seat {
                window: WindowId(0xdead),
                monitor: MonitorId(7),
                workspace: 2,
                column: 0,
                entry_x: 0.0,
                width: None,
                exe: Some(r"C:\calc.exe".to_string()),
                fullscreen: false,
            },
        ],
        offsets: vec![(MonitorId(7), 0, 120.5), (MonitorId(7), 2, 40.0)],
        active: vec![(MonitorId(7), 0)],
    }
}

#[test]
fn the_grown_seat_survives_the_round_trip() {
    let text = format_handoff(&sample(), WRITTEN_AT);
    assert_eq!(parse_handoff(&text, NOW), Some(sample()));
}

#[test]
fn an_executable_path_with_spaces_in_it_comes_back_whole() {
    // The path is last on the line and reaches the end of it, which is the only reason
    // `C:\Program Files\...` is expressible at all.
    let back = parse_handoff(&format_handoff(&sample(), WRITTEN_AT), NOW).expect("parsed");
    assert_eq!(
        back.seats[2].exe.as_deref(),
        Some(r"C:\Program Files\Some Editor\editor.exe")
    );
    assert_eq!(back.seats[1].exe, None, "an unreadable path stays unreadable");
}

#[test]
fn every_width_the_model_can_assign_survives_and_so_does_no_width_at_all() {
    for width in [
        Some(AssignedWidth::Preset(WidthPreset::OneThird)),
        Some(AssignedWidth::Preset(WidthPreset::Half)),
        Some(AssignedWidth::Preset(WidthPreset::TwoThirds)),
        Some(AssignedWidth::Preset(WidthPreset::Full)),
        Some(AssignedWidth::Custom(931.5)),
        None,
    ] {
        let h = Handoff {
            keys: Vec::new(),
            seats: vec![Seat {
                window: WindowId(1),
                monitor: MonitorId(1),
                workspace: 0,
                column: 3,
                entry_x: 0.0,
                width,
                exe: None,
                fullscreen: false,
            }],
            offsets: Vec::new(),
            active: Vec::new(),
        };
        assert_eq!(parse_handoff(&format_handoff(&h, WRITTEN_AT), NOW), Some(h));
    }
}

// ------------------------------------------------------------------- the uptime header

#[test]
fn a_file_written_before_this_boot_is_not_read() {
    // The whole of "the layout survives the manager's death, never a reboot": the
    // machine has been up for a minute and the file says half an hour had passed when
    // it was written, so every handle in it belongs to a boot that is over.
    let text = format_handoff(&sample(), WRITTEN_AT);
    assert_eq!(parse_handoff(&text, 60_000), None);
}

#[test]
fn a_file_written_one_millisecond_ago_is_read() {
    // The boundary itself, and it is inclusive: a crash and its successor can land
    // inside the same tick of the system clock.
    let text = format_handoff(&sample(), NOW);
    assert_eq!(parse_handoff(&text, NOW), Some(sample()));
    assert_eq!(parse_handoff(&text, NOW + 1), Some(sample()));
}

#[test]
fn there_is_no_freshness_clock_beside_the_boot() {
    // Yesterday's strip is exactly what the user wants back. The only thing that has to
    // hold is that the machine did not reboot in between.
    let text = format_handoff(&sample(), 5);
    assert_eq!(parse_handoff(&text, 5 + 86_400_000), Some(sample()));
}

#[test]
fn a_header_without_the_tick_count_is_ignored_whole() {
    let text = format_handoff(&sample(), WRITTEN_AT).replace(&format!(" 4 {WRITTEN_AT}"), " 4");
    assert_eq!(parse_handoff(&text, NOW), None);
}

// -------------------------------------------------------------- the whole-file version

#[test]
fn a_mismatched_version_is_ignored_whole() {
    let text = format_handoff(&sample(), WRITTEN_AT).replace("handoff 4", "handoff 5");
    // Not "the seats we could still read" - nothing at all.
    assert_eq!(parse_handoff(&text, NOW), None);
}

#[test]
fn the_version_this_ticket_retired_is_ignored_whole() {
    // A file left by the previous build, seat lines and all. It fails at the header and
    // no line of it is ever looked at.
    let old = "niriwin-handoff 2\noffset 7 0 120.5\nseat 4660 7 0 0 third\n";
    assert_eq!(parse_handoff(old, NOW), None);
}

#[test]
fn a_file_without_the_header_is_ignored_whole() {
    let full = format_handoff(&sample(), WRITTEN_AT);
    let body: String = full.lines().skip(1).collect::<Vec<_>>().join("\n");
    assert!(body.contains("seat"), "the body must still carry seats");
    assert_eq!(parse_handoff(&body, NOW), None);
}

#[test]
fn one_malformed_line_discards_every_other_line() {
    let text = format!(
        "{}seat 99 7 nonsense 0 0 third\n",
        format_handoff(&sample(), WRITTEN_AT)
    );
    assert_eq!(parse_handoff(&text, NOW), None);
}

#[test]
fn a_seat_line_that_lost_a_field_discards_the_file() {
    // The v2 shape exactly: no column index. Too few fields is a malformed line, and a
    // malformed line is the whole file - which is why the column index could be added
    // without a migration path.
    let text = format!("{}seat 99 7 0 0 third\n", format_handoff(&sample(), WRITTEN_AT));
    assert_eq!(parse_handoff(&text, NOW), None);
}

#[test]
fn an_unknown_line_kind_discards_the_file() {
    let text = format!("{}workspace 3 named\n", format_handoff(&sample(), WRITTEN_AT));
    assert_eq!(parse_handoff(&text, NOW), None);
}

#[test]
fn a_truncated_last_line_discards_the_file() {
    // A write that died halfway through its last line. It cannot happen - the file is
    // renamed into place, never appended to - and the reader does not rely on that.
    let text = format_handoff(&sample(), WRITTEN_AT);
    let half = text.lines().last().expect("a last line").len() / 2;
    let cut = &text[..text.len() - half];
    assert_eq!(parse_handoff(cut, NOW), None);
}

#[test]
fn an_empty_file_is_ignored_rather_than_read_as_an_empty_layout() {
    assert_eq!(parse_handoff("", NOW), None);
    assert_eq!(parse_handoff("\n\n", NOW), None);
}

#[test]
fn a_header_with_no_body_is_an_honest_empty_strip() {
    // A desktop with no managed window at all is a legal thing to leave behind, and it
    // must not read as a corrupt file.
    let empty = Handoff::default();
    assert_eq!(
        parse_handoff(&format_handoff(&empty, WRITTEN_AT), NOW),
        Some(empty)
    );
}

// -------------------------------------------------------- reality is not checked here

#[test]
fn a_seat_naming_a_monitor_nobody_has_still_parses_and_the_file_stands() {
    // **The two gates are two gates.** This line is not malformed - it is merely no
    // longer true, and the format has no way to know that. It parses, the seats beside
    // it parse, and the model drops it in silence where it would have been consumed.
    let text = format!(
        "{}seat 4242 999999 0 0 0 half\n",
        format_handoff(&sample(), WRITTEN_AT)
    );
    let back = parse_handoff(&text, NOW).expect("the file still stands");
    assert_eq!(back.seats.len(), sample().seats.len() + 1);
    assert_eq!(back.seats.last().unwrap().monitor, MonitorId(999999));
}

#[test]
fn a_seat_naming_a_program_that_is_gone_still_parses_and_the_file_stands() {
    let text = format!(
        "{}seat 4242 7 0 0 0 half C:\\uninstalled.exe\n",
        format_handoff(&sample(), WRITTEN_AT)
    );
    let back = parse_handoff(&text, NOW).expect("the file still stands");
    assert_eq!(
        back.seats.last().unwrap().exe.as_deref(),
        Some(r"C:\uninstalled.exe"),
        "the reader carries the claim; the model is what checks it"
    );
}

/// Audit 2026-11 (F-MON-6): the file speaks in HMONITORs, and Windows hands a monitor a new
/// one across a sleep or a replug. Each monitor's EDID key rides along, and a seat whose
/// handle is gone is moved to the monitor that carries the same key now.
#[test]
fn a_seat_follows_its_monitor_key_to_a_new_handle() {
    use niriwin::shell::lifecycle::remap_handoff;
    let mut h = sample();
    h.keys = vec![(MonitorId(7), "SAM LC27G7xT H4ZN700188".into())];
    h.offsets = vec![(MonitorId(7), 0, 120.0)];
    h.active = vec![(MonitorId(7), 2)];
    let text = format_handoff(&h, WRITTEN_AT);
    let read = parse_handoff(&text, NOW).expect("the file with keys is understood");
    assert_eq!(read.keys, h.keys, "a key with spaces survives the round trip");
    let now = [(MonitorId(70), Some("SAM LC27G7xT H4ZN700188".to_string())), (MonitorId(9), None)];
    let moved = remap_handoff(read, &now);
    assert!(moved.seats.iter().all(|s| s.monitor == MonitorId(70)), "{:?}", moved.seats);
    assert_eq!(moved.offsets, vec![(MonitorId(70), 0, 120.0)]);
    assert_eq!(moved.active, vec![(MonitorId(70), 2)]);
    // A handle still present is never remapped, whatever its key.
    let kept = remap_handoff(h.clone(), &[(MonitorId(7), Some("other".into()))]);
    assert_eq!(kept.active, vec![(MonitorId(7), 2)]);
}

// ---------------------------------------------------------- the verb's fullscreen column

#[test]
fn a_verb_fullscreen_seat_survives_the_round_trip() {
    let mut h = sample();
    h.seats[2].fullscreen = true;
    let text = format_handoff(&h, WRITTEN_AT);
    assert_eq!(parse_handoff(&text, NOW), Some(h));
}

#[test]
fn a_strip_written_before_the_verb_loads_with_no_column_fullscreen() {
    // The previous build's text: the same header, no fullscreen line anywhere.
    let text = format_handoff(&sample(), WRITTEN_AT);
    assert!(!text.contains("fullscreen"));
    let h = parse_handoff(&text, NOW).expect("the previous format still loads");
    assert!(h.seats.iter().all(|s| !s.fullscreen));
}
