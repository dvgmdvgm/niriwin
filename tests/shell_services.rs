//! One-shell ticket 08: which services run is a function of what is placed, in any setup.

use niriwin::model::config::Config;
use niriwin::model::services::{wanted, Services};

fn of(text: &str) -> Services {
    let c = Config::parse(text);
    wanted(&c.shell_settings(), c.frame.win_opens_launcher)
}

/// The Bar layout has no fixed drawers: only the widgets speak.
fn bar(edge: &str, widgets: &str) -> String {
    format!("[shell]\nkind = \"bar\"\n[shell.{edge}]\nstate = \"band\"\nwidgets = [ {widgets} ]\n")
}

#[test]
fn a_focused_title_widget_under_the_bar_layout_follows_focus() {
    assert!(of(&bar("top", "{ kind = \"title\" }")).focus_title);
    assert!(!of(&bar("top", "{ kind = \"clock\" }")).focus_title);
}

#[test]
fn each_widget_wants_its_own_services_on_any_edge() {
    let left = |k: &str| of(&bar("left", &format!("{{ kind = \"{k}\" }}")));
    assert!(left("tray").tray);
    for k in ["status", "quick-settings", "sysmon"] {
        assert!(left(k).sysdata, "{k}");
    }
    assert!(left("media").media_art && left("media").visualiser);
    assert!(left("quick-settings").radios);
    assert_eq!(left("clock"), Services::default());
}

#[test]
fn an_edge_that_is_off_or_a_disabled_widget_wants_nothing() {
    let off = "[shell]\nkind = \"bar\"\n[shell.left]\nstate = \"off\"\nwidgets = [ { kind = \"tray\" } ]\n";
    assert_eq!(of(off), Services::default());
    assert_eq!(of(&bar("top", "{ kind = \"tray\", enabled = false }")), Services::default());
}

#[test]
fn removing_the_last_user_stops_the_service() {
    let mut c = Config::parse(&bar("top", "{ kind = \"tray\" }, { kind = \"status\" }"));
    assert!(wanted(&c.shell_settings(), true).tray);
    c.place_widgets(Some(Vec::new()));
    assert_eq!(wanted(&c.shell_settings(), true), Services::default());
}

#[test]
fn the_launcher_wants_the_app_list_and_the_win_tap_only_with_its_setting() {
    let on = format!("{}launcher = true\n", "[shell]\n").replace("[shell]\n", "[shell]\nkind = \"bar\"\n");
    let on = format!("{on}[shell.top]\nstate = \"band\"\n");
    let s = of(&on);
    assert!(s.apps && s.win_tap);
    let s = of(&format!("{on}[frame]\nwin-opens-launcher = false\n"));
    assert!(s.apps && !s.win_tap);
    assert!(!of(&bar("top", "{ kind = \"clock\" }")).apps, "the Bar layout has no launcher unless the file says");
}
