//! **The shell's one settings shape in the file** (unified-shell ticket 04, ADR 0011; one-shell
//! ticket 13): old `[bar]` / `[frame]` / `[shell] kind` files read into edges, drawers and style;
//! a save writes only the one form.

use niriwin::model::bar_widgets::{Kind, Widget, Zone};
use niriwin::model::config::Config;
use niriwin::model::intents::Diagnostic;
use niriwin::model::settings::{self, Value};
use niriwin::model::shell_config::{self, EdgeState, Side};

fn ignored(cfg: &Config) -> Vec<String> {
    let mut v: Vec<String> = cfg
        .diagnostics
        .iter()
        .filter_map(|d| match d {
            Diagnostic::ConfigIgnored { key } => Some(key.clone()),
            _ => None,
        })
        .collect();
    v.sort();
    v
}

fn states(cfg: &Config) -> Vec<EdgeState> {
    let s = cfg.shell_settings();
    [Side::Top, Side::Left, Side::Right, Side::Bottom].map(|x| s.edge(x).state).to_vec()
}

use EdgeState::{Band, Off, Rim};

#[test]
fn a_bar_file_a_frame_file_and_a_file_without_kind() {
    let bar = Config::parse("[shell]\nkind = \"bar\"\n");
    assert_eq!(states(&bar), vec![Band, Off, Off, Off]);

    let none = Config::parse("[bar]\npreset = \"mono\"\n");
    assert_eq!(states(&none), vec![Band, Off, Off, Off]);

    // The retired kinds resolve to their old defaults through the one-time translation.
    let frame = Config::parse("[shell]\nkind = \"frame\"\n");
    assert_eq!(states(&frame), vec![Band, Band, Rim, Rim]);
    assert!(frame.shell_settings().drawers.iter().all(|d| d.on), "the Frame's drawers were on");

    let custom = Config::parse("[shell]\nkind = \"custom\"\n");
    assert_eq!(states(&custom), vec![Off; 4]);
    assert!(ignored(&bar).is_empty() && ignored(&frame).is_empty() && ignored(&custom).is_empty());
}

#[test]
fn a_custom_file_with_stashes_takes_the_stash_of_the_kind_it_names() {
    let text = "[shell]\nkind = \"custom\"\n[shell.layouts.custom.left]\nstate = \"band\"\nthickness = 50\n\
                [shell.layouts.frame.right]\nstate = \"band\"\n[shell.layouts.custom]\nosd = true\n";
    let cfg = Config::parse(text);
    assert!(ignored(&cfg).is_empty(), "{:?}", ignored(&cfg));
    let s = cfg.shell_settings();
    assert_eq!(states(&cfg), vec![Off, Band, Off, Off], "the Frame's stash is not taken");
    assert_eq!(s.edge(Side::Left).thickness, Some(50.0));
    assert!(s.drawers[3].on);
}

#[test]
fn a_retired_file_is_saved_in_the_one_form_and_reads_back_the_same() {
    for text in [
        "[shell]\nkind = \"frame\"\n",
        "[shell]\nkind = \"custom\"\n[shell.layouts.custom.left]\nstate = \"band\"\n[shell.layouts.bar.top]\nstate = \"off\"\n",
        "[shell]\nkind = \"bar\"\n",
    ] {
        let cfg = Config::parse(text);
        let out = settings::save(&cfg, text).unwrap();
        assert!(!out.lines().any(|l| l.starts_with("kind")) && !out.contains("layouts"), "{out}");
        let back = Config::parse(&out);
        assert!(ignored(&back).is_empty(), "{out}");
        assert_eq!(back.shell_settings(), cfg.shell_settings(), "{out}");
        assert_eq!(settings::save(&back, &out).as_deref(), Some(&*out), "a second save changes nothing");
    }
}

