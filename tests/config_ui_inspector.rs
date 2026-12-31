//! **The inspector and the Style card** (one-shell ticket 18), driven headless: the widget's preview
//! and the bar strip are the shell painter's pictures (drawn here through a real device, as
//! `tests/config_ui_shell_mock.rs` does), and a slot row lights its button on the mouse diagram.

use std::rc::Rc;

use i_slint_backend_testing::ElementHandle;
use niriwin::model::bar_style::TokenVal;
use niriwin::model::bar_widgets::Kind;
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::{self, Value};
use niriwin::model::shell_config::{WidgetEdit, WIDGETS};
use niriwin::shell::config_ui::{set_mock_painter, set_preview_image, show, wire, ConfigWindow};
use slint::platform::WindowEvent;
use slint::{ComponentHandle, LogicalPosition};

/// The painter's state is the program's: one test draws at a time.
use crate::PROGRAM as ONE;

fn window() -> ConfigWindow {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    wire(&ui, |_: Intent| {});
    ui.set_tab(6);
    ui.set_studio(true);
    ui
}

fn showing(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &Session::new(cfg).snapshot(cfg));
}

fn pixels(image: slint::Image) -> Vec<u8> {
    image.to_rgba8_premultiplied().map(|b| b.as_bytes().to_vec()).unwrap_or_default()
}

fn painted_window() -> (ConfigWindow, Rc<niriwin::shell::gpu::Gpu>) {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = Rc::new(niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("this needs a hardware Direct3D device"));
    let ui = window();
    let painter_gpu = gpu.clone();
    set_mock_painter(Box::new(move |ui, request| {
        let px = niriwin::shell::mock::paint(&painter_gpu.kit, &request).expect("a picture");
        set_preview_image(ui, request.target, request.w, request.h, &px);
    }));
    (ui, gpu)
}

#[test]
fn the_inspectors_preview_changes_when_a_token_changes() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (ui, _gpu) = painted_window();
    let mut cfg = Config::default();
    let at = cfg.widgets().iter().position(|w| w.kind == Kind::Workspaces).expect("a Workspaces widget");
    showing(&ui, &cfg);
    ui.invoke_widget_pick(at as i32);
    let before = pixels(ui.get_widget_picture());
    assert!(before.iter().any(|b| *b != 0), "the painter drew the widget");
    let op = WidgetEdit::SetOverride { index: at, token: "active", value: TokenVal::Word("underline") };
    assert!(settings::edit(&mut cfg, WIDGETS, &Value::Widget(op)));
    showing(&ui, &cfg);
    assert_ne!(before, pixels(ui.get_widget_picture()), "an own active mark redraws the preview");
    // Back to the shell's: the token is shared again and the picture is the first one.
    let op = WidgetEdit::ClearOverride { index: at, token: "active" };
    assert!(settings::edit(&mut cfg, WIDGETS, &Value::Widget(op)));
    showing(&ui, &cfg);
    use slint::Model;
    assert!(ui.get_widget_looks().iter().all(|t| !t.own));
    assert_eq!(before, pixels(ui.get_widget_picture()));
}

#[test]
fn the_style_strip_changes_when_a_shared_token_changes() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (ui, _gpu) = painted_window();
    let mut cfg = Config::default();
    showing(&ui, &cfg);
    let before = pixels(ui.get_style_strip());
    assert!(before.iter().any(|b| *b != 0), "the painter drew the strip");
    cfg.bar_style.pill_radius = 0;
    showing(&ui, &cfg);
    assert_ne!(before, pixels(ui.get_style_strip()));
}

#[test]
fn hovering_a_slot_row_lights_its_mouse_button() {
    let ui = window();
    let cfg = Config::default();
    showing(&ui, &cfg);
    ui.invoke_widget_pick(0);
    ui.set_facet(1);
    let lit = |ui: &ConfigWindow, name: &str| {
        ElementHandle::find_by_accessible_label(ui, name).any(|e| e.accessible_value().as_deref() == Some("lit"))
    };
    assert!(!lit(&ui, "Mouse right click"));
    let row = ElementHandle::find_by_accessible_label(&ui, "Right click").next().expect("the Right click row");
    let (at, size) = (row.absolute_position(), row.size());
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(at.x + 4.0, at.y + size.height / 2.0) });
    assert!(lit(&ui, "Mouse right click"));
    assert!(!lit(&ui, "Mouse left click"));
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(1.0, 1.0) });
    assert!(!lit(&ui, "Mouse right click"));
}
