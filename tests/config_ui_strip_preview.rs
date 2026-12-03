//! **The Layout section's strip preview** (configurator-sidebar ticket 08), driven headless:
//! it reports its numbers as its accessible value, and they follow a slider while the pointer
//! is still down.

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::Session;
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

const LAYOUT: i32 = 1;

fn preview(ui: &ConfigWindow) -> String {
    let all: Vec<_> = ElementHandle::find_by_accessible_label(ui, "Strip preview").collect();
    assert!(!all.is_empty(), "no strip preview on Layout");
    all[0].accessible_value().expect("the preview reports its numbers").to_string()
}

#[test]
fn the_strip_preview_follows_a_gap_drag_before_release() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    wire(&ui, |_| {});
    ui.set_tab(LAYOUT);
    let cfg = Config::default();
    show(&ui, &Session::new(&cfg).snapshot(&cfg));

    let before = preview(&ui);
    let slider = ElementHandle::find_by_accessible_label(&ui, "Gap between columns")
        .find(|e| e.accessible_role() == Some(AccessibleRole::Slider))
        .expect("the gap slider");
    let (at, size) = (slider.absolute_position(), slider.size());
    let y = at.y + size.height / 2.0;
    let x = |f: f32| at.x + 8.0 + (size.width - 16.0) * f;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x(0.1), y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x(0.9), y) });
    // Still held: nothing released, no snapshot came back.
    let during = preview(&ui);
    assert_ne!(before, during);
    assert!(during.contains("gap 58"), "{during}");
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x(0.9), y), button: Left });
}
