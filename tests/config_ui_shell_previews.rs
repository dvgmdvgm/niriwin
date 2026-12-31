//! **The Shell section's previews** (configurator-sidebar ticket 12), driven headless: the
//! frame sketch and the mini bar report what they draw as their accessible value; the mini bar follows a
//! slider while the pointer is still down; a bar preset
//! tile hovered says the preview intent and, left, its end.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::PresetAxis;
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

const SHELL: i32 = 6;

fn window(tab: i32, cfg: &Config) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(tab);
    ui.set_shell_part(1);
    show(&ui, &Session::new(cfg).snapshot(cfg));
    (ui, said)
}

fn by_label(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(role))
        .unwrap_or_else(|| panic!("no {label}"))
}

fn value(ui: &ConfigWindow, label: &str) -> String {
    by_label(ui, label, AccessibleRole::Image).accessible_value().expect("it reports what it draws").to_string()
}

/// Press the slider at a tenth of its run, move to nine tenths, and leave the pointer down.
fn drag(ui: &ConfigWindow, label: &str) -> ElementHandle {
    let slider = by_label(ui, label, AccessibleRole::Slider);
    let (at, size) = (slider.absolute_position(), slider.size());
    let y = at.y + size.height / 2.0;
    let x = |f: f32| at.x + 8.0 + (size.width - 16.0) * f;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x(0.1), y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x(0.9), y) });
    slider
}

#[test]
fn the_mini_bar_follows_a_corner_radius_drag_before_release() {
    let (ui, _) = window(SHELL, &Config::default());
    let before = value(&ui, "Mini bar");
    let slider = drag(&ui, "Bar corner rounding");
    let during = value(&ui, "Mini bar");
    assert_ne!(before, during);
    let now = slider.accessible_value().unwrap();
    assert!(during.contains(&format!("radius {now} px")), "{during} vs {now}");
}

#[test]
fn hovering_a_bar_preset_tile_says_preview_and_leaving_says_its_end() {
    let (ui, said) = window(SHELL, &Config::default());
    let tile = by_label(&ui, "A — Amber Native", AccessibleRole::RadioButton);
    let (at, size) = (tile.absolute_position(), tile.size());
    let point = |x: f32, y: f32| {
        ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y) });
        slint::platform::update_timers_and_animations();
    };
    point(at.x + size.width / 2.0, at.y + size.height / 2.0);
    assert_eq!(said.borrow().last(), Some(&Intent::PreviewPreset(Some((PresetAxis::Bar, 0)))));
    point(1.0, 1.0);
    assert_eq!(said.borrow().last(), Some(&Intent::PreviewPreset(None)));

    // The model half: the surfaces wear the board, and nothing is edited.
    let live = Config::default();
    let mut session = Session::new(&live);
    session.apply(&mut live.clone(), &Intent::PreviewPreset(Some((PresetAxis::Bar, 0))));
    assert_eq!(session.shown(&live).bar_preset.word(), "amber");
    assert_eq!(live.bar_preset.word(), "amber");
}
