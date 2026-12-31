//! **Distinct labels, floating size as sliders** (configurator-sidebar ticket 07, story 24):
//! no two controls in the window share an accessible label, and the floating window's width
//! and height are sliders that say their px while dragged.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::ControlFlow;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use i_slint_core::accessibility::AccessibleStringProperty;
use i_slint_core::items::ItemRc;
use i_slint_core::window::WindowInner;
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::Value;
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::platform::{PointerEventButton::Left, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

const TABS: i32 = 11;
const LAYOUT: i32 = 1;

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |i| sink.borrow_mut().push(i));
    let cfg = Config::default();
    show(&ui, &Session::new(&cfg).snapshot(&cfg));
    (ui, said)
}

fn label(item: &ItemRc) -> String {
    item.accessible_string_property(AccessibleStringProperty::Label).map(|s| s.to_string()).unwrap_or_default()
}

#[test]
fn no_label_is_worn_by_two_controls_of_the_window() {
    let (ui, _) = window();
    let controls = [
        AccessibleRole::Slider,
        AccessibleRole::Switch,
        AccessibleRole::Checkbox,
        AccessibleRole::Combobox,
        AccessibleRole::RadioGroup,
        AccessibleRole::TextInput,
        AccessibleRole::List,
    ];
    // label -> (tab, role) of every control wearing it.
    let mut worn: BTreeMap<String, Vec<(i32, AccessibleRole)>> = BTreeMap::new();
    // The Shell tab's parts are pages of their own, and the builder another.
    let shell = 6;
    let views = (0..TABS).filter(|t| *t != shell).map(|t| (t, 0, false)).chain((0..4).map(|p| (shell, p, false))).chain([(shell, 0, true)]);
    for (view, (tab, part, studio)) in views.enumerate() {
        ui.set_tab(tab);
        ui.set_shell_part(part);
        ui.set_studio(studio);
        // The skin stands over every part of the Shell tab: one control, seen again.
        let again = tab == shell && (part > 0 || studio);
        let root = ItemRc::new_root(WindowInner::from_pub(ui.window()).component());
        root.visit_descendants(|i| {
            if i.is_visible() && i.is_accessible() && controls.contains(&i.accessible_role()) && !label(i).is_empty() && !(again && matches!(label(i).as_str(), "Skin" | "Shell part")) {
                worn.entry(label(i)).or_default().push((view as i32, i.accessible_role()));
            }
            ControlFlow::<()>::Continue(())
        });
    }
    let twice: Vec<_> = worn.iter().filter(|(_, at)| at.len() > 1).collect();
    assert!(twice.is_empty(), "labels worn by more than one control: {twice:?}");
}

#[test]
fn the_look_alike_labels_are_told_apart() {
    for id in [
        "Bar corner rounding", "Pill rounding", "Frame corner rounding", "Frame corner smoothing", "Bar opacity",
        "Gap between widgets", "Bar light or dark", "Use the shelf",
    ] {
        let known = niriwin::model::settings::entries().iter().any(|e| e.label == id)
            || niriwin::model::bar_style::TOKENS.iter().any(|t| t.label == id);
        assert!(known, "no setting is called {id:?}");
    }
}

#[test]
fn dragging_the_floating_width_slider_says_an_edit_per_step_and_the_px_follows() {
    let (ui, said) = window();
    ui.set_tab(LAYOUT);
    let slider = ElementHandle::find_by_accessible_label(&ui, "Floating window width")
        .find(|e| e.accessible_role() == Some(AccessibleRole::Slider))
        .expect("the floating width is a slider");
    let (at, size) = (slider.absolute_position(), slider.size());
    let y = at.y + size.height / 2.0;
    let x = |f: f32| at.x + 8.0 + (size.width - 16.0) * f;
    let w = ui.window();
    w.dispatch_event(WindowEvent::PointerPressed { position: LogicalPosition::new(x(0.2), y), button: Left });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x(0.5), y) });
    w.dispatch_event(WindowEvent::PointerMoved { position: LogicalPosition::new(x(0.8), y) });
    w.dispatch_event(WindowEvent::PointerReleased { position: LogicalPosition::new(x(0.8), y), button: Left });

    let sent: Vec<f64> = said
        .borrow()
        .iter()
        .filter_map(|i| match i {
            Intent::Edit("layout.floating-width", Value::Text(t)) => t.parse().ok(),
            _ => None,
        })
        .collect();
    assert!(sent.len() >= 2, "an edit per step: {sent:?}");
    assert!(sent.windows(2).all(|p| p[0] < p[1]), "rising with the drag: {sent:?}");
    let last = sent.last().unwrap();
    let shown = slider.accessible_value().expect("the slider has a value");
    assert_eq!(shown.as_str(), last.to_string(), "the slider shows the last step");
    assert!(
        ElementHandle::find_by_accessible_label(&ui, &format!("{last} px")).next().is_some(),
        "the px text follows: {last} px"
    );
}