#[test]
fn every_old_bar_and_frame_key_lands_in_the_new_shape() {
    let cfg = Config::parse(
        "[shell]\nkind = \"frame\"\n[bar]\npreset = \"amber\"\nheight = 40\nenabled = false\n\
         widgets = [ { kind = \"clock\", zone = \"left\" }, { kind = \"power\", edge = \"left\" } ]\n\
         [frame]\nthickness = 14\nbar-width = 72\ndashboard = false\nscheme-source = \"#3366CC\"\nmode = \"dark\"\n",
    );
    let s = cfg.shell_settings();
    assert_eq!(s.edge(Side::Top).state, Off, "bar.enabled = false");
    assert_eq!(s.edge(Side::Top).thickness, Some(40.0));
    assert_eq!(s.edge(Side::Left).thickness, Some(72.0));
    assert_eq!((s.edge(Side::Right).thickness, s.edge(Side::Bottom).thickness), (Some(14.0), Some(14.0)));
    let kinds = |side| s.edge(side).widgets.iter().map(|w| w.kind).collect::<Vec<_>>();
    assert_eq!((kinds(Side::Top), kinds(Side::Left)), (vec![Kind::Clock], vec![Kind::Power]));
    assert!(!s.drawers[0].on && s.drawers[1].on, "dashboard off, launcher as it was");
    assert_eq!(s.preset, niriwin::model::bar_style::Preset::Amber);
    assert!(ignored(&cfg).is_empty(), "{:?}", ignored(&cfg));
}

#[test]
fn a_value_written_beside_the_old_kind_overrides_it_and_reset_gives_the_default_bar() {
    let text = "[shell]\nkind = \"frame\"\ndashboard-edge = \"left\"\n[shell.right]\nstate = \"band\"\nthickness = 30\n\
                [shell.bottom]\nstate = \"off\"\n";
    let mut cfg = Config::parse(text);
    assert!(ignored(&cfg).is_empty());
    let s = cfg.shell_settings();
    assert_eq!(states(&cfg), vec![Band, Band, Band, Off]);
    assert_eq!(s.edge(Side::Right).thickness, Some(30.0));
    assert_eq!(s.drawers[0].edge, Side::Left);
    assert_eq!(s.drawers[1].edge, Side::Bottom, "the launcher keeps its own");

    assert!(settings::edit(&mut cfg, shell_config::RESET_SHELL, &Value::Pressed));
    assert_eq!(states(&cfg), vec![Band, Off, Off, Off], "Reset: the default bar");
    let s = cfg.shell_settings();
    assert!(s.drawers.iter().all(|d| !d.on), "no fixed drawers");
    assert_eq!(s.drawers[0].edge, Side::Top);
    assert!(s.edge(Side::Left).widgets.is_empty() && s.edge(Side::Top).widgets.iter().any(|w| w.kind == Kind::Workspaces));
    let out = settings::save(&cfg, text).unwrap();
    assert_eq!(Config::parse(&out).shell_settings(), cfg.shell_settings(), "{out}");
}

#[test]
fn unknown_or_out_of_range_values_fall_back_with_the_usual_note() {
    let cfg = Config::parse(
        "[shell]\ndashboard-edge = \"middle\"\n[shell.top]\nstate = \"huge\"\nthickness = 999\nsparkle = 1\n\
         [shell.middle]\nstate = \"band\"\n",
    );
    assert_eq!(
        ignored(&cfg),
        vec!["shell.dashboard-edge", "shell.middle", "shell.top.sparkle", "shell.top.state", "shell.top.thickness"]
    );
    assert_eq!(states(&cfg), vec![Band, Off, Off, Off]);
    assert_eq!(cfg.shell_settings().edge(Side::Top).thickness, None);
}

#[test]
fn an_unchanged_old_or_new_file_is_not_rewritten() {
    for text in [
        "[shell.tokens]\npreset = \"amber\"\nfont-size = 11\n",
        "[shell]\ndashboard-edge = \"left\"\n[shell.right]\nstate = \"band\"\nthickness = 30\n",
    ] {
        let cfg = Config::parse(text);
        assert_eq!(settings::save(&cfg, text).as_deref(), Some(text), "{text}");
    }
}

#[test]
fn an_old_file_is_saved_in_the_new_form_and_then_left_alone() {
    let text = "[shell]\nkind = \"frame\"\n[frame]\nthickness = 14\nbar-width = 72\ndashboard = false\n[bar]\nheight = 40\n";
    let cfg = Config::parse(text);
    let out = settings::save(&cfg, text).unwrap();
    assert!(!out.contains("bar-width") && !out.contains("height"), "{out}");
    assert_eq!(Config::parse(&out).shell_settings(), cfg.shell_settings());
    assert_eq!(settings::save(&Config::parse(&out), &out).as_deref(), Some(&*out));
}

