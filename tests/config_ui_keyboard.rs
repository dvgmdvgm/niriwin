//! **The whole window from the keyboard** (`configurator-port/12`, stories 8, 61-64): Tab
//! over every tab, Space / Enter, arrows, the `Esc` order, the focus ring, and text entry by
//! IME and clipboard - headless, through Slint's testing backend.
//!
//! The testing API cannot say which element holds the focus, so this file reads it from
//! Slint's runtime (`i-slint-core`, pinned with Slint) and maps it to an accessible element
//! with `nearest_accessible_item` - the very function the AccessKit adapter uses to tell a
//! screen reader what is focused. What a stop is called here is what Narrator would read.

use std::cell::RefCell;
use std::ops::ControlFlow;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use i_slint_core::accessibility::{nearest_accessible_item, AccessibleStringProperty};
use i_slint_core::input::{InternalKeyEvent, KeyEvent, KeyEventType};
use i_slint_core::item_tree::ParentItemTraversalMode;
use i_slint_core::items::ItemRc;
use i_slint_core::window::WindowInner;
use niriwin::model::config::{Config, NamedColumn, NamedWorkspace, Output};
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::model::ids::MonitorId;
use niriwin::model::settings::{PresetAxis, Value};
use niriwin::shell::config_ui::{show, wire, ConfigWindow, Keyboard};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

const RULES: &str = r#"
    [[column]]
    name = "chat"

    [[window-rule]]
    name = "browser"
    floating = true
    floating-size = "1200x800"
    match = { exe-equals = 'C:\Apps\firefox.exe', class-not-contains = "Dialog" }

    [[window-rule]]
    name = "terminal"
    default-width = "1/2"
    match = { exe-ends-with = "wt.exe" }
"#;

/// The pump's half, in miniature: a session, its live config and two monitors.
struct Pump {
    session: Session,
    live: Config,
}

impl Pump {
    fn new() -> Self {
        let mut cfg = Config::parse(RULES);
        cfg.workspaces = vec![NamedWorkspace { name: "Mail".into(), output: None, slot: Some(0) }];
        Pump { session: Session::new(&cfg), live: cfg }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            outputs: vec![
                Output { name: r"\\.\DISPLAY1".into(), id: MonitorId(1), primary: true, key: None, label: None },
                Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: false, key: None, label: None },
            ],
            icon_font: "Segoe Fluent Icons".into(),
            ..self.session.snapshot(&self.live)
        }
    }
    fn answer(&mut self, ui: &ConfigWindow, said: &Rc<RefCell<Vec<Intent>>>) {
        for i in said.borrow_mut().drain(..) {
            self.session.apply(&mut self.live, &i);
        }
        show(ui, &self.snapshot());
    }
}

/// A window tall enough that every card is on screen, showing the pump's snapshot.
fn window(pump: &Pump) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 6000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    show(&ui, &pump.snapshot());
    (ui, said)
}

fn press(ui: &ConfigWindow, key: impl Into<SharedString>) {
    let text = key.into();
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text });
}

/// `key` with Ctrl held, as the keyboard delivers it: Ctrl down, the key, Ctrl up.
fn ctrl(ui: &ConfigWindow, key: &str) {
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    press(ui, key);
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
}

fn type_text(ui: &ConfigWindow, text: &str) {
    for c in text.chars() {
        press(ui, c.to_string());
    }
}

/// What the IME sends while composing, and when the composition is chosen - the two events
/// the winit backend turns `WM_IME_COMPOSITION` into.
fn compose(ui: &ConfigWindow, preedit: &str) {
    let event = InternalKeyEvent {
        event_type: KeyEventType::UpdateComposition,
        preedit_text: preedit.into(),
        ..Default::default()
    };
    ui.window().dispatch_event(WindowEvent::internal(event));
}

fn commit(ui: &ConfigWindow, text: &str) {
    let mut key_event = KeyEvent::default();
    key_event.text = text.into();
    let event = InternalKeyEvent { event_type: KeyEventType::CommitComposition, key_event, ..Default::default() };
    ui.window().dispatch_event(WindowEvent::internal(event));
}

