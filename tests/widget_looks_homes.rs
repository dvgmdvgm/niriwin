//! **A setting lives with what uses it** (widget-looks ticket 08): a Workspaces widget carries its
//! own count, a Tray widget its own mode, the dashboard drawer its weather and avatar; `[bar]` and
//! `[frame]` are read and never written. Through the public seams: `Config::parse`, `save`.

use niriwin::model::bar_widgets::{Kind, Widget};
use niriwin::model::config::Config;
use niriwin::model::settings::save;
use niriwin::model::shell_config::{Side, SIDES};
use niriwin::model::tray_place::Mode;

fn all(cfg: &Config) -> Vec<Widget> {
    let s = cfg.shell_settings();
    SIDES.iter().flat_map(|&side| s.edge(side).widgets.clone()).collect()
}

fn of(cfg: &Config, kind: Kind) -> Vec<Widget> {
    all(cfg).into_iter().filter(|w| w.kind == kind).collect()
}

const TWO: &str = "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nwidgets = [\n  { kind = \"workspaces\", zone = \"left\", workspaces = 3 },\n  { kind = \"workspaces\", zone = \"right\", workspaces = 7 },\n  { kind = \"tray\", zone = \"center\", tray-mode = \"chosen\" },\n]\n";

#[test]
fn two_workspaces_widgets_carry_their_own_counts() {
    let cfg = Config::parse(TWO);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let counts: Vec<_> = of(&cfg, Kind::Workspaces).iter().map(|w| w.workspaces).collect();
    assert_eq!(counts, [Some(3), Some(7)]);
    assert_eq!(of(&cfg, Kind::Tray)[0].tray_mode, Some(Mode::Chosen));
    // Written and read back, they stay.
    let back = Config::parse(&save(&cfg, TWO).unwrap());
    assert_eq!(all(&back), all(&cfg));
}

#[test]
fn a_count_or_a_tray_mode_on_a_widget_of_another_kind_is_a_file_error() {
    for bad in ["{ kind = \"clock\", workspaces = 3 }", "{ kind = \"workspaces\", tray-mode = \"all\" }", "{ kind = \"workspaces\", workspaces = 11 }"] {
        let cfg = Config::parse(&format!("[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nwidgets = [ {bad} ]\n"));
        assert!(!cfg.diagnostics.is_empty(), "{bad} was taken");
    }
}

#[test]
fn an_old_frame_lands_on_every_widget_without_a_value_of_its_own() {
    let old = "[shell]\nkind = \"frame\"\n[frame]\nworkspaces = 8\ntray-mode = \"pinned\"\n";
    let cfg = Config::parse(old);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert!(of(&cfg, Kind::Workspaces).iter().all(|w| w.workspaces == Some(8)));
    assert_eq!(of(&cfg, Kind::Tray).iter().map(|w| w.tray_mode).collect::<Vec<_>>(), [Some(Mode::Pinned)]);
    // The dashboard tab keeps its count.
    assert_eq!(cfg.frame.workspaces, 8);

    // A widget that has a count keeps it; the one beside it takes the old one.
    let mixed = format!("{TWO}[frame]\nworkspaces = 9\ntray-mode = \"pinned\"\n");
    let cfg = Config::parse(&mixed);
    assert_eq!(of(&cfg, Kind::Workspaces).iter().map(|w| w.workspaces).collect::<Vec<_>>(), [Some(3), Some(7)]);
    assert_eq!(of(&cfg, Kind::Tray)[0].tray_mode, Some(Mode::Chosen));
    let more = Config::parse("[shell]\nkind = \"custom\"\n[shell.left]\nstate = \"band\"\nwidgets = [ { kind = \"workspaces\" }, { kind = \"tray\" } ]\n[frame]\nworkspaces = 9\ntray-mode = \"pinned\"\n");
    assert_eq!(of(&more, Kind::Workspaces)[0].workspaces, Some(9));
    assert_eq!(of(&more, Kind::Tray)[0].tray_mode, Some(Mode::Pinned));
    assert_eq!(more.shell_settings().edge(Side::Left).widgets.len(), 2);
}

