//! **The Shell page's monitor mock** (one-shell ticket 16), driven headless: the edge tabs, the
//! border that drags a thickness, the count of widgets waiting for a band, and the picture, which is
//! the shell painter's own output (drawn here through a real device, as `tests/shell_golden.rs` does).

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Mutex;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::Value;
use niriwin::model::shell_config::{EdgeState, Side};
use niriwin::shell::config_ui::{set_mock_painter, set_preview_image, show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

/// The painter's state is the program's: one test draws at a time.
static ONE: Mutex<()> = Mutex::new(());

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(6);
    (ui, said)
}

fn find(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> ElementHandle {
    ElementHandle::find_by_accessible_label(ui, label)
        .find(|e| e.accessible_role() == Some(role))
        .unwrap_or_else(|| panic!("no {role:?} labelled {label:?}"))
}

fn showing(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &Session::new(cfg).snapshot(cfg));
}

#[test]
fn a_tab_sets_its_edges_state() {
    let (ui, said) = window();
    showing(&ui, &Config::default());
    find(&ui, "Bottom edge state band", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.bottom.state", Value::Chosen("band"))));
    find(&ui, "Top edge state off", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.top.state", Value::Chosen("off"))));
}

#[test]
fn dragging_the_inner_border_sets_the_thickness_and_the_value_is_shown() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.shell_file.state[Side::Left as usize] = Some(EdgeState::Band);
    cfg.shell_file.thickness[Side::Left as usize] = Some(60.0);
    showing(&ui, &cfg);
    let border = find(&ui, "Left edge thickness", AccessibleRole::Slider);
    assert_eq!(border.accessible_value().as_deref(), Some("60"));
    // The mock is 560 px for 1920: a 29 px pull is about 100 logical pixels.
    let (at, size) = (border.absolute_position(), border.size());
    let y = at.y + size.height / 2.0;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(at.x + 4.0, y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(at.x + 4.0 + 29.0, y) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(at.x + 4.0 + 29.0, y), button: Left });
    let Some(Intent::Edit("shell.left.thickness", Value::Text(px))) = said.borrow().last().cloned() else {
        panic!("no thickness edit: {:?}", said.borrow());
    };
    let px: i32 = px.parse().unwrap();
    assert!((150..=170).contains(&px), "{px}");
    // The value is on the page once the edit comes back.
    cfg.shell_file.thickness[Side::Left as usize] = Some(px as f64);
    showing(&ui, &cfg);
    assert_eq!(find(&ui, "Left edge thickness", AccessibleRole::Slider).accessible_value().as_deref(), Some(px.to_string().as_str()));
}

#[test]
fn a_rim_says_how_many_widgets_wait_for_a_band() {
    let (ui, _) = window();
    let mut cfg = Config::default();
    showing(&ui, &cfg);
    let waits = |ui: &ConfigWindow| texts(ui).iter().any(|t| t.contains("for a band on the top edge"));
    assert!(!waits(&ui), "a band holds its widgets");
    cfg.shell_file.state[Side::Top as usize] = Some(EdgeState::Rim);
    showing(&ui, &cfg);
    assert!(waits(&ui), "a rim holding widgets says so");
}

/// Every text on the page.
fn texts(ui: &ConfigWindow) -> Vec<String> {
    ElementHandle::find_by_element_type_name(ui, "Text").filter_map(|e| e.accessible_label().map(|s| s.to_string())).collect()
}

#[test]
fn the_mock_is_the_painters_picture_and_changes_after_an_edit() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("this needs a hardware Direct3D device");
    let gpu = Rc::new(gpu);
    let (ui, _) = window();
    let painter_gpu = gpu.clone();
    set_mock_painter(Box::new(move |ui, request| {
        let px = niriwin::shell::mock::paint(&painter_gpu.kit, &request).expect("a picture");
        set_preview_image(ui, request.target, request.w, request.h, &px);
    }));
    let mut cfg = Config::default();
    showing(&ui, &cfg);
    let before = ui.get_shell_mock().to_rgba8_premultiplied().expect("the painter's picture").as_bytes().to_vec();
    assert!(before.iter().any(|b| *b != 0));
    cfg.shell_file.state[Side::Left as usize] = Some(EdgeState::Band);
    showing(&ui, &cfg);
    let after = ui.get_shell_mock().to_rgba8_premultiplied().unwrap().as_bytes().to_vec();
    assert_ne!(before, after, "a band on the left changes the picture");
}

