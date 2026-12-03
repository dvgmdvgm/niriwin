//! **The Overview zoom preview and the Content drag hold ring** (`.scratch/configurator-sidebar`,
//! ticket 10), driven headless: each preview reports its slider's value as its accessible value
//! while the slider is still being dragged.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::ComponentHandle;

const OVERVIEW: i32 = 4;
const INPUT: i32 = 8;

fn window(tab: i32) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(tab);
    show(&ui, &snapshot(&Config::default()));
    (ui, said)
}

fn snapshot(cfg: &Config) -> Snapshot {
    Session::new(cfg).snapshot(cfg)
}

fn one(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(role))
        .unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"))
}

/// Press at `from`, move to `to`, and leave the pointer down; returns the window to release on.
fn drag(ui: &ConfigWindow, slider: &ElementHandle, from: f32, to: f32) -> (f32, f32) {
    let (at, size) = (slider.absolute_position(), slider.size());
    let y = at.y + size.height / 2.0;
    let x = |f: f32| at.x + 8.0 + (size.width - 16.0) * f;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: slint::LogicalPosition::new(x(from), y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x(to), y) });
    (x(to), y)
}

fn release(ui: &ConfigWindow, (x, y): (f32, f32)) {
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: slint::LogicalPosition::new(x, y), button: Left });
}

#[test]
fn the_zoom_preview_follows_the_zoom_slider_during_a_drag() {
    let (ui, _) = window(OVERVIEW);
    let preview = one(&ui, "Overview zoom preview", AccessibleRole::Text);
    let slider = one(&ui, "Overview zoom", AccessibleRole::Slider);
    assert_eq!(preview.accessible_value().as_deref(), slider.accessible_value().as_deref());
    let held = drag(&ui, &slider, 0.2, 0.5);
    let mid = slider.accessible_value().unwrap();
    assert_eq!(preview.accessible_value().as_deref(), Some(mid.as_str()), "before release");
    release(&ui, held);
}

#[test]
fn the_hold_ring_follows_the_hold_time_slider_and_fills_on_release() {
    let (ui, _) = window(INPUT);
    let ring = one(&ui, "Hold ring", AccessibleRole::Text);
    let slider = one(&ui, "Hold time", AccessibleRole::Slider);
    assert_eq!(ring.accessible_description().as_deref(), Some("empty"));
    let held = drag(&ui, &slider, 0.2, 0.6);
    let mid = slider.accessible_value().unwrap();
    assert_eq!(ring.accessible_value().as_deref(), Some(mid.as_str()), "before release");
    assert_eq!(ring.accessible_description().as_deref(), Some("empty"), "not filling mid-drag");
    release(&ui, held);
    assert_eq!(ring.accessible_description().as_deref(), Some("filling"));
}

#[test]
fn the_hold_ring_stops_when_reduced_motion_turns_on_mid_fill() {
    let (ui, _) = window(INPUT);
    let ring = one(&ui, "Hold ring", AccessibleRole::Text);
    let slider = one(&ui, "Hold time", AccessibleRole::Slider);
    let held = drag(&ui, &slider, 0.2, 0.6);
    release(&ui, held);
    assert_eq!(ring.accessible_description().as_deref(), Some("filling"));
    show(&ui, &Snapshot { reduced_motion: true, ..snapshot(&Config::default()) });
    slint::platform::update_timers_and_animations();
    assert_eq!(ring.accessible_description().as_deref(), Some("empty"));
}

#[test]
fn under_reduced_motion_the_hold_ring_does_not_fill() {
    let (ui, _) = window(INPUT);
    show(&ui, &Snapshot { reduced_motion: true, ..snapshot(&Config::default()) });
    let ring = one(&ui, "Hold ring", AccessibleRole::Text);
    let slider = one(&ui, "Hold time", AccessibleRole::Slider);
    let held = drag(&ui, &slider, 0.2, 0.6);
    release(&ui, held);
    assert_eq!(ring.accessible_description().as_deref(), Some("empty"));
}
