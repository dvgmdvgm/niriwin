//! **The `hide-taskbar` warning** (shell-taskbar ticket 20), driven headless: with the taskbar
//! hidden and no Tasks widget placed the Behaviour card warns, and its action adds one.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::bar_widgets::{Kind, Zone};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::{self, Value};
use niriwin::model::shell_config::{EdgeState, Side, WidgetEdit, WIDGETS};
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::ComponentHandle;

const ADD: &str = "Add Tasks widget";

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(6);
    ui.set_shell_part(2);
    (ui, said)
}

fn showing(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &Session::new(cfg).snapshot(cfg));
}

fn button(ui: &ConfigWindow) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, ADD).find(|e| e.accessible_role() == Some(AccessibleRole::Button))
}

fn hiding(on: bool) -> Config {
    let mut cfg = Config::default();
    assert!(settings::edit(&mut cfg, "frame.hide-taskbar", &Value::Flag(on)));
    cfg
}

#[test]
fn the_warning_shows_only_while_the_taskbar_is_hidden_and_no_tasks_widget_is_placed() {
    let (ui, _) = window();
    showing(&ui, &hiding(true));
    assert!(button(&ui).is_some());

    showing(&ui, &hiding(false));
    assert!(button(&ui).is_none());

    let mut cfg = hiding(true);
    cfg.shell_file.state[Side::Bottom as usize] = Some(EdgeState::Band);
    let op = WidgetEdit::Insert { kind: Kind::Tasks, edge: Side::Bottom, zone: Zone::Center, position: None };
    assert!(settings::edit(&mut cfg, WIDGETS, &Value::Widget(op)));
    showing(&ui, &cfg);
    assert!(button(&ui).is_none());
}

#[test]
fn the_action_adds_a_tasks_widget_at_bottom_centre_and_makes_an_off_edge_a_band() {
    let (ui, said) = window();
    let mut cfg = hiding(true);
    cfg.shell_file.state[Side::Bottom as usize] = Some(EdgeState::Off);
    showing(&ui, &cfg);
    button(&ui).expect("the action").invoke_accessible_default_action();
    let Some(Intent::EditAll(ops)) = said.borrow().last().cloned() else { panic!("{:?}", said.borrow().last()) };
    assert_eq!(ops[0], ("shell.bottom.state", Value::Chosen("band")));
    let want = WidgetEdit::Insert { kind: Kind::Tasks, edge: Side::Bottom, zone: Zone::Center, position: None };
    assert_eq!(ops[1], (WIDGETS, Value::Widget(want)));
}