/// The accessible element holding the focus - what a screen reader is told is focused.
fn focused(ui: &ConfigWindow) -> Option<ItemRc> {
    let item = WindowInner::from_pub(ui.window()).focus_item.borrow().upgrade()?;
    Some(nearest_accessible_item(item))
}

fn prop(item: &ItemRc, what: AccessibleStringProperty) -> String {
    item.accessible_string_property(what).map(|s| s.to_string()).unwrap_or_default()
}

fn label(item: &ItemRc) -> String {
    prop(item, AccessibleStringProperty::Label)
}

fn describe(item: &ItemRc) -> String {
    format!("{:?} {:?}", item.accessible_role(), label(item))
}

/// Every item of the window, in the order of its tree - the document order Tab follows.
fn items(ui: &ConfigWindow) -> Vec<ItemRc> {
    let root = ItemRc::new_root(WindowInner::from_pub(ui.window()).component());
    let mut all = vec![root.clone()];
    root.visit_descendants(|i| {
        all.push(i.clone());
        ControlFlow::<()>::Continue(())
    });
    all
}

/// Every element a person can act on where they can see it: on screen, accessible, enabled,
/// and answering at least one accessible action (press, set, step, expand).
fn interactive(ui: &ConfigWindow) -> Vec<ItemRc> {
    items(ui)
        .into_iter()
        .filter(|i| {
            i.is_visible()
                && i.is_accessible()
                && !i.supported_accessibility_actions().is_empty()
                && prop(i, AccessibleStringProperty::Enabled) != "false"
        })
        .collect()
}

/// Tab until the focus comes back round: the accessible element of every stop, in order.
fn walk(ui: &ConfigWindow) -> Vec<ItemRc> {
    let mut seen = Vec::new();
    let mut stops = Vec::new();
    for _ in 0..500 {
        press(ui, Key::Tab);
        let item = WindowInner::from_pub(ui.window()).focus_item.borrow().upgrade().expect("Tab lands somewhere");
        if seen.contains(&item) {
            return stops;
        }
        seen.push(item.clone());
        stops.push(nearest_accessible_item(item));
    }
    panic!("Tab never came back round");
}

/// Tab to the element called `name` with `role`.
fn tab_to(ui: &ConfigWindow, name: &str, role: AccessibleRole) {
    for _ in 0..500 {
        press(ui, Key::Tab);
        if focused(ui).is_some_and(|f| label(&f) == name && f.accessible_role() == role) {
            return;
        }
    }
    panic!("Tab never reached {role:?} {name:?}");
}

fn is_inside(item: &ItemRc, stop: &ItemRc) -> bool {
    let mut at = item.parent_item(ParentItemTraversalMode::StopAtPopups);
    while let Some(parent) = at {
        if parent == *stop {
            return true;
        }
        at = parent.parent_item(ParentItemTraversalMode::StopAtPopups);
    }
    false
}

fn element(ui: &ConfigWindow, name: &str, role: AccessibleRole) -> ElementHandle {
    let found: Vec<_> =
        ElementHandle::find_by_accessible_label(ui, name).filter(|e| e.accessible_role() == Some(role)).collect();
    assert_eq!(found.len(), 1, "exactly one {role:?} called {name:?}");
    found.into_iter().next().unwrap()
}

// ------------------------------------------------------------------------ Tab (story 61, 63)

