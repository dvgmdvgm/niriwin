//! Unified-shell ticket 13: the tray is an ordinary widget. The taskbar rule over a config, the
//! side Explorer's taskbar sits on. (The icons' drawing is `tests/shell_popouts.rs`'s, on the Amber painter.)

use niriwin::model::config::Config;
use niriwin::model::shell_config::Side;
use niriwin::model::shell_layout::taskbar_side;

const TRAY_LEFT: &str = "[shell]\nkind = \"custom\"\n[shell.left]\nstate = \"band\"\nwidgets = [ { kind = \"tray\" } ]\n";
const BAR_PLAIN: &str = "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nwidgets = [ { kind = \"clock\" } ]\n";

#[test]
fn the_tray_is_placed_only_while_a_widget_of_an_edge_that_is_on_says_so() {
    assert!(Config::parse(TRAY_LEFT).tray_placed());
    assert!(!Config::parse(BAR_PLAIN).tray_placed());
    let off = "[shell]\nkind = \"custom\"\n[shell.left]\nstate = \"off\"\nwidgets = [ { kind = \"tray\" } ]\n";
    assert!(!Config::parse(off).tray_placed());
}

#[test]
fn the_taskbar_is_hidden_by_the_tray_or_an_edge_on_its_side_unless_the_file_says_so() {
    assert!(Config::parse(TRAY_LEFT).taskbar_hidden(Side::Bottom));
    assert!(!Config::parse(BAR_PLAIN).taskbar_hidden(Side::Bottom));
    assert!(Config::parse(BAR_PLAIN).taskbar_hidden(Side::Top));
    let kept = format!("{TRAY_LEFT}[frame]\nhide-taskbar = false\n");
    assert!(!Config::parse(&kept).taskbar_hidden(Side::Bottom), "explicit false wins over the tray");
    let forced = format!("{BAR_PLAIN}[frame]\nhide-taskbar = true\n");
    assert!(Config::parse(&forced).taskbar_hidden(Side::Bottom), "explicit true wins over nothing placed");
}

#[test]
fn an_explicit_true_set_in_the_configurator_survives_a_save_and_a_reload() {
    use niriwin::model::settings::{self, Value};
    let mut cfg = Config::parse(BAR_PLAIN);
    assert!(!cfg.taskbar_hidden(Side::Bottom));
    assert!(settings::edit(&mut cfg, "frame.hide-taskbar", &Value::Flag(true)));
    let text = settings::save(&cfg, BAR_PLAIN).expect("the file parses");
    assert!(text.contains("hide-taskbar = true"), "{text}");
    assert!(Config::parse(&text).taskbar_hidden(Side::Bottom), "the reloaded file still hides it");
}

#[test]
fn the_taskbar_side_is_read_off_its_rectangle() {
    let mon = (0, 0, 1920, 1080);
    assert_eq!(taskbar_side((0, 1040, 1920, 1080), mon), Side::Bottom);
    assert_eq!(taskbar_side((0, 0, 1920, 40), mon), Side::Top);
    assert_eq!(taskbar_side((0, 0, 60, 1080), mon), Side::Left);
    assert_eq!(taskbar_side((1860, 0, 1920, 1080), mon), Side::Right);
}
