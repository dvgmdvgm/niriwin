//! **A drawer's trigger in the Shell preview** (shell-taskbar ticket 12): the selected hover drawer's
//! trigger is outlined on its edge, the inspector edits it (choice, px fields, handles on the outline)
//! and the hover delays, all through the edit door.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::{self, Value};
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

fn find(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(role))
        .unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"))
}

fn has(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> bool {
    ElementHandle::find_by_accessible_label(ui, label).any(|e| e.accessible_role() == Some(role))
}

fn showing(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &Session::new(cfg).snapshot(cfg));
}

/// The dashboard drawer on, selected on the page; its label.
fn selected(cfg: &mut Config) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>, String) {
    let (ui, said) = window();
    cfg.shell_file.drawer_on[0] = Some(true);
    showing(&ui, cfg);
    let label = ui.get_drawers().row_data(0).unwrap().label.to_string();
    find(&ui, &format!("{label} drawer"), AccessibleRole::Button).invoke_accessible_default_action();
    (ui, said, label)
}

#[test]
fn selecting_the_dashboard_outlines_its_trigger_and_area_shows_offset_and_length_fields() {
    let mut cfg = Config::default();
    let (ui, said, label) = selected(&mut cfg);
    assert!(has(&ui, &format!("{label} trigger"), AccessibleRole::Groupbox), "the trigger is outlined");
    assert!(!has(&ui, "Trigger offset", AccessibleRole::TextInput), "span needs no px fields");
    find(&ui, "Trigger", AccessibleRole::Combobox).set_accessible_value("area");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.dashboard-trigger", Value::Chosen("area"))));
    cfg.shell_file.drawer_trigger[0] = Some(niriwin::model::shell_config::Trigger::Area);
    cfg.shell_file.drawer_trigger_area[0] = Some((100.0, 400.0));
    showing(&ui, &cfg);
    assert_eq!(find(&ui, "Trigger offset", AccessibleRole::TextInput).accessible_value().as_deref(), Some("100"));
    assert_eq!(find(&ui, "Trigger length", AccessibleRole::TextInput).accessible_value().as_deref(), Some("400"));
}

fn area() -> Config {
    let mut cfg = Config::default();
    cfg.shell_file.drawer_trigger[0] = Some(niriwin::model::shell_config::Trigger::Area);
    cfg.shell_file.drawer_trigger_area[0] = Some((100.0, 400.0));
    cfg
}

#[test]
fn dragging_an_area_handle_and_typing_a_value_send_the_same_edit() {
    let mut cfg = area();
    let (ui, said, label) = selected(&mut cfg);
    find(&ui, "Trigger length", AccessibleRole::TextInput).set_accessible_value("500");
    let typed = said.borrow().last().cloned();
    assert_eq!(typed, Some(Intent::Edit("shell.dashboard-trigger-area", Value::Text("[100, 500]".into()))));
    // The end handle, pulled 100 logical px of the monitor to the right.
    let handle = find(&ui, &format!("{label} trigger end"), AccessibleRole::Slider);
    let pull = 100.0 * find(&ui, "Monitor mock", AccessibleRole::Image).size().width / 1920.0;
    let (at, size) = (handle.absolute_position(), handle.size());
    let (x, y) = (at.x + size.width / 2.0, at.y + size.height / 2.0);
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x, y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x + pull, y) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x + pull, y), button: Left });
    let Some(Intent::Edit("shell.dashboard-trigger-area", Value::Text(t))) = said.borrow().last().cloned() else {
        panic!("no area edit: {:?}", said.borrow());
    };
    let n: Vec<i32> = t.trim_matches(['[', ']']).split(", ").map(|n| n.parse().unwrap()).collect();
    assert_eq!(n[0], 100, "{t}");
    assert!((495..=505).contains(&n[1]), "{t}");
}

#[test]
fn the_shells_hover_delay_and_a_drawers_override_send_their_edits() {
    let mut cfg = Config::default();
    let (ui, said, _) = selected(&mut cfg);
    find(&ui, "Drawer hover delay", AccessibleRole::TextInput).set_accessible_value("80");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.dashboard-hover-delay", Value::Text("80".into()))));
    // The shell's own is a behaviour of the whole, on the page.
    ui.set_studio(false);
    ui.set_shell_part(2);
    assert_eq!(find(&ui, "Hover delay", AccessibleRole::TextInput).accessible_value().as_deref(), Some("150"));
    find(&ui, "Hover delay", AccessibleRole::TextInput).set_accessible_value("200");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.hover-delay", Value::Text("200".into()))));
}

#[test]
fn a_blank_drawer_delay_goes_back_to_the_shells() {
    let mut cfg = Config::default();
    assert!(settings::edit(&mut cfg, "shell.dashboard-hover-delay", &Value::Text("80".into())));
    assert_eq!(cfg.shell_settings().drawers[0].hover_delay, Some(80.0));
    assert!(settings::edit(&mut cfg, "shell.dashboard-hover-delay", &Value::Text("".into())));
    assert_eq!(cfg.shell_settings().drawers[0].hover_delay, None);
}