#[test]
fn tab_reaches_every_control_of_each_tab_in_document_order_and_each_stop_is_named() {
    let pump = Pump::new();
    let (ui, _) = window(&pump);
    for (tab, name) in [
        (1, "Layout"),
        (0, "Appearance"),
        (2, "Workspaces"),
        (3, "Motion"),
        (8, "Input"),
        (4, "Overview"),
        (7, "Shelf"),
        (9, "Bindings"),
        (5, "Rules"),
        (10, "Program"),
    ] {
        ui.set_tab(tab);
        let stops = walk(&ui);
        assert!(stops.len() > 3, "{name}: {} stops", stops.len());

        // Named, and a value where the control has one.
        for stop in &stops {
            assert!(!label(stop).is_empty(), "{name}: a stop with no accessible label: {}", describe(stop));
            match stop.accessible_role() {
                AccessibleRole::Slider | AccessibleRole::Combobox | AccessibleRole::RadioGroup | AccessibleRole::TabList => {
                    assert!(!prop(stop, AccessibleStringProperty::Value).is_empty(), "{name}: no value on {}", describe(stop))
                }
                AccessibleRole::Switch => {
                    assert!(!prop(stop, AccessibleStringProperty::Checked).is_empty(), "{name}: {}", describe(stop))
                }
                _ => {}
            }
        }

        // Every control on screen is a stop, or sits in a stop that arrows move through (a
        // radio group's words, a list's rows, the tab row's tabs).
        for control in interactive(&ui) {
            assert!(
                stops.contains(&control) || stops.iter().any(|s| is_inside(&control, s)),
                "{name}: Tab and arrows never reach {}",
                describe(&control)
            );
        }

        // In document order - the markup's reading order - once round from the first.
        let all = items(&ui);
        let mut at: Vec<usize> = stops.iter().map(|s| all.iter().position(|i| i == s).expect("in the tree")).collect();
        let first = at.iter().enumerate().min_by_key(|(_, p)| **p).unwrap().0;
        at.rotate_left(first);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{name}: Tab jumps back in the document: {at:?}");
    }
}

#[test]
fn on_the_settings_pages_tab_goes_down_the_page() {
    let pump = Pump::new();
    let (ui, _) = window(&pump);
    for tab in [0, 1, 2, 3, 8, 4, 7, 10] {
        ui.set_tab(tab);
        let stops = walk(&ui);
        let top = |i: &ItemRc| i.map_to_window(i.geometry().origin).y;
        let all = items(&ui);
        let mut stops: Vec<_> = stops.into_iter().collect();
        stops.sort_by_key(|s| all.iter().position(|i| i == s));
        // The tab row, then the page, then the bottom strip: each stop at or below the last
        // (a few pixels of slack for controls centred on one row).
        for w in stops.windows(2) {
            assert!(top(&w[1]) + 4.0 >= top(&w[0]), "tab {tab}: {} is above {}", describe(&w[1]), describe(&w[0]));
        }
    }
}

#[test]
fn a_control_tabbed_to_below_the_fold_is_scrolled_into_view() {
    let pump = Pump::new();
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1000.0, 520.0));
    wire(&ui, |_| {});
    show(&ui, &pump.snapshot());

    // Appearance is the longest page; its last row starts below the fold.
    ui.set_tab(0);
    tab_to(&ui, "Window corners", AccessibleRole::Combobox);
    let switch = focused(&ui).unwrap();
    let origin = switch.map_to_window(switch.geometry().origin);
    let size = switch.geometry().size;
    assert!(origin.y >= 0.0 && origin.y + size.height <= 520.0, "the switch at y {} is out of the 520 px window", origin.y);
}

// ------------------------------------------------------------ Space, Enter, arrows (62)

#[test]
fn space_and_enter_on_a_focused_control_say_its_intent() {
    let mut pump = Pump::new();
    let (ui, said) = window(&pump);

    ui.set_tab(10);
    tab_to(&ui, "Open log", AccessibleRole::Button);
    press(&ui, Key::Space);
    press(&ui, Key::Return);
    assert_eq!(*said.borrow(), vec![Intent::OpenLog, Intent::OpenLog]);
    said.borrow_mut().clear();

    tab_to(&ui, "Start with Windows", AccessibleRole::Switch);
    press(&ui, Key::Space);
    assert_eq!(*said.borrow(), vec![Intent::SetAutostart(true)]);
    said.borrow_mut().clear();

    ui.set_tab(1);
    tab_to(&ui, "Density: Compact", AccessibleRole::RadioButton);
    press(&ui, Key::Return);
    let compact = niriwin::model::settings::density_presets().iter().position(|p| p.name == "Compact").unwrap();
    assert_eq!(*said.borrow(), vec![Intent::ApplyPreset(PresetAxis::Density, compact)]);
    pump.answer(&ui, &said);

    // Enter on Apply, now that there is something to write.
    tab_to(&ui, "Apply", AccessibleRole::Button);
    press(&ui, Key::Return);
    assert_eq!(*said.borrow(), vec![Intent::Apply]);
}

