//! **The zone binding editor** (shell-taskbar ticket 11): clicking the empty part of an edge's zone
//! in the preview selects it and shows its five bindings; every change is an edit through the one
//! door, a reset puts the default back. Driven headless.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::{self, Value};
use niriwin::model::shell_config::{EdgeState, Side};
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model};

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    thread_local!(static INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !INIT.replace(true) {
        i_slint_backend_testing::init_no_event_loop();
    }
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(6);
    ui.set_studio(true);
    (ui, said)
}

/// The top edge in `state` with no widgets, the preview shown, and a click at the right third of
/// its strip.
fn click_top_right(state: EdgeState) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.shell_file.state[Side::Top as usize] = Some(state);
    cfg.shell_file.thickness[Side::Top as usize] = Some(40.0);
    cfg.shell_file.widgets[Side::Top as usize] = Some(vec![]);
    show(&ui, &Session::new(&cfg).snapshot(&cfg));
    let mock = ElementHandle::find_by_accessible_label(&ui, "Monitor mock").find(|e| e.accessible_role() == Some(AccessibleRole::Image)).unwrap();
    let (p, s) = (mock.absolute_position(), mock.size());
    slint::platform::update_timers_and_animations();
    let (x, y) = (p.x + s.width * 0.9, p.y + 3.0);
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x, y), button: Left });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x, y), button: Left });
    (ui, said)
}

fn options(ui: &ConfigWindow) -> Vec<String> {
    ui.get_zone_action_options().iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_empty_right_zone_of_the_top_band_shows_its_bindings_with_the_volume_defaults() {
    let (ui, _) = click_top_right(EdgeState::Band);
    assert_eq!(ui.get_zone_title().as_str(), "Top edge · right");
    let (opts, rows) = (options(&ui), ui.get_zone_rows());
    assert_eq!(rows.row_count(), 5);
    let up = rows.row_data(3).unwrap();
    assert_eq!(opts[up.current as usize], "volume-up");
    assert_eq!(up.note.as_str(), "Default: volume-up");
    assert!(!up.own);
    assert_eq!(rows.row_data(2).unwrap().current, 0);
}

#[test]
fn middle_bound_to_toggle_mute_is_a_zone_edit_and_reset_puts_the_default_back() {
    let (ui, said) = click_top_right(EdgeState::Band);
    ui.invoke_zone_field(2, "toggle-mute".into());
    let mut cfg = Config::default();
    let last = said.borrow().last().cloned();
    let Some(Intent::Edit(id, Value::Text(t))) = last else { panic!("{:?}", said.borrow()) };
    assert_eq!((id, t.as_str()), ("shell.top.right-middle", "toggle-mute"));
    assert!(settings::edit(&mut cfg, id, &Value::Text(t)));
    ui.invoke_zone_field(3, "brightness-up".into());
    ui.invoke_zone_reset(3);
    let last = said.borrow().last().cloned();
    let Some(Intent::Edit(id, Value::Text(t))) = last else { panic!("{:?}", said.borrow()) };
    assert_eq!((id, t.as_str()), ("shell.top.right-wheel-up", "volume-up"));
    assert!(settings::edit(&mut cfg, id, &Value::Text(t)));
    let out = settings::save(&cfg, "[shell]\nkind = \"frame\"\n").unwrap();
    assert!(out.contains("right-middle = \"toggle-mute\"") && !out.contains("wheel-up"), "{out}");
}

#[test]
fn a_rims_zone_is_selectable_the_same_way() {
    let (ui, _) = click_top_right(EdgeState::Rim);
    assert_eq!(ui.get_zone_title().as_str(), "Top edge · right");
}

#[test]
fn a_zone_is_selected_by_its_accessible_default_action_too() {
    let (ui, _) = window();
    let mut cfg = Config::default();
    cfg.shell_file.state[Side::Top as usize] = Some(EdgeState::Band);
    cfg.shell_file.widgets[Side::Top as usize] = Some(vec![]);
    show(&ui, &Session::new(&cfg).snapshot(&cfg));
    let zone = ElementHandle::find_by_accessible_label(&ui, "Top edge right zone").find(|e| e.accessible_role() == Some(AccessibleRole::Button)).expect("a zone button");
    zone.invoke_accessible_default_action();
    assert_eq!(ui.get_zone_title().as_str(), "Top edge · right");
}
