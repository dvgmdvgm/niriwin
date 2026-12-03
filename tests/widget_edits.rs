//! **Widget-list edits through the edit door** (`widget-looks/10`): each is a value, a pure
//! edit of `Config`, written to the file and read back; Cancel undoes it.

use niriwin::model::bar_style::TokenVal;
use niriwin::model::bar_widgets::{Kind, Widget, Zone};
use niriwin::model::config::Config;
use niriwin::model::settings::{self, edit, save, Value};
use niriwin::model::shell_config::{Side, WidgetEdit, WIDGETS};

fn door(cfg: &mut Config, op: WidgetEdit) -> bool {
    edit(cfg, WIDGETS, &Value::Widget(op))
}

fn on(cfg: &Config, side: Side) -> Vec<Widget> {
    cfg.shell_settings().edge(side).widgets.clone()
}

/// The config as the file has it after a save and a read.
fn round(cfg: &Config) -> Config {
    let back = Config::parse(&save(cfg, "").unwrap());
    assert_eq!(back.diagnostics, Vec::new());
    back
}

fn tuned() -> Config {
    // top: workspaces (index 0) .. clock; the tuned workspaces carry an override, a count and a filter.
    let mut cfg = Config::default();
    assert!(door(&mut cfg, WidgetEdit::SetOverride { index: 0, token: "active", value: TokenVal::Word("underline") }));
    cfg
}

#[test]
fn an_override_is_written_and_read_back() {
    let back = round(&tuned());
    let w = &on(&back, Side::Top)[0];
    assert_eq!(w.kind, Kind::Workspaces);
    assert_eq!(w.look.get("active"), Some(&TokenVal::Word("underline")));
}

#[test]
fn a_moved_widget_keeps_its_settings_across_edges() {
    let mut cfg = tuned();
    cfg.bar_widgets = Some(on(&cfg, Side::Top).into_iter().map(|mut w| {
        if w.kind == Kind::Workspaces {
            w.workspaces = Some(7);
            w.monitors = niriwin::model::bar_widgets::Monitors::Primary;
        }
        w
    }).collect());
    let before = on(&cfg, Side::Top)[0].clone();
    assert!(door(&mut cfg, WidgetEdit::Move { index: 0, edge: Side::Left, zone: Zone::Center, position: None }));
    for c in [cfg.clone(), round(&cfg)] {
        let moved = on(&c, Side::Left).into_iter().find(|w| w.kind == Kind::Workspaces).expect("on the left");
        assert_eq!(moved, Widget { edge: Side::Left, zone: Zone::Center, ..before.clone() });
        assert!(on(&c, Side::Top).iter().all(|w| w.kind != Kind::Workspaces));
    }
}

#[test]
fn insert_and_remove_change_the_list() {
    let mut cfg = Config::default();
    let n = on(&cfg, Side::Bottom).len();
    assert!(door(&mut cfg, WidgetEdit::Insert { kind: Kind::Media, edge: Side::Bottom, zone: Zone::Right, position: None }));
    assert_eq!(round(&cfg).shell_settings().edge(Side::Bottom).widgets.iter().map(|w| w.kind).collect::<Vec<_>>(), vec![Kind::Media]);
    assert_eq!(n, 0);
    let top = on(&cfg, Side::Top).len();
    assert!(door(&mut cfg, WidgetEdit::Remove(0)));
    assert_eq!(on(&cfg, Side::Top).len(), top - 1);
    assert!(!door(&mut cfg, WidgetEdit::Remove(99)));
}

#[test]
fn a_value_the_widget_does_not_take_is_refused() {
    let mut cfg = Config::default();
    // Not overridable.
    assert!(!door(&mut cfg, WidgetEdit::SetOverride { index: 0, token: "opacity", value: TokenVal::Num(1) }));
    assert!(!door(&mut cfg, WidgetEdit::SetOverride { index: 0, token: "active", value: TokenVal::Num(1) }));
}