#[test]
fn arrows_move_through_the_side_menu_a_choice_and_a_rail() {
    let pump = Pump::new();
    let (ui, said) = window(&pump);

    tab_to(&ui, "Sections", AccessibleRole::TabList);
    press(&ui, Key::DownArrow);
    assert_eq!(ui.get_tab(), 1);
    press(&ui, Key::DownArrow);
    assert_eq!(ui.get_tab(), 2, "Workspaces follows Layout");
    press(&ui, Key::DownArrow);
    assert_eq!(ui.get_tab(), 3, "Motion follows Workspaces");
    press(&ui, Key::UpArrow);
    assert_eq!(ui.get_tab(), 2);
    press(&ui, Key::End);
    assert_eq!(ui.get_tab(), 10, "End is the last section");
    press(&ui, Key::DownArrow);
    assert_eq!(ui.get_tab(), 10, "the menu does not wrap");
    press(&ui, Key::RightArrow);
    assert_eq!(ui.get_tab(), 10, "Left / Right are not the menu's");
    press(&ui, Key::Home);
    assert_eq!(ui.get_tab(), 0, "Home is the first");
    press(&ui, Key::UpArrow);
    assert_eq!(ui.get_tab(), 0);
    ui.set_tab(6);
    press(&ui, Key::DownArrow);
    assert_eq!(ui.get_tab(), 7, "Shelf follows Shell");
    ui.set_tab(5);
    assert_eq!(prop(&focused(&ui).unwrap(), AccessibleStringProperty::Value), "Rules", "the menu says where it is");

    ui.set_tab(5);
    tab_to(&ui, "Rules", AccessibleRole::List);
    assert_eq!(ui.get_rule_current(), 0);
    press(&ui, Key::DownArrow);
    assert_eq!(ui.get_rule_current(), 1, "Down chooses the next rule");

    ui.set_tab(1);
    let words = ["1/3", "1/2", "2/3", "full"];
    let shown = element(&ui, "Default window width", AccessibleRole::RadioGroup).accessible_value().unwrap();
    let next = words[words.iter().position(|w| *w == shown.as_str()).unwrap() + 1];
    tab_to(&ui, "Default window width", AccessibleRole::RadioGroup);
    said.borrow_mut().clear();
    press(&ui, Key::RightArrow);
    assert_eq!(*said.borrow(), vec![Intent::Edit("window.default-width", Value::Chosen(next))]);
}

#[test]
fn enter_on_the_rules_rail_closes_the_pick_card_as_a_press_on_its_row_does() {
    let mut pump = Pump::new();
    let (ui, said) = window(&pump);
    ui.set_tab(5);
    let stranger = niriwin::model::attrs::Identity {
        class: Some("Notepad".into()),
        exe: Some(r"C:\Windows\notepad.exe".into()),
        title: Some("Untitled".into()),
    };
    said.borrow_mut().extend([Intent::StartPick, Intent::Picked(Some(stranger))]);
    pump.answer(&ui, &said);
    assert!(ui.get_has_card());

    tab_to(&ui, "Rules", AccessibleRole::List);
    press(&ui, Key::Return);
    assert_eq!(*said.borrow(), vec![Intent::CloseReport]);
}

// ------------------------------------------------------------------- the focus ring (61)

