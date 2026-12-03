//! **The code-review fix pass** (widget-looks ticket 15): the model's side of each item.

use niriwin::model::bar_widgets::Kind;
use niriwin::model::config::Config;
use niriwin::model::settings::save;
use niriwin::model::shell_config::Side;

#[test]
fn an_old_bar_taller_than_the_new_range_is_clamped_and_reads_back() {
    let text = "[bar]\nheight = 150\n";
    let cfg = Config::parse(text);
    assert_eq!(cfg.shell_file.thickness[Side::Top as usize], Some(120.0));
    let saved = save(&cfg, text).unwrap();
    let back = Config::parse(&saved);
    assert_eq!(back.diagnostics, Vec::new(), "{saved}");
    assert_eq!(back.shell_file.thickness[Side::Top as usize], Some(120.0));
}

#[test]
fn a_shelf_on_an_off_edge_is_not_placed() {
    let file = |state| format!("[bar]
widgets = []
[shell.bottom]
state = \"{state}\"
widgets = [ {{ kind = \"shelf\" }} ]
");
    assert!(!Config::parse(&file("off")).shell_settings().placed(Kind::Shelf));
    assert!(Config::parse(&file("band")).shell_settings().placed(Kind::Shelf));
}

#[test]
fn a_tray_popouts_widget_is_the_first_tray_on_an_edge_that_is_on() {
    let cfg = Config::parse("[shell]\nkind = \"frame\"\n");
    let s = cfg.shell_settings();
    let at = s.popout_tray().expect("the Frame has a tray");
    assert_eq!(s.flat()[at].kind, Kind::Tray);
}
