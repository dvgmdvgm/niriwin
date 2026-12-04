//! What the Frame shell asks the readings collector for: everything it shows, from the start.

use niriwin::model::config::Config;
use niriwin::shell::bar_data::Group;
use niriwin::shell::frame::frame_groups;

/// Quick settings and media on the **bottom** band, the OSD and dashboard drawers on: every
/// reading they draw is gathered before anyone clicks anything.
#[test]
fn widgets_on_any_edge_and_the_drawers_are_read_before_any_click() {
    let cfg = Config::parse(
        "[shell]\nosd = true\ndashboard = true\n\n[shell.bottom]\nstate = \"band\"\nwidgets = [\n  { kind = \"media\", zone = \"left\" },\n  { kind = \"quick-settings\", zone = \"right\" },\n]\n",
    );
    let groups = frame_groups(&cfg);
    for g in [Group::Audio, Group::Brightness, Group::Media, Group::Radios, Group::System] {
        assert!(groups & g as u32 != 0, "{g:?} is not read: {groups:#b}");
    }
}

#[test]
fn a_shell_with_every_edge_off_reads_nothing() {
    assert_eq!(frame_groups(&Config::default()), 0);
}