#[test]
fn the_focus_ring_comes_with_tab_and_goes_with_the_mouse() {
    let pump = Pump::new();
    let (ui, _) = window(&pump);
    let keyboard = ui.global::<Keyboard>();
    assert!(!keyboard.get_used(), "no ring before any key");

    ui.set_tab(10);
    tab_to(&ui, "Open log", AccessibleRole::Button);
    assert!(keyboard.get_used(), "Tab shows the ring");

    element(&ui, "Dump refusals", AccessibleRole::Button).mock_single_click(slint::platform::PointerEventButton::Left);
    assert!(!keyboard.get_used(), "a click takes it away");

    press(&ui, Key::Tab);
    assert!(keyboard.get_used(), "and Tab brings it back");
}

// ------------------------------------------------------------------------ the Esc order (8)

#[test]
fn esc_leaves_a_text_edit_before_it_closes_the_window() {
    let pump = Pump::new();
    let (ui, said) = window(&pump);
    ui.set_tab(8);
    let width = element(&ui, "KeyTip letters", AccessibleRole::TextInput);
    let shown = width.accessible_value().unwrap();

    tab_to(&ui, "KeyTip letters", AccessibleRole::TextInput);
    type_text(&ui, "12");
    assert_ne!(width.accessible_value().unwrap(), shown, "the draft shows while typing");

    press(&ui, Key::Escape);
    assert!(said.borrow().is_empty(), "the first Esc only leaves the edit: {:?}", said.borrow());
    assert_eq!(width.accessible_value().unwrap(), shown, "the draft is gone");

    press(&ui, Key::Tab);
    assert!(said.borrow().is_empty(), "a discarded draft is not committed on the way out");
    press(&ui, Key::Escape);
    assert_eq!(*said.borrow(), vec![Intent::Closed], "the next Esc closes the window");
}

#[test]
fn esc_closes_an_open_drop_down_list_before_the_window() {
    let pump = Pump::new();
    let (ui, said) = window(&pump);
    let listed = |ui: &ConfigWindow| {
        ElementHandle::find_by_accessible_label(ui, "ctrl").any(|e| e.accessible_role() == Some(AccessibleRole::ListItem))
    };

    let words = ["win", "ctrl", "alt", "shift", "none"];
    ui.set_tab(8);
    let shown = element(&ui, "Mouse modifier", AccessibleRole::Combobox).accessible_value().unwrap();
    let next = words[words.iter().position(|w| *w == shown.as_str()).unwrap() + 1];

    tab_to(&ui, "Mouse modifier", AccessibleRole::Combobox);
    press(&ui, Key::Return);
    assert!(listed(&ui), "Enter opens the list");
    press(&ui, Key::DownArrow);
    assert_eq!(*said.borrow(), vec![Intent::Edit("mouse.mod", Value::Chosen(next))], "Down in the open list chooses");
    said.borrow_mut().clear();
    press(&ui, Key::Return);
    assert!(!listed(&ui), "Enter closes it on the choice");
    assert!(focused(&ui).is_some_and(|f| label(&f) == "Mouse modifier"), "and the focus is back on the drop-down");

    press(&ui, Key::Return);
    assert!(listed(&ui));
    press(&ui, Key::Escape);
    assert!(!listed(&ui), "Esc closes the list");
    assert!(said.borrow().is_empty(), "and nothing else: {:?}", said.borrow());

    press(&ui, Key::Escape);
    assert_eq!(*said.borrow(), vec![Intent::Closed], "the next Esc closes the window");
}

#[test]
fn esc_while_picking_cancels_the_pick_even_from_a_field_mid_edit() {
    let mut pump = Pump::new();
    let (ui, said) = window(&pump);
    ui.set_tab(5);
    said.borrow_mut().push(Intent::StartPick);
    pump.answer(&ui, &said);
    assert!(ui.get_picking());

    tab_to(&ui, "Name", AccessibleRole::TextInput);
    type_text(&ui, "x");
    press(&ui, Key::Escape);
    assert_eq!(*said.borrow(), vec![Intent::CancelPick], "the pick goes first, and only the pick");
}

// ------------------------------------------------------ IME, selection, clipboard (64)