#[test]
fn a_save_writes_only_the_keys_the_owner_changed() {
    let text = "# mine\n[shell]\nkind = \"frame\"\n[frame]\nthickness = 14\n";
    let mut cfg = Config::parse(text);
    assert!(settings::edit(&mut cfg, "shell.right.state", &Value::Chosen("off")));
    assert!(settings::edit(&mut cfg, "shell.left.thickness", &Value::Text("66".into())));
    assert!(!settings::edit(&mut cfg, "shell.left.thickness", &Value::Text("700".into())), "out of range");
    assert!(settings::edit(&mut cfg, "shell.osd-edge", &Value::Chosen("bottom")));
    let out = settings::save(&cfg, text).expect("parses");
    assert!(out.starts_with("# mine\n[shell]\n") && !out.lines().any(|l| l.starts_with("kind")), "{out}");
    let back = Config::parse(&out);
    assert!(ignored(&back).is_empty(), "{out}");
    assert_eq!(states(&back), vec![Band, Band, Off, Rim]);
    assert_eq!(back.shell_settings().edge(Side::Left).thickness, Some(66.0));
    assert_eq!(back.shell_settings().drawers[3].edge, Side::Bottom);
    assert!(out.contains("thickness = 14"), "the old key stays: {out}");
}

#[test]
fn a_value_equal_to_the_default_is_not_written_and_a_reset_takes_the_key_out() {
    let mut cfg = Config::parse("");
    assert!(settings::edit(&mut cfg, "shell.top.state", &Value::Chosen("band")));
    assert_eq!(settings::save(&cfg, "").as_deref(), Some(""));

    let text = "[shell.right]\nstate = \"band\"\n[shell]\nkind = \"bar\"\n";
    let mut cfg = Config::parse(text);
    assert!(settings::edit(&mut cfg, shell_config::RESET_SHELL, &Value::Pressed));
    let out = settings::save(&cfg, text).unwrap();
    assert!(!out.contains("band"), "{out}");
    assert_eq!(states(&Config::parse(&out)), vec![Band, Off, Off, Off]);
}

#[test]
fn widgets_gain_an_edge_and_an_edge_list_round_trips() {
    let mut cfg = Config::parse("");
    let list = vec![Widget::new(Kind::Clock, Zone::Right), Widget::new(Kind::Power, Zone::Left)];
    assert!(settings::edit(&mut cfg, "shell.left.widgets", &Value::Widgets(list)));
    let out = settings::save(&cfg, "").unwrap();
    let back = Config::parse(&out);
    assert!(ignored(&back).is_empty(), "{out}");
    let left = back.shell_settings().edge(Side::Left).widgets.clone();
    assert_eq!(left.iter().map(|w| (w.kind, w.edge)).collect::<Vec<_>>(), vec![(Kind::Clock, Side::Left), (Kind::Power, Side::Left)]);
    assert_eq!(back.shell_settings().edge(Side::Top).widgets.len(), 6, "the bar's own list is untouched");
    assert_eq!(settings::save(&back, &out).as_deref(), Some(&*out));
}

#[test]
fn the_frame_starts_with_the_left_bar_as_widgets_and_one_workspace_indicator() {
    use Kind::*;
    let s = Config::parse("[shell]\nkind = \"frame\"\n").shell_settings();
    let kinds = |side: Side| s.edge(side).widgets.iter().map(|w| w.kind).collect::<Vec<_>>();
    assert_eq!(kinds(Side::Left), vec![Logo, Workspaces, FocusedTitle, Tray, Clock, Status, Power]);
    let indicators = [Side::Top, Side::Left, Side::Right, Side::Bottom].iter().flat_map(|&d| kinds(d)).filter(|k| *k == Workspaces).count();
    assert_eq!(indicators, 1);
    // The Bar layout is untouched.
    let bar = Config::parse("").shell_settings();
    assert!(bar.edge(Side::Top).widgets.iter().any(|w| w.kind == Workspaces) && bar.edge(Side::Left).widgets.is_empty());
}

// ---- the configurator's Shell tab (unified-shell ticket 19) ----------------------------------

#[test]
fn every_new_key_has_a_table_id_so_a_control_can_name_it() {
    for id in niriwin::model::shell_config::keys() {
        assert_eq!(settings::table_id(&id), Some(id.as_str()), "{id}");
    }
}

#[test]
fn a_widget_names_its_edge_through_the_editor() {
    use niriwin::model::bar_widgets as bw;
    assert!(bw::FIELDS.contains(&"edge") && bw::FIELD_LABELS.contains(&"Edge"));
    let v = Config::default().widgets();
    assert_eq!(bw::edit_field(&v, 0, "edge", "right").unwrap()[0].edge, Side::Right);
    assert!(bw::edit_field(&v, 0, "edge", "middle").is_none());
}

