//! **Which tray icons the Frame's bar shows** (`.scratch/frame-fixes/spec.md` §4): the three
//! modes, the names the lists hold, and the edits the curtain and the configurator make.

use niriwin::model::tray_place::{self, Mode, Place, Tray};

fn tray(mode: Mode, pinned: &[&str], hidden: &[&str]) -> Tray {
    let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
    Tray { mode, pinned: own(pinned), hidden: own(hidden), ..Default::default() }
}

#[test]
fn a_program_is_named_by_its_executable_file_name_in_lower_case() {
    assert_eq!(tray_place::name("C:\\Program Files\\Telegram\\Telegram.exe"), "telegram.exe");
    assert_eq!(tray_place::name("Steam.EXE"), "steam.exe");
    assert_eq!(tray_place::name(""), "");
}

#[test]
fn all_puts_every_icon_in_the_bar() {
    let t = tray(Mode::All, &[], &["telegram.exe"]);
    assert_eq!(t.place("C:\\x\\Telegram.exe"), Place::Bar);
    assert_eq!(t.place("steam.exe"), Place::Bar);
}

#[test]
fn pinned_puts_the_pinned_in_the_bar_and_the_rest_under_the_curtain_and_ignores_hidden() {
    let t = tray(Mode::Pinned, &["telegram.exe"], &["telegram.exe", "steam.exe"]);
    assert_eq!(t.place("C:\\x\\Telegram.exe"), Place::Bar);
    assert_eq!(t.place("steam.exe"), Place::Curtain);
    assert_eq!(t.place(""), Place::Curtain);
}

#[test]
fn chosen_shows_all_but_the_hidden_and_ignores_pinned() {
    let t = tray(Mode::Chosen, &["steam.exe"], &["steam.exe"]);
    assert_eq!(t.place("D:\\Steam\\steam.exe"), Place::Nowhere);
    assert_eq!(t.place("telegram.exe"), Place::Bar);
}

#[test]
fn the_mode_is_one_of_three_words() {
    assert_eq!(tray_place::MODES, ["all", "pinned", "chosen"]);
    assert_eq!(Mode::parse(" Pinned "), Some(Mode::Pinned));
    assert_eq!(Mode::parse("some"), None);
    assert_eq!(Mode::Chosen.word(), "chosen");
    assert_eq!(Mode::default(), Mode::All);
}

#[test]
fn a_toggle_adds_or_removes_one_name_and_keeps_the_order() {
    let list = vec!["a.exe".to_string(), "b.exe".to_string()];
    assert_eq!(tray_place::with(&list, "C.EXE", true), ["a.exe", "b.exe", "c.exe"]);
    assert_eq!(tray_place::with(&list, "b.exe", true), ["a.exe", "b.exe"], "already in: unchanged");
    assert_eq!(tray_place::with(&list, "A.exe", false), ["b.exe"]);
    assert_eq!(tray_place::with(&list, "z.exe", false), ["a.exe", "b.exe"]);
}

#[test]
fn a_list_is_a_comma_joined_line_and_back() {
    assert_eq!(tray_place::split(" Telegram.exe, ,steam.exe,telegram.exe "), ["telegram.exe", "steam.exe"]);
    assert!(tray_place::split("").is_empty());
    assert_eq!(tray_place::join(&tray_place::split("a.exe,b.exe")), "a.exe, b.exe");
}

#[test]
fn the_absent_are_the_listed_programs_not_running_now() {
    let t = tray(Mode::Pinned, &["a.exe", "b.exe"], &["c.exe", "a.exe"]);
    assert_eq!(t.absent(&["b.exe".to_string()]), ["a.exe", "c.exe"]);
}

#[test]
fn one_icon_of_a_program_is_placed_on_its_own() {
    // Explorer hosts the volume, network and battery icons: each answers for itself.
    let volume = tray_place::entry(r"C:\Windows\explorer.exe", "7820C3A3");
    let network = tray_place::entry("explorer.exe", "1");
    assert_eq!(volume, "explorer.exe#7820c3a3");
    let t = tray(Mode::Pinned, &[&volume], &[]);
    assert_eq!(t.place(&volume), Place::Bar);
    assert_eq!(t.place(&network), Place::Curtain);
    let t = tray(Mode::Chosen, &[], &[&network]);
    assert_eq!(t.place(&network), Place::Nowhere);
    assert_eq!(t.place(&volume), Place::Bar);
}