#[test]
fn a_japanese_ime_entry_lands_in_a_workspace_name() {
    let mut pump = Pump::new();
    let (ui, said) = window(&pump);
    ui.set_tab(2);

    tab_to(&ui, "Workspace 1 name", AccessibleRole::TextInput);
    ctrl(&ui, "a");
    press(&ui, Key::Delete);
    compose(&ui, "せってい");
    compose(&ui, "設定");
    commit(&ui, "設定");
    press(&ui, Key::Return);

    let expected = vec![NamedWorkspace { name: "設定".into(), output: None, slot: Some(0) }];
    assert_eq!(*said.borrow(), vec![Intent::Edit("workspace", Value::Workspaces(expected))]);
    pump.answer(&ui, &said);
    assert_eq!(element(&ui, "Workspace 1 name", AccessibleRole::TextInput).accessible_value().as_deref(), Some("設定"));
}

#[test]
fn select_all_copy_and_paste_carry_a_name_from_one_field_to_another() {
    let mut pump = Pump::new();
    let (ui, said) = window(&pump);
    ui.set_tab(2);

    tab_to(&ui, "Workspace 1 name", AccessibleRole::TextInput);
    ctrl(&ui, "a");
    ctrl(&ui, "c");
    tab_to(&ui, "Column 1 name", AccessibleRole::TextInput);
    ctrl(&ui, "a");
    ctrl(&ui, "v");
    press(&ui, Key::Return);

    let expected = vec![NamedColumn { name: "Mail".into(), tabbed: false }];
    assert_eq!(*said.borrow(), vec![Intent::Edit("column", Value::Columns(expected))], "copying said nothing");
    pump.answer(&ui, &said);
    assert_eq!(element(&ui, "Column 1 name", AccessibleRole::TextInput).accessible_value().as_deref(), Some("Mail"));
}

/// On a Cyrillic layout the keys under A, C and V type "ф", "с" and "м", and Slint matches its
/// shortcuts on the typed text: the field must still copy and paste by the key's place.
#[test]
fn clipboard_shortcuts_work_on_a_cyrillic_layout() {
    let mut pump = Pump::new();
    let (ui, said) = window(&pump);
    ui.set_tab(2);

    tab_to(&ui, "Workspace 1 name", AccessibleRole::TextInput);
    ctrl(&ui, "ф");
    ctrl(&ui, "с");
    tab_to(&ui, "Column 1 name", AccessibleRole::TextInput);
    ctrl(&ui, "ф");
    ctrl(&ui, "м");
    press(&ui, Key::Return);

    let expected = vec![NamedColumn { name: "Mail".into(), tabbed: false }];
    assert_eq!(*said.borrow(), vec![Intent::Edit("column", Value::Columns(expected))], "copying said nothing");
    pump.answer(&ui, &said);
}

/// `rule-exceptions/04`: Tab runs the parent's controls, then exception 1, exception 2, then
/// "+ Exception" - the sub-cards in reading order.
#[test]
fn tab_runs_through_the_exception_sub_cards_in_reading_order() {
    let cfg = Config::parse(
        "[[window-rule]]\nname = \"tg\"\nopen-on-workspace = \"web\"\nmatch = { exe-ends-with = \"Telegram.exe\" }\n\
         [[window-rule.except]]\nmatch = { title-contains = \"Media\" }\nfloating = true\n\
         [[window-rule.except]]\nmatch = { title-contains = \"Call\" }\nexclude = true\n",
    );
    let pump = Pump { session: Session::new(&cfg), live: cfg };
    let (ui, _said) = window(&pump);
    ui.set_tab(5);
    let stops: Vec<String> = walk(&ui).iter().map(label).collect();
    let at = |name: &str| stops.iter().position(|s| s == name).unwrap_or_else(|| panic!("Tab never reached {name:?}: {stops:?}"));
    assert!(at("Name") < at("Delete exception 1"), "{stops:?}");
    assert!(at("Add an effect") < at("Delete exception 1"), "{stops:?}");
    assert!(at("Delete exception 1") < at("Delete exception 2"), "{stops:?}");
    assert!(at("Delete exception 2") < at("Add an exception"), "{stops:?}");
}
