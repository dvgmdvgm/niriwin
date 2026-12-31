//! **Widgets and drawers dragged on the Shell page's monitor mock** (one-shell ticket 17), driven
//! headless: a palette chip dragged onto an edge zone, a mock chip reordered, moved or dragged off.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::bar_widgets::{Kind, Zone, KINDS, ZONES};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::drawers::Kind as Drawer;
use niriwin::model::settings::Value;
use niriwin::model::shell_config::{EdgeState, Side, WidgetEdit, SIDES, WIDGETS};
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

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

fn centre(e: &ElementHandle) -> (f32, f32) {
    let (p, s) = (e.absolute_position(), e.size());
    (p.x + s.width / 2.0, p.y + s.height / 2.0)
}

/// Press at `from`, move, release at `to`.
fn drag(ui: &ConfigWindow, from: (f32, f32), to: (f32, f32)) {
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(from.0, from.1), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(from.0 + 8.0, from.1 + 8.0) });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(to.0, to.1) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(to.0, to.1), button: Left });
}

/// A point inside the mock's `zone` of `edge`, at the end of the zone so a drop lands after its widgets.
fn zone_point(ui: &ConfigWindow, side: Side, zone: usize) -> (f32, f32) {
    let screen = find(ui, "Monitor mock", AccessibleRole::Image);
    let (p, s) = (screen.absolute_position(), screen.size());
    let along = |len: f32| (zone as f32 + 0.95) * len / 3.0;
    match side {
        Side::Top => (p.x + along(s.width), p.y + 3.0),
        Side::Bottom => (p.x + along(s.width), p.y + s.height - 3.0),
        Side::Left => (p.x + 3.0, p.y + 20.0 + along(s.height - 40.0)),
        Side::Right => (p.x + s.width - 3.0, p.y + 20.0 + along(s.height - 40.0)),
    }
}

fn all_bands() -> Config {
    let mut cfg = Config::default();
    for s in SIDES {
        cfg.shell_file.state[s as usize] = Some(EdgeState::Band);
    }
    cfg
}

fn last_edit(said: &Rc<RefCell<Vec<Intent>>>) -> Intent {
    said.borrow().last().cloned().expect("an intent")
}

#[test]
fn a_widget_dropped_in_each_zone_of_each_band_lands_there() {
    drop_in_every_zone(1100.0);
    drop_in_every_zone(1500.0);
}

fn drop_in_every_zone(width: f32) {
    let (ui, said) = window_at(width);
    showing(&ui, &all_bands());
    let chip = find(&ui, "Widget Clock", AccessibleRole::Button);
    for side in SIDES {
        for zone in 0..3 {
            drag(&ui, centre(&chip), zone_point(&ui, side, zone));
            let Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Insert { kind, edge, zone: z, .. })) = last_edit(&said) else {
                panic!("{side:?} {zone}: {:?}", said.borrow().last());
            };
            assert_eq!((kind, edge, z), (Kind::Clock, side, ZONES[zone]), "{side:?} {zone}");
        }
    }
}

#[test]
fn a_widget_dropped_on_an_off_edge_makes_it_a_band_and_a_drawer_makes_it_a_rim() {
    let (ui, said) = window();
    showing(&ui, &Config::default());
    // The left edge is off in the default shell.
    let chip = find(&ui, "Widget Clock", AccessibleRole::Button);
    drag(&ui, centre(&chip), zone_point(&ui, Side::Left, 1));
    let Intent::EditAll(ops) = last_edit(&said) else { panic!("{:?}", said.borrow().last()) };
    assert_eq!(ops[0], ("shell.left.state", Value::Chosen("band")));
    assert!(matches!(ops[1], (WIDGETS, Value::Widget(WidgetEdit::Insert { edge: Side::Left, .. }))));

    let chip = find(&ui, "Drawer Dashboard", AccessibleRole::Button);
    drag(&ui, centre(&chip), zone_point(&ui, Side::Left, 2));
    assert_eq!(
        last_edit(&said),
        Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::PlaceDrawer { drawer: Drawer::Dashboard, edge: Side::Left, zone: Zone::Right }))
    );
}