#[test]
fn the_dashboard_drawer_holds_the_weather_and_the_avatar() {
    let new = "[shell]\ndashboard-units = \"imperial\"\ndashboard-weather-location = \"Kyiv\"\ndashboard-avatar = \"me.png\"\ndashboard-workspaces = 4\n";
    let cfg = Config::parse(new);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let f = &cfg.frame;
    assert_eq!((f.units.as_str(), f.weather_location.as_str(), f.avatar.as_str(), f.workspaces), ("imperial", "Kyiv", "me.png", 4));
    // The old spelling reads the same, and a save writes the new one only.
    let old = Config::parse("[frame]\nunits = \"imperial\"\nweather-location = \"Kyiv\"\navatar = \"me.png\"\nworkspaces = 4\n");
    assert_eq!(old.frame, cfg.frame);
    let saved = save(&old, "[frame]\nunits = \"imperial\"\nweather-location = \"Kyiv\"\navatar = \"me.png\"\nworkspaces = 4\n").unwrap();
    assert!(!saved.contains("[frame]"), "{saved}");
    assert_eq!(Config::parse(&saved).frame, cfg.frame);
}

/// A file with something in every old section: what it draws must survive a save.
const OLD: &str = "[shell]\nkind = \"frame\"\n[bar]\npreset = \"amber\"\nshape = \"floating\"\nenabled = false\nwidgets = [ { kind = \"clock\", zone = \"right\" }, { kind = \"workspaces\", edge = \"left\" } ]\n[frame]\nrounding = 12\nopacity = 0.5\nscheme-source = \"#336699\"\nhide-taskbar = false\ndashboard = false\nworkspaces = 7\ntray-mode = \"chosen\"\ntray-pinned = [\"a.exe\"]\nbrightness-auto = true\nthickness = 14\nanim-scale = 2.0\n";

#[test]
fn a_save_writes_no_bar_and_no_frame_section_and_draws_the_same() {
    let cfg = Config::parse(OLD);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let saved = save(&cfg, OLD).unwrap();
    for old in ["[bar]", "[frame]", "bar.", "frame."] {
        assert!(!saved.contains(old), "{old} in\n{saved}");
    }
    let back = Config::parse(&saved);
    assert!(back.diagnostics.is_empty(), "{:?}\n{saved}", back.diagnostics);
    assert_eq!(back.shell_settings(), cfg.shell_settings(), "{saved}");
    assert_eq!(back.frame, cfg.frame, "{saved}");
    assert_eq!(back.bar_style, cfg.bar_style, "{saved}");
    assert_eq!(back.animations.scale, 2.0);
    // And a second save is the same text.
    assert_eq!(save(&back, &saved).unwrap(), saved);
}

#[test]
fn the_shells_own_keys_read_from_shell() {
    let cfg = Config::parse("[shell]\nrounding = 9\nscheme-source = \"#112233\"\nhide-taskbar = false\n[shell.tokens]\npreset = \"amber\"\nradius = 3\n");
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert_eq!(cfg.frame.rounding, 9.0);
    assert!(cfg.frame.hide_taskbar_set && !cfg.frame.hide_taskbar);
    assert_eq!(cfg.bar_preset.word(), "amber");
    assert_eq!(cfg.bar_style.radius, 3);
}

#[test]
fn the_tray_popouts_switch_sets_its_own_tray_widget_only() {
    use niriwin::model::settings::{edit, Value};
    use niriwin::model::shell_config::{WidgetEdit, WIDGETS};
    let mut cfg = Config::parse("[shell]
kind = \"frame\"
[shell.bottom]
state = \"band\"
widgets = [ { kind = \"tray\" } ]
");
    assert_eq!(cfg.tray_mode(), Mode::All);
    let index = cfg.shell_settings().popout_tray().expect("a tray stands on an edge that is on");
    assert!(edit(&mut cfg, WIDGETS, &Value::Widget(WidgetEdit::SetTrayMode { index, mode: Mode::Pinned })));
    assert_eq!(cfg.tray_mode(), Mode::Pinned);
    let modes: Vec<_> = of(&cfg, Kind::Tray).iter().map(|w| w.tray_mode).collect();
    assert_eq!(modes.iter().filter(|m| **m == Some(Mode::Pinned)).count(), 1, "{modes:?}");
}