#[test]
fn a_preset_leaves_overrides_alone_and_reset_widgets_clears_them() {
    let mut cfg = tuned();
    assert!(edit(&mut cfg, "bar.preset", &Value::Chosen("amber")));
    let w = &on(&cfg, Side::Top)[0];
    assert_eq!(w.look.get("active"), Some(&TokenVal::Word("underline")));
    assert!(door(&mut cfg, WidgetEdit::ResetAll));
    for c in [cfg.clone(), round(&cfg)] {
        let w = &on(&c, Side::Top)[0];
        assert!(w.look.is_empty());
    }
}

#[test]
fn reset_widget_and_clear_override_touch_one_widget() {
    let mut cfg = tuned();
    assert!(door(&mut cfg, WidgetEdit::SetOverride { index: 1, token: "lowercase", value: TokenVal::Flag(true) }));
    assert!(door(&mut cfg, WidgetEdit::ClearOverride { index: 0, token: "active" }));
    assert!(on(&cfg, Side::Top)[0].look.is_empty());
    assert!(door(&mut cfg, WidgetEdit::Reset(0)));
    assert!(on(&cfg, Side::Top)[0].look.is_empty());
    assert_eq!(on(&cfg, Side::Top)[1].look.get("lowercase"), Some(&TokenVal::Flag(true)));
}

#[test]
fn cancel_restores_the_saved_config() {
    let saved = tuned();
    for op in [
        WidgetEdit::Move { index: 0, edge: Side::Right, zone: Zone::Left, position: None },
        WidgetEdit::Remove(0),
        WidgetEdit::ResetAll,
        WidgetEdit::Reset(0),
    ] {
        let mut cfg = saved.clone();
        assert!(door(&mut cfg, op));
        assert!(edit(&mut cfg, settings::CANCEL, &Value::Whole(Box::new(saved.clone()))));
        assert_eq!(cfg.shell_settings(), saved.shell_settings());
        assert_eq!(cfg.shell_file, saved.shell_file);
    }
}

#[test]
fn a_count_and_a_tray_mode_belong_to_their_kind() {
    use niriwin::model::tray_place::Mode;
    let mut cfg = Config::default();
    assert!(door(&mut cfg, WidgetEdit::SetCount { index: 0, count: 7 }));
    assert_eq!(on(&cfg, Side::Top)[0].workspaces, Some(7));
    assert!(!door(&mut cfg, WidgetEdit::SetCount { index: 0, count: 11 }));
    let clock = on(&cfg, Side::Top).iter().position(|w| w.kind == Kind::Clock).unwrap();
    assert!(!door(&mut cfg, WidgetEdit::SetCount { index: clock, count: 3 }));
    assert!(!door(&mut cfg, WidgetEdit::SetTrayMode { index: clock, mode: Mode::Pinned }));
}

#[test]
fn a_panel_open_mode_is_set_saved_and_absent_means_the_kinds_default() {
    use niriwin::model::bar_widgets::Open;
    let mut cfg = Config::default();
    assert!(door(&mut cfg, WidgetEdit::Insert { kind: Kind::Clock, edge: Side::Top, zone: Zone::Right, position: None }));
    let clock = on(&cfg, Side::Top).iter().position(|w| w.kind == Kind::Clock).unwrap();
    assert_eq!(on(&cfg, Side::Top)[clock].open_mode(), Open::Click);
    assert_eq!(Kind::Tray.default_open(), Open::Hover);
    assert!(door(&mut cfg, WidgetEdit::SetOpen { index: clock, open: Open::Hover }));
    assert_eq!(on(&round(&cfg), Side::Top)[clock].open, Some(Open::Hover));
    assert!(!door(&mut cfg, WidgetEdit::SetOpen { index: 99, open: Open::Hover }));
    let bad = Config::parse("[shell.top]\nwidgets = [ { kind = \"clock\", open = \"sideways\" } ]");
    assert!(!bad.diagnostics.is_empty());
}