#[test]
fn dragging_a_widget_to_the_library_removes_it_and_undo_puts_it_back_in_one_step() {
    let (ui, said) = window();
    let cfg = Config::default();
    showing(&ui, &cfg);
    let flat = cfg.shell_settings().flat();
    let clock = flat.iter().position(|w| w.kind == Kind::Clock).unwrap();
    let chip = find(&ui, "Clock (mock)", AccessibleRole::Button);
    drag(&ui, centre(&chip), centre(&find(&ui, "Widget Tray", AccessibleRole::Button)));
    assert_eq!(last_edit(&said), Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Remove(clock))));
    find(&ui, "Undo", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(last_edit(&said), Intent::Edit("bar.widgets", Value::Widgets(flat)));
}

/// A widget that shows nothing on the desktop now is still an object on the rail: it can be found, chosen,
/// moved and taken away there.
#[test]
fn a_widget_that_shows_nothing_can_be_found_and_taken_away_on_the_rail() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    for kind in [Kind::Tasks, Kind::Deaf, Kind::Floats] {
        assert!(niriwin::model::settings::edit(&mut cfg, WIDGETS, &Value::Widget(WidgetEdit::Insert { kind, edge: Side::Bottom, zone: Zone::Center, position: None })));
    }
    cfg.shell_file.state[Side::Bottom as usize] = Some(EdgeState::Band);
    showing(&ui, &cfg);
    ui.set_rail_edge(Side::Bottom as i32);
    let flat = cfg.shell_settings().flat();
    let at = |k: Kind| flat.iter().position(|w| w.kind == k && w.edge == Side::Bottom).unwrap();
    let card = find(&ui, "Tasks, Centre", AccessibleRole::Button);
    assert!(card.size().height >= 36.0 && card.size().width >= 100.0, "large enough to take: {:?}", card.size());
    assert!(card.accessible_description().unwrap_or_default().contains("Empty until"), "it says why it is not to be seen");
    card.invoke_accessible_default_action();
    assert_eq!(ui.get_widget_selected(), at(Kind::Tasks) as i32);
    find(&ui, "Remove Tasks", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(last_edit(&said), Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Remove(at(Kind::Tasks)))));
    for name in ["Deafness, Centre", "Floating windows, Centre"] {
        find(&ui, name, AccessibleRole::Button);
    }
}

/// On the rail a card is dragged to another place of its edge, and a thing of the library onto it.
#[test]
fn the_rail_takes_a_card_and_a_thing_of_the_library() {
    let (ui, said) = window();
    let cfg = Config::default();
    showing(&ui, &cfg);
    let flat = cfg.shell_settings().flat();
    let floats = flat.iter().position(|w| w.kind == Kind::Floats).unwrap();
    let first = centre(&find(&ui, "Workspaces, Left", AccessibleRole::Button));
    drag(&ui, centre(&find(&ui, "Floating windows, Right", AccessibleRole::Button)), (first.0, first.1 - 14.0));
    let Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Move { index, edge, zone, position })) = last_edit(&said) else { panic!("{:?}", said.borrow().last()) };
    assert_eq!((index, edge, zone, position), (floats, Side::Top, Zone::Left, Some(0)), "before the first card of the zone");
    drag(&ui, centre(&find(&ui, "Widget Media", AccessibleRole::Button)), (first.0, first.1 + 60.0));
    let Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Insert { kind, edge, zone, .. })) = last_edit(&said) else { panic!("{:?}", said.borrow().last()) };
    assert_eq!((kind, edge, zone), (Kind::Media, Side::Top, Zone::Left));
}

