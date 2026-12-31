//! **The Shell page's monitor mock** (one-shell ticket 16), driven headless: the edge tabs, the
//! border that drags a thickness, the count of widgets waiting for a band, and the picture, which is
//! the shell painter's own output (drawn here through a real device, as `tests/shell_golden.rs` does).

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::Value;
use niriwin::model::shell_config::{EdgeState, Side};
use niriwin::shell::mock::{ShowOpen, Target};
use niriwin::shell::config_ui::{set_mock_painter, set_preview_image, show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model};

/// The painter's state is the program's: one test draws at a time.
use crate::PROGRAM as ONE;

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    window_at(1100.0)
}

fn window_at(width: f32) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    thread_local!(static INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if !INIT.replace(true) {
        i_slint_backend_testing::init_no_event_loop();
    }
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(width, 9000.0));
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

fn showing(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &Session::new(cfg).snapshot(cfg));
}

#[test]
fn a_tab_sets_its_edges_state() {
    let (ui, said) = window();
    showing(&ui, &Config::default());
    ui.set_rail_edge(3);
    find(&ui, "Bottom edge state", AccessibleRole::RadioGroup).set_accessible_value("band");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.bottom.state", Value::Chosen("band"))));
    ui.set_rail_edge(0);
    find(&ui, "Top edge state", AccessibleRole::RadioGroup).set_accessible_value("off");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.top.state", Value::Chosen("off"))));
}

#[test]
fn dragging_the_inner_border_sets_the_thickness_and_the_value_is_shown() {
    thickness_drag(1100.0);
    thickness_drag(1500.0);
}

fn thickness_drag(width: f64) {
    let (ui, said) = window_at(width as f32);
    let mut cfg = Config::default();
    cfg.shell_file.state[Side::Left as usize] = Some(EdgeState::Band);
    cfg.shell_file.thickness[Side::Left as usize] = Some(10.0);
    showing(&ui, &cfg);
    let border = find(&ui, "Left edge thickness", AccessibleRole::Slider);
    assert_eq!(border.accessible_value().as_deref(), Some("10"));
    // The mock is as wide as the card allows for 1920: a pull of 100 logical pixels, at its scale.
    let pull = 100.0 * find(&ui, "Monitor mock", AccessibleRole::Image).size().width / 1920.0;
    let (at, size) = (border.absolute_position(), border.size());
    let y = at.y + size.height / 2.0;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(at.x + 4.0, y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(at.x + 4.0 + pull, y) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(at.x + 4.0 + pull, y), button: Left });
    let Some(Intent::Edit("shell.left.thickness", Value::Text(px))) = said.borrow().last().cloned() else {
        panic!("no thickness edit: {:?}", said.borrow());
    };
    let px: i32 = px.parse().unwrap();
    assert!((105..=115).contains(&px), "{px}");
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

/// What each request asked for: the pointer's outline and the target drawn open.
fn asking() -> Rc<RefCell<Vec<(Option<(f32, f32)>, Option<ShowOpen>)>>> {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let sink = asked.clone();
    set_mock_painter(Box::new(move |_, request| {
        if request.target == Target::Shell {
            sink.borrow_mut().push((request.outline, request.show_open));
        }
    }));
    asked
}

#[test]
fn hovering_the_preview_outlines_and_opens_nothing() {
    let (ui, _) = window();
    let asked = asking();
    showing(&ui, &Config::default());
    // Along the top band (the clock ends it) and down the middle of the picture.
    for fx in [0.05, 0.3, 0.5, 0.7, 0.9, 0.985] {
        hover_mock(&ui, fx, 0.012);
    }
    hover_mock(&ui, 0.5, 0.5);
    let asked = asked.borrow();
    assert!(asked.iter().all(|(_, open)| open.is_none()), "{asked:?}");
    assert!(asked.iter().any(|(outline, _)| outline.is_some()), "the pointer asks for an outline: {asked:?}");
}

