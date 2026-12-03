//! **The Shelf section's preview** (configurator-sidebar ticket 11), driven headless: it reports
//! the chosen button and whether a hold opens the shelf as its accessible value.

use i_slint_backend_testing::ElementHandle;
use niriwin::model::config::Config;
use niriwin::model::configurator::Session;
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::ComponentHandle;

const SHELF: i32 = 7;

fn window() -> ConfigWindow {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    wire(&ui, |_| {});
    ui.set_tab(SHELF);
    let cfg = Config::default();
    show(&ui, &Session::new(&cfg).snapshot(&cfg));
    ui
}

fn preview(ui: &ConfigWindow) -> String {
    let all: Vec<_> = ElementHandle::find_by_accessible_label(ui, "Shelf preview").collect();
    assert!(!all.is_empty(), "no shelf preview on Shelf");
    all[0].accessible_value().expect("the preview reports its state").to_string()
}

#[test]
fn the_shelf_preview_follows_the_shelf_button() {
    let ui = window();
    ui.set_shelf_button(2);
    let before = preview(&ui);
    ui.set_shelf_button(0);
    let after = preview(&ui);
    assert_ne!(before, after);
    assert!(after.contains("workspaces"), "{after}");
}

#[test]
fn open_on_hold_is_the_first_shelf_knob_and_the_preview_follows_it() {
    use slint::Model;
    let ui = window();
    assert_eq!(ui.get_shelf_knobs().row_data(0).expect("a shelf knob").key, "shelf.open-on-hold");
    let before = preview(&ui);
    let mut k = ui.get_shelf_knobs().row_data(0).unwrap();
    k.checked = !k.checked;
    ui.get_shelf_knobs().set_row_data(0, k);
    assert_ne!(before, preview(&ui));
}