#[test]
fn a_whole_widget_list_edit_is_not_shadowed_by_an_edge_table() {
    let mut cfg = Config::parse("[shell.left]\nwidgets = [ { kind = \"clock\" } ]\n");
    let mut all: Vec<Widget> = cfg.shell_settings().edges.iter().flat_map(|e| e.widgets.clone()).collect();
    all.push(Widget::new(Kind::Media, Zone::Left));
    assert!(settings::edit(&mut cfg, "bar.widgets", &Value::Widgets(all)));
    let s = cfg.shell_settings();
    assert!(s.edge(Side::Top).widgets.iter().any(|w| w.kind == Kind::Media));
    assert!(cfg.shell_file.widgets.iter().all(Option::is_none));
    assert!(s.edge(Side::Left).widgets.iter().any(|w| w.kind == Kind::Clock), "the left clock stays");
}

#[test]
fn an_old_frame_file_with_a_widget_list_still_gets_the_left_bar() {
    let cfg = Config::parse("[shell]\nkind = \"frame\"\n[bar]\nwidgets = [ { kind = \"clock\" } ]\n");
    let s = cfg.shell_settings();
    let kinds = |side: Side| s.edge(side).widgets.iter().map(|w| w.kind).collect::<Vec<_>>();
    assert_eq!(kinds(Side::Top), vec![Kind::Clock]);
    assert_eq!(kinds(Side::Left), vec![Kind::Logo, Kind::Workspaces, Kind::FocusedTitle, Kind::Tray, Kind::Clock, Kind::Status, Kind::Power]);
    // A list that names the left edge itself is the owner's word.
    let own = Config::parse("[shell]\nkind = \"frame\"\n[bar]\nwidgets = [ { kind = \"clock\", edge = \"left\" } ]\n").shell_settings();
    assert_eq!(own.edge(Side::Left).widgets.len(), 1);
}

#[test]
fn the_bar_layout_has_no_fixed_drawers_unless_the_file_turns_one_on() {
    let bar = Config::parse("[shell]\nkind = \"bar\"\n").shell_settings();
    assert!(bar.drawers.iter().all(|d| !d.on), "{:?}", bar.drawers);
    assert!(Config::parse("").shell_settings().drawers.iter().all(|d| !d.on));
    let on = Config::parse("[shell]\nkind = \"bar\"\nosd = true\n").shell_settings();
    assert_eq!(on.drawers.iter().map(|d| d.on).collect::<Vec<_>>(), vec![false, false, false, true, false, false]);
    // The Frame keeps its drawers on, and an old `[frame]` switch still turns one off there.
    let frame = Config::parse("[shell]\nkind = \"frame\"\n[frame]\nosd = false\n").shell_settings();
    assert_eq!(frame.drawers.iter().map(|d| d.on).collect::<Vec<_>>(), vec![true, true, true, false, true, true]);
}

#[test]
fn an_edit_of_an_edge_is_not_shadowed_by_the_old_key_it_was_read_from() {
    let text = "[bar]\nheight = 40\n[shell.top]\nthickness = 50\n[frame]\nbar-width = 70\nthickness = 12\n[shell.left]\nthickness = 80\n\
                [shell.right]\nthickness = 15\n[shell.bottom]\nthickness = 16\n[shell]\nkind = \"frame\"\ndashboard = false\n";
    let mut cfg = Config::parse(text);
    assert!(settings::edit(&mut cfg, "shell.top.thickness", &Value::Text("44".into())));
    assert!(settings::edit(&mut cfg, "shell.left.thickness", &Value::Text("66".into())));
    assert!(settings::edit(&mut cfg, "shell.right.thickness", &Value::Text("11".into())));
    assert!(settings::edit(&mut cfg, "shell.bottom.thickness", &Value::Text("11".into())));
    assert!(settings::edit(&mut cfg, "frame.dashboard", &Value::Flag(true)));
    let s = Config::parse(&settings::save(&cfg, text).unwrap()).shell_settings();
    assert_eq!(s.edge(Side::Top).thickness, Some(44.0));
    assert_eq!(s.edge(Side::Left).thickness, Some(66.0));
    assert_eq!((s.edge(Side::Right).thickness, s.edge(Side::Bottom).thickness), (Some(11.0), Some(11.0)));
    assert!(s.drawers[0].on);
}