#[test]
fn selecting_a_widget_or_a_drawer_asks_for_it_open_and_selecting_else_closes_it() {
    use niriwin::model::bar_widgets::Kind;
    let (ui, _) = window();
    let asked = asking();
    let mut cfg = Config::default();
    cfg.shell_file.drawer_on[0] = Some(true);
    showing(&ui, &cfg);
    let clock = cfg.shell_settings().flat().iter().position(|w| w.kind == Kind::Clock).expect("a clock");
    let now = || asked.borrow().last().cloned().expect("drawn").1;
    assert_eq!(now(), None);
    find(&ui, "Clock (mock)", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(now(), Some(ShowOpen::Widget(clock)));
    let label = ui.get_drawers().row_data(0).unwrap().label;
    find(&ui, &format!("{label} drawer"), AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(now(), Some(ShowOpen::Drawer(0)));
    find(&ui, "Clock (mock)", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(now(), Some(ShowOpen::Widget(clock)));
}

#[test]
fn a_selected_clock_shows_its_calendar_at_rest_and_hover_alone_shows_none() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = Rc::new(niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("this needs a hardware Direct3D device"));
    let (ui, _) = window();
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let (painter_gpu, sink) = (gpu.clone(), drawn.clone());
    set_mock_painter(Box::new(move |ui, request| {
        let (px, drawer) = niriwin::shell::mock::paint_at(&painter_gpu.kit, &request).expect("a picture");
        if request.target == Target::Shell {
            sink.borrow_mut().push(drawer);
        }
        set_preview_image(ui, request.target, request.w, request.h, &px);
    }));
    showing(&ui, &Config::default());
    hover_mock(&ui, 0.985, 0.012);
    assert_eq!(drawn.borrow().last().cloned().flatten(), None, "hover opens no drawer");
    find(&ui, "Clock (mock)", AccessibleRole::Button).invoke_accessible_default_action();
    let drawer = drawn.borrow().last().cloned().flatten().expect("the selected clock's drawer is out");
    let width = shown_size(&ui).0;
    assert!(drawer.l > 0.5 * width && drawer.r > 0.9 * width,"the calendar stands at the clock's end: {drawer:?}");
    assert!(drawer.t > 0.0 && drawer.h() > 20.0, "and grows down from the band: {drawer:?}");
}

/// A painter that answers with a blank picture of the size asked.
fn blank() {
    set_mock_painter(Box::new(move |ui, request| {
        if request.target == Target::Shell {
            set_preview_image(ui, request.target, request.w, request.h, &vec![0u8; (request.w * request.h * 4) as usize]);
        }
    }));
}

fn shown_size(ui: &ConfigWindow) -> (f32, f32) {
    // The size is laid out on a look; the `changed` handlers that draw it again run on the event loop's turn,
    // and the picture's own proportions may change the room it has once more.
    for _ in 0..3 {
        find(ui, "Monitor mock", AccessibleRole::Image).size();
        slint::platform::update_timers_and_animations();
    }
    let s = find(ui, "Monitor mock", AccessibleRole::Image).size();
    (s.width, s.height)
}

#[test]
fn the_picture_takes_the_room_there_is_in_the_monitors_aspect_and_is_drawn_at_its_shown_size() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (ui, _) = window();
    blank();
    showing(&ui, &Config::default());
    let narrow = shown_size(&ui);
    ui.window().set_size(slint::LogicalSize::new(1500.0, 9000.0));
    showing(&ui, &Config::default());
    let wide = shown_size(&ui);
    assert!(wide.0 >= narrow.0 + 200.0, "a wider window is a larger monitor: {narrow:?} {wide:?}");
    assert!((wide.0 / wide.1 - 16.0 / 9.0).abs() < 0.02, "{wide:?}");
    // No stretching: the picture is the displayed size (scale factor 1 here).
    let image = ui.get_shell_mock().size();
    assert_eq!((image.width, image.height), (wide.0.round() as u32, wide.1.round() as u32));
}

#[test]
fn choosing_a_monitor_changes_the_previews_aspect() {
    use niriwin::model::config::Output;
    use niriwin::model::ids::MonitorId;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (ui, _) = window();
    blank();
    let cfg = Config::default();
    let out = |n: u64, primary| Output { name: format!(r"\\.\DISPLAY{n}"), id: MonitorId(n), primary, key: None, label: None };
    let snap = niriwin::model::configurator::Snapshot {
        outputs: vec![out(1, true), out(2, false)],
        output_sizes: vec![(1920, 1080), (1000, 1000)],
        ..Session::new(&cfg).snapshot(&cfg)
    };
    show(&ui, &snap);
    let wide = shown_size(&ui);
    assert!((wide.0 / wide.1 - 16.0 / 9.0).abs() < 0.02, "{wide:?}");
    ui.set_bar_monitor(2);
    ui.invoke_bar_filter();
    let square = shown_size(&ui);
    assert!((square.0 / square.1 - 1.0).abs() < 0.02, "{square:?}");
    let image = ui.get_shell_mock().size();
    assert_eq!((image.width, image.height), (square.0.round() as u32, square.1.round() as u32));
}

/// A window showing the left edge as a band of `px`.
fn px_field(px: f64) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>, Config) {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.shell_file.state[Side::Left as usize] = Some(EdgeState::Band);
    cfg.shell_file.thickness[Side::Left as usize] = Some(px);
    showing(&ui, &cfg);
    ui.set_rail_edge(1);
    (ui, said, cfg)
}

fn left_px(ui: &ConfigWindow) -> ElementHandle {
    find(ui, "Left edge px", AccessibleRole::TextInput)
}

fn last_px(said: &Rc<RefCell<Vec<Intent>>>) -> String {
    let Some(Intent::Edit("shell.left.thickness", Value::Text(px))) = said.borrow().last().cloned() else {
        panic!("no thickness edit: {:?}", said.borrow());
    };
    px
}