#[test]
fn a_whole_program_entry_still_covers_all_its_icons() {
    let t = tray(Mode::Pinned, &["explorer.exe"], &[]);
    assert_eq!(t.place(&tray_place::entry("explorer.exe", "1")), Place::Bar);
    assert_eq!(t.place("explorer.exe"), Place::Bar);
}

#[test]
fn toggling_one_icon_of_a_whole_program_entry_splits_it_into_its_icons() {
    let (a, b, c) = ("explorer.exe#1", "explorer.exe#2", "explorer.exe#3");
    let list = vec!["steam.exe".to_string(), "explorer.exe".to_string()];
    let siblings = [a.to_string(), b.to_string(), c.to_string()];
    assert_eq!(tray_place::toggle(&list, b, &siblings), ["steam.exe", a, c]);
    assert_eq!(tray_place::toggle(&["x.exe".to_string()], a, &siblings), ["x.exe", a]);
    assert_eq!(tray_place::toggle(&[a.to_string(), c.to_string()], a, &siblings), [c]);
}

#[test]
fn an_icon_entry_is_absent_only_when_no_such_icon_runs() {
    let t = tray(Mode::Pinned, &["explorer.exe#1", "explorer.exe", "gone.exe#9"], &[]);
    assert_eq!(t.absent(&["explorer.exe#1".to_string(), "explorer.exe#2".to_string()]), ["gone.exe#9"]);
}

#[test]
fn a_menu_entry_reads_without_mnemonics_or_its_shortcut() {
    use niriwin::shell::tray_menu::label;
    assert_eq!(label("&Open window"), "Open window");
    assert_eq!(label("Save && quit\tCtrl+Q"), "Save & quit");
    assert_eq!(label("E&xit"), "Exit");
}

// ---------------------------------------------------------------- the order the owner gave them

fn own(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| s.to_string()).collect()
}

#[test]
fn icons_stand_in_the_remembered_order_and_new_ones_after_in_the_hosts() {
    let order = own(&["b#1", "a#1"]);
    let mut items = own(&["a#1", "c#1", "b#1", "d#1"]);
    items.sort_by_key(|e| tray_place::rank(&order, e));
    assert_eq!(items, own(&["b#1", "a#1", "c#1", "d#1"]));
}

#[test]
fn an_icon_whose_id_changed_with_the_run_keeps_its_programs_place() {
    // Some programs give a fresh uID every run (a pointer): the program's remembered place holds.
    let order = own(&["b#1", "fscapture.exe#60233792", "a#1"]);
    let mut items = own(&["a#1", "fscapture.exe#71100416", "c#1", "b#1"]);
    items.sort_by_key(|e| tray_place::rank(&order, e));
    assert_eq!(items, own(&["b#1", "fscapture.exe#71100416", "a#1", "c#1"]));
}

#[test]
fn a_move_writes_the_shown_order_and_keeps_the_absent_ones_remembered() {
    let order = own(&["gone#1", "a#1"]);
    let present = own(&["a#1", "b#1", "c#1"]);
    assert_eq!(tray_place::reorder(&order, &present, 2, 0), own(&["c#1", "a#1", "b#1", "gone#1"]));
    assert_eq!(tray_place::reorder(&order, &present, 0, 9), own(&["b#1", "c#1", "a#1", "gone#1"]));
}

// ---------------------------------------------------------------- one size for every picture

#[test]
fn a_picture_is_cut_to_its_drawn_part_and_squared_around_its_centre() {
    // 4x4, opaque only in the 2x1 strip at (1,2)-(2,2).
    let mut px = vec![0u8; 4 * 4 * 4];
    for x in 1..=2 {
        px[(2 * 4 + x) * 4 + 3] = 255;
        px[(2 * 4 + x) * 4] = 7;
    }
    let (side, out) = tray_place::crop_square(4, 4, &px);
    assert_eq!(side, 2);
    // The strip lands on the square's lower row (centred: one row of air above, none below).
    assert_eq!(out.chunks_exact(4).map(|p| p[3]).collect::<Vec<_>>(), vec![0, 0, 255, 255]);
    assert_eq!(out[8], 7);
}

#[test]
fn an_empty_picture_stays_as_it_was() {
    let px = vec![0u8; 3 * 3 * 4];
    assert_eq!(tray_place::crop_square(3, 3, &px), (3, px));
}