#[test]
fn a_thickness_can_be_cleared_back_to_the_styles_own() {
    let text = "[bar]\nheight = 40\n[frame]\nbar-width = 72\nthickness = 14\n[shell.top]\nthickness = 50\n[shell]\nkind = \"frame\"\n";
    let mut cfg = Config::parse(text);
    for side in ["top", "left", "right"] {
        assert!(settings::edit(&mut cfg, &format!("shell.{side}.thickness"), &Value::Text(String::new())), "{side}");
    }
    let s = Config::parse(&settings::save(&cfg, text).unwrap()).shell_settings();
    assert_eq!((s.edge(Side::Top).thickness, s.edge(Side::Left).thickness, s.edge(Side::Right).thickness), (None, None, None));
    assert_eq!(s.edge(Side::Bottom).thickness, Some(14.0), "the bottom rim keeps its own");
}

#[test]
fn a_change_from_the_tab_writes_only_its_key_and_the_rest_is_byte_identical() {
    let text = "# my config\n[layout]\ngap = 12   # tight\n\n[shell]\nrounding = 20\n\n[shell.tokens]\ngap = 9\n";
    for (id, value, key) in [
        ("shell.top.state", Value::Chosen("off"), "state = \"off\""),
        ("shell.left.thickness", Value::Text("72".into()), "thickness = 72"),
        ("shell.dashboard-edge", Value::Chosen("left"), "dashboard-edge = \"left\""),
        ("shell.utilities", Value::Flag(true), "utilities = true"),
    ] {
        let mut cfg = Config::parse(text);
        assert!(settings::edit(&mut cfg, id, &value), "{id}");
        let out = settings::save(&cfg, text).unwrap();
        let (before, after): (Vec<&str>, Vec<&str>) = (text.lines().collect(), out.lines().collect());
        let added: Vec<&&str> = after.iter().filter(|l| !before.contains(l)).collect();
        assert!(before.iter().all(|l| after.contains(l)), "{id}: a line of the file was lost or changed:\n{out}");
        assert!(added.iter().any(|l| l.trim() == key), "{id}: {key} not written:\n{out}");
        assert!(added.len() <= 2, "{id}: only the key and at most its table header are new:\n{out}");
    }
}

// ---- one-shell ticket 09: a fixed drawer has a zone on its edge ----

#[test]
fn a_drawers_zone_reads_edits_and_saves_surgically_and_absent_is_centre() {
    let text = "[shell]\nkind = \"frame\"\nlauncher-zone = \"left\"\nsession-zone = \"nowhere\"\n";
    let cfg = Config::parse(text);
    let d = cfg.shell_settings().drawers;
    assert_eq!((d[1].zone, d[0].zone, d[2].zone), (Zone::Left, Zone::Center, Zone::Center));
    assert_eq!(ignored(&cfg), vec!["shell.session-zone"]);
    let mut cfg = Config::parse("[shell]\nkind = \"frame\"\n");
    assert!(settings::edit(&mut cfg, "shell.osd-zone", &Value::Chosen("right")));
    assert!(!settings::edit(&mut cfg, "shell.osd-zone", &Value::Chosen("middle")));
    let out = settings::save(&cfg, "[shell]\nkind = \"frame\"\n").unwrap();
    assert!(out.contains("osd-zone = \"right\"") && !out.contains("launcher-zone"), "{out}");
    assert_eq!(Config::parse(&out).shell_settings().drawers[3].zone, Zone::Right);
}

#[test]
fn placing_a_drawer_on_an_off_edge_makes_it_a_rim_and_removing_it_turns_it_off() {
    use niriwin::model::drawers::Kind as D;
    use niriwin::model::shell_config::WidgetEdit::{PlaceDrawer, RemoveDrawer};
    let mut cfg = Config::parse("[shell]\nkind = \"bar\"\n");
    assert_eq!(states(&cfg)[Side::Bottom as usize], Off);
    assert!(shell_config::edit_widgets(&mut cfg, &PlaceDrawer { drawer: D::Launcher, edge: Side::Bottom, zone: Zone::Left }));
    let s = cfg.shell_settings();
    assert_eq!((s.drawers[1].on, s.drawers[1].edge, s.drawers[1].zone), (true, Side::Bottom, Zone::Left));
    assert_eq!(s.edge(Side::Bottom).state, Rim);
    assert!(shell_config::edit_widgets(&mut cfg, &RemoveDrawer(D::Launcher)));
    assert!(!cfg.shell_settings().drawers[1].on);
    assert!(!shell_config::edit_widgets(&mut cfg, &RemoveDrawer(D::Media)), "not a fixed drawer");
}