#[test]
fn typing_a_thickness_sends_it_and_a_value_out_of_range_is_clamped_and_shown_clamped() {
    let (ui, said, mut cfg) = px_field(60.0);
    left_px(&ui).set_accessible_value("37");
    assert_eq!(last_px(&said), "37");
    left_px(&ui).set_accessible_value("500");
    assert_eq!(last_px(&said), "120");
    cfg.shell_file.thickness[Side::Left as usize] = Some(120.0);
    showing(&ui, &cfg);
    assert_eq!(left_px(&ui).accessible_value().as_deref(), Some("120"));
    assert_eq!(find(&ui, "Left edge thickness", AccessibleRole::Slider).accessible_value().as_deref(), Some("120"));
}

#[test]
fn the_arrows_step_by_one_and_with_shift_by_ten() {
    use slint::platform::Key;
    let (ui, said, _) = px_field(60.0);
    let at = left_px(&ui).absolute_position();
    let size = left_px(&ui).size();
    let click = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerPressed { position: click, button: Left });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position: click, button: Left });
    let key = |k: Key| {
        ui.window().dispatch_event(WindowEvent::KeyPressed { text: k.into() });
        ui.window().dispatch_event(WindowEvent::KeyReleased { text: k.into() });
    };
    key(Key::UpArrow);
    assert_eq!(last_px(&said), "61");
    key(Key::DownArrow);
    assert_eq!(last_px(&said), "59");
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Shift.into() });
    key(Key::UpArrow);
    assert_eq!(last_px(&said), "70");
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Shift.into() });
}

#[test]
fn a_thickness_drag_stops_at_120() {
    let (ui, said, _) = px_field(100.0);
    let border = find(&ui, "Left edge thickness", AccessibleRole::Slider);
    let (at, size) = (border.absolute_position(), border.size());
    let y = at.y + size.height / 2.0;
    let far = 1000.0 * find(&ui, "Monitor mock", AccessibleRole::Image).size().width / 1920.0;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(at.x + 4.0, y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(at.x + 4.0 + far, y) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(at.x + 4.0 + far, y), button: Left });
    assert_eq!(last_px(&said), "120");
}

#[test]
fn typing_something_that_is_not_a_number_keeps_the_thickness() {
    let (ui, said, _) = px_field(60.0);
    let before = said.borrow().len();
    left_px(&ui).set_accessible_value("abc");
    assert_eq!(said.borrow().len(), before, "no edit was sent: {:?}", said.borrow());
}

/// Auto-hide stands beside each edge's off / rim / band, speaks through the edit door, and rests while the
/// edge is off; the picture marks the edge (ADR 0023).
#[test]
fn an_edges_auto_hide_is_switched_beside_its_state_and_the_picture_shows_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (ui, said) = window();
    let mut cfg = Config::default();
    showing(&ui, &cfg);
    let switch = |ui: &ConfigWindow, side: &str| {
        ui.set_rail_edge(["Top", "Left", "Right", "Bottom"].iter().position(|s| *s == side).unwrap() as i32);
        find(ui, &format!("{side} edge auto-hide"), AccessibleRole::Switch)
    };
    assert_eq!(switch(&ui, "Top").accessible_checked(), Some(false));
    for side in ["Left", "Right", "Bottom"] {
        assert_eq!(switch(&ui, side).accessible_enabled(), Some(false), "{side} is off: nothing to hide");
    }
    switch(&ui, "Top").invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.top.auto-hide", Value::Flag(true))));
    let tab = find(&ui, "Top edge state", AccessibleRole::RadioGroup);
    let (a, b) = (tab.absolute_position(), switch(&ui, "Top").absolute_position());
    assert!((a.y - b.y).abs() < 30.0 && b.x > a.x, "on the same line");

    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = niriwin::shell::gpu::Gpu::create(&std::env::temp_dir()).expect("this needs a hardware Direct3D device");
    set_mock_painter(Box::new(move |ui, request| {
        let px = niriwin::shell::mock::paint(&gpu.kit, &request).expect("a picture");
        set_preview_image(ui, request.target, request.w, request.h, &px);
    }));
    let picture = |ui: &ConfigWindow, cfg: &Config| {
        showing(ui, cfg);
        shown_size(ui);
        ui.get_shell_mock().to_rgba8_premultiplied().expect("the painter's picture")
    };
    for skin in niriwin::model::skin::SKINS {
        cfg.frame.skin = skin;
        let id = "shell.top.auto-hide";
        niriwin::model::settings::edit(&mut cfg, id, &Value::Flag(false));
        let plain = picture(&ui, &cfg);
        assert!(niriwin::model::settings::edit(&mut cfg, id, &Value::Flag(true)));
        let marked = picture(&ui, &cfg);
        assert_eq!(switch(&ui, "Top").accessible_checked(), Some(true));
        let apart = plain.as_bytes().iter().zip(marked.as_bytes()).filter(|(a, b)| a != b).count() / 3;
        let all = plain.width() as usize * plain.height() as usize;
        assert!(apart > 100 && apart < all / 20, "{skin:?}: a mark, and the band still there to edit ({apart} of {all})");
    }
}