/// Without a drag: a click in the library adds to the chosen place, and a drawer is a card like any other.
#[test]
fn a_click_in_the_library_adds_to_the_chosen_place() {
    let (ui, said) = window();
    let mut cfg = all_bands();
    showing(&ui, &cfg);
    find(&ui, "Left edge center zone", AccessibleRole::Button).invoke_accessible_default_action();
    find(&ui, "Widget Weather", AccessibleRole::Button).invoke_accessible_default_action();
    let Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Insert { kind, edge, zone, .. })) = last_edit(&said) else { panic!("{:?}", said.borrow().last()) };
    assert_eq!((kind, edge, zone), (Kind::Weather, Side::Left, Zone::Center));
    find(&ui, "Drawer Launcher", AccessibleRole::Button).invoke_accessible_default_action();
    let placed = WidgetEdit::PlaceDrawer { drawer: Drawer::Launcher, edge: Side::Left, zone: Zone::Center };
    assert_eq!(last_edit(&said), Intent::Edit(WIDGETS, Value::Widget(placed.clone())));
    assert!(niriwin::model::settings::edit(&mut cfg, WIDGETS, &Value::Widget(placed)));
    showing(&ui, &cfg);
    find(&ui, "Remove Launcher drawer", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(last_edit(&said), Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::RemoveDrawer(Drawer::Launcher))));
}

/// The skin's tiles are over the builder, and choosing one says the skin and nothing about what stands where.
#[test]
fn a_skin_chosen_in_the_builder_is_one_edit_and_moves_nothing() {
    let (ui, said) = window();
    let mut cfg = all_bands();
    showing(&ui, &cfg);
    let cards = |ui: &ConfigWindow| -> Vec<String> {
        (0..4).flat_map(|e| { ui.set_rail_edge(e); ElementHandle::find_by_element_type_name(ui, "card").filter_map(|c| c.accessible_label().map(String::from)).collect::<Vec<_>>() }).collect()
    };
    let (before, n) = (cards(&ui), said.borrow().len());
    find(&ui, "Stickers", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(said.borrow()[n..], [Intent::Edit("frame.skin", Value::Chosen("stickers"))]);
    cfg.frame.skin = niriwin::model::skin::Skin::Stickers;
    showing(&ui, &cfg);
    assert_eq!(cards(&ui), before);
}

#[test]
fn a_widget_moves_across_edges_and_reorders_inside_a_zone() {
    let (ui, said) = window();
    let cfg = all_bands();
    showing(&ui, &cfg);
    let flat = cfg.shell_settings().flat();
    let clock = flat.iter().position(|w| w.kind == Kind::Clock).unwrap();
    let chip = find(&ui, "Clock (mock)", AccessibleRole::Button);
    drag(&ui, centre(&chip), zone_point(&ui, Side::Bottom, 0));
    let Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Move { index, edge, zone, .. })) = last_edit(&said) else {
        panic!("{:?}", said.borrow().last())
    };
    assert_eq!((index, edge, zone), (clock, Side::Bottom, Zone::Left));
    // Inside its own zone, dropped before the zone's first widget.
    let top_right = flat.iter().filter(|w| w.edge == Side::Top && w.zone == Zone::Right).count();
    assert!(top_right >= 2, "the default top bar has several widgets on the right");
    let screen = find(&ui, "Monitor mock", AccessibleRole::Image);
    let start = (screen.absolute_position().x + screen.size().width * 2.0 / 3.0 + 2.0, screen.absolute_position().y + 3.0);
    // The first drop rebuilt the mock's chips: find the clock again.
    drag(&ui, centre(&find(&ui, "Clock (mock)", AccessibleRole::Button)), start);
    let Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Move { index, edge, zone, position })) = last_edit(&said) else {
        panic!("{:?}", said.borrow().last())
    };
    assert_eq!((index, edge, zone), (clock, Side::Top, Zone::Right));
    assert!(position.is_some(), "before the first widget of the zone, not the end");
    let _ = KINDS;
}