/// The pointer on the mock at fractions of its picture, as the window gets it.
fn hover_mock(ui: &ConfigWindow, fx: f32, fy: f32) {
    let screen = find(ui, "Monitor mock", AccessibleRole::Image);
    let (at, size) = (screen.absolute_position(), screen.size());
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(at.x + size.width * fx, at.y + size.height * fy) });
}

#[test]
fn hovering_the_end_zone_clock_opens_its_calendar_aligned_to_the_clock_s_end() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = Rc::new(niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("this needs a hardware Direct3D device"));
    let (ui, _) = window();
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let (painter_gpu, sink) = (gpu.clone(), drawn.clone());
    set_mock_painter(Box::new(move |ui, request| {
        let (px, drawer) = niriwin::shell::mock::paint_at(&painter_gpu.kit, &request).expect("a picture");
        sink.borrow_mut().push((request.hover, drawer));
        set_preview_image(ui, request.target, request.w, request.h, &px);
    }));
    showing(&ui, &Config::default());
    // Reduced motion: the drawer is at rest at once. The clock ends the top band, on the right.
    ui.set_reduced_motion(true);
    hover_mock(&ui, 0.985, 0.012);
    let (hover, drawer) = drawn.borrow().last().cloned().expect("the mock was drawn again");
    assert!(hover.is_some(), "the pointer reaches the painter");
    let drawer = drawer.expect("the clock's drawer is out");
    assert!(drawer.l > 480.0 && drawer.r > 0.9 * 960.0, "the calendar stands at the clock's end: {drawer:?}");
    assert!(drawer.t > 0.0 && drawer.h() > 20.0, "and grows down from the band: {drawer:?}");
    // The pointer leaving closes it.
    hover_mock(&ui, -1.0, -1.0);
    assert_eq!(drawn.borrow().last().unwrap().1, None);
}

#[test]
fn moving_from_a_widget_onto_its_own_drawer_keeps_the_drawer_open() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = Rc::new(niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("this needs a hardware Direct3D device"));
    let (ui, _) = window();
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let (painter_gpu, sink) = (gpu.clone(), drawn.clone());
    set_mock_painter(Box::new(move |ui, request| {
        let (px, drawer) = niriwin::shell::mock::paint_at(&painter_gpu.kit, &request).expect("a picture");
        sink.borrow_mut().push(drawer);
        set_preview_image(ui, request.target, request.w, request.h, &px);
    }));
    showing(&ui, &Config::default());
    ui.set_reduced_motion(true);
    hover_mock(&ui, 0.985, 0.012);
    let drawer = drawn.borrow().last().cloned().flatten().expect("the clock's drawer is out");
    // The pointer comes down into the drawer's body: it is still out, and the same one.
    hover_mock(&ui, (drawer.l + drawer.r) / 2.0 / 960.0, (drawer.t + drawer.b) / 2.0 / 540.0);
    let kept = drawn.borrow().last().cloned().flatten().expect("the drawer stays while the pointer is on it");
    assert_eq!(kept, drawer);
}

#[test]
fn the_opening_is_timed_unless_motion_is_reduced() {
    let (ui, _) = window();
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    set_mock_painter(Box::new(move |_, request| sink.borrow_mut().push(request.ms)));
    showing(&ui, &Config::default());
    hover_mock(&ui, 0.985, 0.012);
    assert!(asked.borrow().last().is_some_and(|ms| *ms < 700.0), "it starts at the beginning: {:?}", asked.borrow());
    hover_mock(&ui, 0.5, 0.5);
    ui.set_reduced_motion(true);
    hover_mock(&ui, 0.6, 0.6);
    assert_eq!(asked.borrow().last(), Some(&f64::MAX));
}
