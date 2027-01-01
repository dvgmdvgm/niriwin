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

/// The dashboard of a skin of its own has the switches and the sliders: with no widget that reads them they were
/// not there at all.
#[test]
fn what_a_drawer_switches_is_read_for_it_under_every_skin() {
    use niriwin::model::skin::SKINS;
    for skin in SKINS {
        let on = |drawer: &str| {
            let mut cfg = Config::parse(&format!("[shell]\n{drawer} = true\n\n[shell.top]\nwidgets = [ {{ kind = \"clock\", zone = \"left\" }} ]\n"));
            cfg.frame.skin = skin;
            frame_groups(&cfg)
        };
        let wants = |groups: u32, all: &[Group]| all.iter().all(|g| groups & *g as u32 != 0);
        assert!(wants(on("utilities"), &[Group::Audio, Group::Radios, Group::Power]), "{skin:?}: the quick toggles");
        assert_eq!(wants(on("dashboard"), &[Group::Audio, Group::Radios, Group::Power, Group::Brightness]), skin.own(), "{skin:?}: the dashboard");
    }
}

#[test]
fn a_shell_with_every_edge_off_reads_nothing() {
    assert_eq!(frame_groups(&Config::default()), 0);
}

/// What stands on a band is always on the screen; what only a drawer shows is read seldom while it is in.
#[test]
fn a_drawers_readings_are_not_among_those_that_stand_on_a_band() {
    use niriwin::shell::frame::edge_groups;
    let cfg = Config::parse("[shell]\nosd = true\ndashboard = true\n\n[shell.bottom]\nstate = \"band\"\nwidgets = [\n  { kind = \"quick-settings\", zone = \"right\" },\n]\n");
    let (all, bands) = (frame_groups(&cfg), edge_groups(&cfg));
    assert_eq!(bands & all, bands);
    assert!(bands & Group::Radios as u32 != 0 && bands & Group::Audio as u32 != 0);
    assert!(bands & (Group::Brightness as u32 | Group::Media as u32) == 0, "{bands:#b}");
}

/// Glass's empty desk shows the loads and the song: the monitor's brightness and the radios are not asked for it.
#[test]
fn an_empty_desk_has_only_its_own_readings_taken_at_full_pace() {
    use niriwin::model::skin::Skin;
    use niriwin::shell::frame::readings_out;
    let (bars, sys) = readings_out(Skin::Glass, false, true);
    assert_eq!((bars, sys), (Group::System as u32 | Group::Media as u32, 0));
    assert_eq!(readings_out(Skin::Glass, false, false), (0, 0), "windows over it: nothing is seen");
    assert_eq!(readings_out(Skin::Glass, true, false), (u32::MAX, u32::MAX), "a drawer may show any of them");
    assert_eq!(readings_out(Skin::Notch, false, false), (0, 0), "a skin reads nothing of its own accord: the widgets do");
    assert_eq!(readings_out(Skin::Shade, false, true), (u32::MAX, u32::MAX), "but for a desk it dresses with all of them");
}
