//! **The Shell preview's hit areas** (shell-taskbar ticket 09): a widget is hit where the painter
//! drew it, not where an even split of its zone would put it; every target is at least 12 px each
//! way; of overlapping targets the one drawn on top wins. Driven headless with a painter that tells
//! its boxes without drawing.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::frame::Box2;
use niriwin::model::settings::Value;
use niriwin::model::shell_config::{EdgeState, Side};
use niriwin::model::shell_pointer::{inflate, top_hit, MIN_HIT};
use niriwin::shell::config_ui::{set_mock_hits, set_mock_painter, show, wire, ConfigWindow};
use niriwin::shell::mock::{MockHit, Target};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

#[test]
fn a_thin_target_is_inflated_about_its_centre_and_the_top_one_wins() {
    assert_eq!(inflate(Box2::new(10.0, 0.0, 20.0, 40.0), MIN_HIT), Box2::new(9.0, 0.0, 21.0, 40.0));
    let (under, over) = (Box2::new(0.0, 0.0, 20.0, 20.0), Box2::new(18.0, 0.0, 22.0, 20.0));
    // `over` is drawn after `under`; inflated to 12 it reaches x = 14, over `under`'s edge.
    assert_eq!(top_hit(&[("under", under), ("over", over)], MIN_HIT, 15.0, 10.0), Some("over"));
    assert_eq!(top_hit(&[("under", under), ("over", over)], MIN_HIT, 5.0, 10.0), Some("under"));
    assert_eq!(top_hit(&[("under", under), ("over", over)], MIN_HIT, 40.0, 10.0), None);
}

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
    ElementHandle::find_by_accessible_label(ui, label).find(|e| e.accessible_role() == Some(role)).unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"))
}

fn showing(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &Session::new(cfg).snapshot(cfg));
    // The size is laid out on a look; the draw it asks for runs on the event loop's turn.
    find(ui, "Monitor mock", AccessibleRole::Image).size();
    slint::platform::update_timers_and_animations();
}

fn click(ui: &ConfigWindow, (x, y): (f32, f32)) {
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x, y), button: Left });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x, y), button: Left });
}

/// A painter that lays the top band's widgets end to end, widths 300, 12, 120, 40, 500 ... of 1920, as
/// a painter packing by titles would, and tells where.
fn lay_top_widgets() {
    set_mock_painter(Box::new(move |ui, request| {
        if request.target != Target::Shell {
            return;
        }
        let scale = request.w as f32 / 1920.0;
        let mut x = 0.0;
        let hits = [300.0, 12.0, 120.0, 40.0, 500.0, 60.0, 90.0, 30.0]
            .into_iter()
            .enumerate()
            .map(|(index, w): (usize, f32)| {
                let at = Box2::new(x * scale, 0.0, (x + w) * scale, 40.0 * scale);
                x += w + 20.0;
                MockHit { side: Side::Top, index, at }
            })
            .collect();
        set_mock_hits(ui, hits, request.w);
    }));
}

#[test]
fn a_click_at_a_widgets_drawn_centre_selects_it_whatever_the_widths_in_its_zone() {
    let (ui, _) = window();
    lay_top_widgets();
    let cfg = Config::default();
    showing(&ui, &cfg);
    let flat = cfg.shell_settings().flat();
    let top: Vec<usize> = flat.iter().enumerate().filter(|(_, w)| w.edge == Side::Top).map(|(i, _)| i).collect();
    assert!(top.len() >= 4, "the default top bar has several widgets");
    for (n, &i) in top.iter().take(8).enumerate() {
        let label = format!("{} (mock)", flat[i].kind.title());
        let chip = ElementHandle::find_by_accessible_label(&ui, &label).filter(|e| e.accessible_role() == Some(AccessibleRole::Button)).nth(
            top.iter().take(n).filter(|j| flat[**j].kind == flat[i].kind).count(),
        );
        let chip = chip.unwrap_or_else(|| panic!("no chip {label}"));
        let (p, s) = (chip.absolute_position(), chip.size());
        ui.set_widget_selected(-1);
        click(&ui, (p.x + s.width / 2.0, p.y + s.height / 2.0));
        assert_eq!(ui.get_widget_selected(), i as i32, "{label} at {p:?} {s:?}");
    }
}

#[test]
fn a_rim_at_the_smallest_window_size_is_hittable() {
    let (ui, said) = window();
    ui.window().set_size(slint::LogicalSize::new(820.0, 9000.0));
    let mut cfg = Config::default();
    cfg.shell_file.state[Side::Top as usize] = Some(EdgeState::Rim);
    cfg.shell_file.thickness[Side::Top as usize] = Some(10.0);
    showing(&ui, &cfg);
    let handle = find(&ui, "Top edge thickness", AccessibleRole::Slider);
    let (p, s) = (handle.absolute_position(), handle.size());
    assert!(s.width >= MIN_HIT && s.height >= MIN_HIT, "{s:?}");
    // Pressed on the handle's edge and pulled down a little: the pull is a thickness edit.
    let (x, y) = (p.x + s.width / 2.0, p.y + s.height / 2.0);
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x, y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x, y + 8.0) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x, y + 8.0), button: Left });
    assert!(matches!(said.borrow().last(), Some(Intent::Edit("shell.top.thickness", Value::Text(_)))), "{:?}", said.borrow());
}
