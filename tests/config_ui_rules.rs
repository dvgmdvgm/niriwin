//! **The Rules tab, headless** (`configurator-port/10`): the rail of rules, the chosen
//! rule's panel, its locks, delete and Undo, Add and Copy as TOML - driven through Slint's
//! testing backend the way `config_ui_bindings.rs` drives Bindings. Controls are found by
//! their accessible labels; what comes out is the intents [`wire`] emitted, and where it
//! matters they go through the real `Session` and back.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::attrs::Identity;
use niriwin::model::config::{Config, Output};
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::model::ids::MonitorId;
use niriwin::model::rules::{Field, Op};
use niriwin::model::settings::Value;
use niriwin::shell::config_ui::{show, wire, ChoiceData, ConfigWindow};
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};

const RULES: &str = r#"
    [[column]]
    name = "chat"

    [[window-rule]]
    name = "browser"
    floating = true
    floating-size = "1200x800"
    match = { exe-equals = 'C:\Apps\firefox.exe', class-not-contains = "Dialog" }

    [[window-rule]]
    open-on-workspace = "web"
    match = { title-contains = "Gmail" }

    [[window-rule]]
    name = "terminal"
    floating = false
    default-width = "1/2"
    match = { exe-ends-with = "wt.exe" }
"#;

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 6000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(5);
    (ui, said)
}

/// The pump's half, in miniature: a session, its live config and the monitors connected.
struct Pump {
    session: Session,
    live: Config,
    /// The open windows the pump's rescan hands the snapshot.
    windows: Vec<Identity>,
}

impl Pump {
    fn new(text: &str) -> Self {
        let cfg = Config::parse(text);
        Pump { session: Session::new(&cfg), live: cfg, windows: Vec::new() }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            outputs: vec![
                Output { name: r"\\.\DISPLAY1".into(), id: MonitorId(1), primary: true, key: None, label: None },
                Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: false, key: None, label: None },
            ],
            windows: self.windows.clone(),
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

fn labelled(ui: &ConfigWindow, text: &str, role: AccessibleRole) -> ElementHandle {
    let found: Vec<_> = ElementHandle::find_by_accessible_label(ui, text)
        .filter(|e| e.accessible_role() == Some(role))
        .collect();
    assert_eq!(found.len(), 1, "exactly one {role:?} called {text:?}");
    found.into_iter().next().unwrap()
}

fn rows(ui: &ConfigWindow) -> Vec<ElementHandle> {
    ElementHandle::query_descendants(&labelled(ui, "Rules", AccessibleRole::List))
        .match_accessible_role(AccessibleRole::ListItem)
        .find_all()
}

fn row(ui: &ConfigWindow, title: &str) -> ElementHandle {
    labelled(ui, title, AccessibleRole::ListItem)
}

fn button(ui: &ConfigWindow, label: &str) -> ElementHandle {
    labelled(ui, label, AccessibleRole::Button)
}

fn field(ui: &ConfigWindow, label: &str) -> ElementHandle {
    labelled(ui, label, AccessibleRole::TextInput)
}

fn dropdown(ui: &ConfigWindow, label: &str) -> ElementHandle {
    labelled(ui, label, AccessibleRole::Combobox)
}

fn shows_text(ui: &ConfigWindow, text: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, text).next().is_some()
}

fn ruled(index: usize, inner: Value) -> Value {
    Value::Ruled { index, inner: Box::new(inner) }
}

fn text(index: usize, t: &str) -> Value {
    ruled(index, Value::Text(t.into()))
}

#[test]
fn the_rail_lists_every_rule_numbered_with_its_consequence_and_the_first_is_chosen() {
    let (ui, said) = window();
    show(&ui, &Pump::new(RULES).snapshot());

    let all = rows(&ui);
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].accessible_label().as_deref(), Some("browser"));
    assert_eq!(all[0].accessible_description().as_deref(), Some("floating"), "the consequence, not the executable");
    assert_eq!(all[0].accessible_item_selected(), Some(true));
    // No name: what it catches; the second line is what it does.
    assert_eq!(all[1].accessible_label().as_deref(), Some(r#"title contains "Gmail""#));
    assert_eq!(all[1].accessible_description().as_deref(), Some("workspace web"));
    assert_eq!(all[2].accessible_description().as_deref(), Some("width 1/2, in a column"));
    let ranks: Vec<i32> = ui.get_rule_rows().iter().map(|r| r.rank).collect();
    assert_eq!(ranks, [1, 2, 3], "1-based, top wins");
    assert!(shows_text(&ui, "Priority — top wins"));
    assert!(!shows_text(&ui, "A rule is saved with the rest of your settings"), "the header paragraph is gone");
    for title in ["browser", "terminal"] {
        assert!(!shows_text(&ui, &format!("Remove {title}")), "rail rows carry no remove button");
    }
    assert!(said.borrow().is_empty());
}

fn radio(ui: &ConfigWindow, label: &str) -> ElementHandle {
    labelled(ui, label, AccessibleRole::RadioGroup)
}

/// The phrase each condition chip says, in order.
/// Each condition card as `field / operator / value`, read from the controls on it.
fn cards(ui: &ConfigWindow) -> Vec<String> {
    (1..=ui.get_rule_conditions().row_count())
        .map(|n| {
            let get = |what: &str, role| labelled(ui, &format!("Condition {n} {what}"), role).accessible_value().unwrap().to_string();
            format!(
                "{} / {} / {}",
                get("field", AccessibleRole::Combobox),
                get("operator", AccessibleRole::Combobox),
                get("value", AccessibleRole::TextInput)
            )
        })
        .collect()
}

/// A rule setting every effect there is (a declared column to move to, and a second monitor).
const ALL_SET: &str = r#"
    [[column]]
    name = "chat"

    [[column]]
    name = "mail"

    [[window-rule]]
    open-on-workspace-slot = 2
    open-on-output = '\\.\DISPLAY1'
    open-in-column = "chat"
    default-width = "1/3"
    floating = false
    inhibit-binds = true
    sticky = true
    hold-focus = true
    corners = "small"
    match = { class-equals = "X" }
"#;

#[test]
fn choosing_a_rule_shows_it_in_the_panel() {
    let (ui, said) = window();
    show(&ui, &Pump::new(RULES).snapshot());

    // The float rule: Layer and its rectangle, nothing it does not set.
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some("browser"));
    assert_eq!(radio(&ui, "Layer").accessible_value().as_deref(), Some("Float"));
    assert_eq!(field(&ui, "Initial width").accessible_value().as_deref(), Some("1200"));
    assert_eq!(field(&ui, "Initial height").accessible_value().as_deref(), Some("800"));
    for unset in ["Workspace", "Monitor", "Column", "Width"] {
        assert!(absent(&ui, unset), "{unset} is not set, so it has no row");
    }
    // Every condition is a card of its own, all showing at once.
    assert_eq!(cards(&ui), [r"Executable / Equals / C:\Apps\firefox.exe", "Class / Does not contain / Dialog"]);

    row(&ui, "terminal").invoke_accessible_default_action();
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some("terminal"));
    assert_eq!(radio(&ui, "Layer").accessible_value().as_deref(), Some("Tile"));
    assert_eq!(radio(&ui, "Width").accessible_value().as_deref(), Some("1/2"));
    assert!(absent(&ui, "Column") && absent(&ui, "Initial width"), "no column set, no rectangle for a Tile rule");
    assert_eq!(cards(&ui), [r"Executable / Ends with / wt.exe"]);

    row(&ui, r#"title contains "Gmail""#).invoke_accessible_default_action();
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some(""));
    assert_eq!(dropdown(&ui, "Workspace").accessible_value().as_deref(), Some("web"));
    assert!(absent(&ui, "Layer") && absent(&ui, "Width"));
    assert!(said.borrow().is_empty(), "choosing is not an edit");
}

/// The old bands are gone: no Action drop-down, no Always switches, no float band, no "(none)".
#[test]
fn the_old_bands_are_gone() {
    let (ui, _) = window();
    show(&ui, &Pump::new(ALL_SET).snapshot());
    for gone in ["Action", "Never manage this window", "Floating", "Stack group", "FLOAT SETTINGS", "ALWAYS", "WIDTH", "Conditions"] {
        assert!(absent(&ui, gone), "{gone}");
    }
    for options in [ui.get_rule_workspace().options, ui.get_rule_monitor().options, ui.get_rule_column().options] {
        assert!(options.iter().all(|o| o != "(none)"));
    }
}

/// Every effect row's control says its edit for the chosen rule, and its cross says the clearing one.
#[test]
fn each_effect_control_says_its_edit_and_its_cross_stops_it() {
    let (ui, said) = window();
    show(&ui, &Pump::new(ALL_SET).snapshot());

    field(&ui, "Name").set_accessible_value("shell");
    for word in ["Float", "Don't manage", "Default"] {
        radio(&ui, "Layer").set_accessible_value(word);
    }
    dropdown(&ui, "Workspace").set_accessible_value("3");
    dropdown(&ui, "Monitor").set_accessible_value(r"\\.\DISPLAY2");
    dropdown(&ui, "Column").set_accessible_value("mail");
    radio(&ui, "Width").set_accessible_value("full");
    dropdown(&ui, "Corners").set_accessible_value("square");
    assert_eq!(
        *said.borrow(),
        vec![
            Intent::Edit("rule.name", text(0, "shell")),
            Intent::Edit("rule.action", text(0, "Float")),
            Intent::Edit("rule.action", text(0, "Exclude")),
            Intent::Edit("rule.action", text(0, "")),
            Intent::Edit("rule.open-on-workspace", text(0, "3")),
            Intent::Edit("rule.open-on-output", text(0, r"\\.\DISPLAY2")),
            Intent::Edit("rule.open-in-column", text(0, "mail")),
            Intent::Edit("rule.default-width", text(0, "full")),
            Intent::Edit("rule.corners", text(0, "square")),
        ]
    );
    said.borrow_mut().clear();

    // Keys and Every workspace are rows with no control: their cross is all they say.
    for (label, id) in [
        ("Layer", "rule.action"),
        ("Workspace", "rule.open-on-workspace"),
        ("Monitor", "rule.open-on-output"),
        ("Column", "rule.open-in-column"),
        ("Width", "rule.default-width"),
        ("Corners", "rule.corners"),
    ] {
        button(&ui, &format!("Stop setting {label}")).invoke_accessible_default_action();
        assert_eq!(said.borrow_mut().pop(), Some(Intent::Edit(id, text(0, ""))), "{label}");
    }
    for (label, id) in [
        ("Keys to the app", "rule.inhibit-binds"),
        ("Keep focus", "rule.hold-focus"),
    ] {
        button(&ui, &format!("Stop setting {label}")).invoke_accessible_default_action();
        assert_eq!(said.borrow_mut().pop(), Some(Intent::Edit(id, ruled(0, Value::Flag(false)))), "{label}");
    }
}

#[test]
fn the_float_rectangle_says_its_edit_on_a_float_rule() {
    let (ui, said) = window();
    show(&ui, &Pump::new(RULES).snapshot());
    for (label, id) in [
        ("Initial width", "rule.floating-w"),
        ("Initial height", "rule.floating-h"),
        ("Initial X", "rule.floating-x"),
        ("Initial Y", "rule.floating-y"),
    ] {
        field(&ui, label).set_accessible_value("40");
        assert_eq!(said.borrow_mut().pop(), Some(Intent::Edit(id, text(0, "40"))), "{label}");
    }
    assert!(ElementHandle::find_by_accessible_label(&ui, "Stop setting Float size & position").next().is_none(), "Layer is the way out");
}

/// Each card's controls edit the whole list with that row changed; `+ Condition` adds a card
/// that says nothing until it has a value; a card's cross removes it.
#[test]
fn the_condition_cards_say_the_whole_list() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    let exe = (Field::Exe, Op::Equals, false, r"C:\Apps\firefox.exe".to_string());
    let dialog = (Field::Class, Op::Contains, true, "Dialog".to_string());
    let list = |items: Vec<(Field, Op, bool, String)>| Intent::Edit("rule.conditions", ruled(0, Value::Conditions(items)));

    dropdown(&ui, "Condition 2 operator").set_accessible_value("Starts with");
    assert_eq!(said.borrow_mut().pop(), Some(list(vec![exe.clone(), (Field::Class, Op::StartsWith, false, "Dialog".into())])));
    field(&ui, "Condition 2 value").set_accessible_value("Popup");
    assert_eq!(said.borrow_mut().pop(), Some(list(vec![exe.clone(), (Field::Class, Op::Contains, true, "Popup".into())])));

    button(&ui, "Add a condition").invoke_accessible_default_action();
    assert_eq!(cards(&ui).len(), 3, "an empty card joins the two");
    assert_eq!(dropdown(&ui, "Condition 3 field").accessible_value().as_deref(), Some("Executable"));
    assert_eq!(button(&ui, "Add a condition").accessible_enabled(), Some(false), "one empty card at a time");
    dropdown(&ui, "Condition 3 field").set_accessible_value("Class");
    assert_eq!(dropdown(&ui, "Condition 3 field").accessible_value().as_deref(), Some("Class"));
    assert!(said.borrow().is_empty(), "a new card with no value says nothing");
    field(&ui, "Condition 3 value").set_accessible_value("MozillaWindowClass");
    assert_eq!(
        *said.borrow(),
        vec![list(vec![exe.clone(), dialog.clone(), (Field::Class, Op::Equals, false, "MozillaWindowClass".into())])]
    );
    pump.answer(&ui, &said);
    assert_eq!(field(&ui, "Condition 3 value").accessible_value().as_deref(), Some("MozillaWindowClass"));
    assert_eq!(cards(&ui).len(), 3, "the empty card became the rule's own");
    assert_eq!(button(&ui, "Add a condition").accessible_enabled(), Some(true));

    button(&ui, "Remove condition 1").invoke_accessible_default_action();
    assert_eq!(
        said.borrow_mut().pop(),
        Some(list(vec![dialog, (Field::Class, Op::Equals, false, "MozillaWindowClass".into())]))
    );

    // An empty card discarded by its cross says nothing either.
    button(&ui, "Add a condition").invoke_accessible_default_action();
    button(&ui, "Remove condition 4").invoke_accessible_default_action();
    assert!(absent(&ui, "Condition 4 field") && absent(&ui, "Remove condition 4"));
    assert!(said.borrow().is_empty());
}

/// **The cards fit the window at its narrowest** (A-1c): Field, Operator and Value on one line
/// inside the card, the value taking what is left, the cross at the corner, and `+ Condition`
/// on the heading's line beside `from a window`.
#[test]
fn a_condition_card_keeps_its_three_controls_on_one_line_at_the_minimum_width() {
    let (ui, _) = window();
    ui.window().set_size(slint::LogicalSize::new(720.0, 6000.0));
    // The narrow rule follows a change of width, which the event loop delivers.
    slint::platform::update_timers_and_animations();
    show(&ui, &Pump::new(RULES).snapshot());
    let top = |e: &ElementHandle| e.absolute_position().y;
    let (f, o, v) = (dropdown(&ui, "Condition 1 field"), dropdown(&ui, "Condition 1 operator"), field(&ui, "Condition 1 value"));
    assert_eq!((top(&f), top(&o)), (top(&v), top(&v)), "one line");
    let right = |e: &ElementHandle| e.absolute_position().x + e.size().width;
    assert!(right(&f) <= o.absolute_position().x && right(&o) <= v.absolute_position().x, "side by side, not overlapping");
    assert!(v.size().width >= 60.0, "the value keeps room to type: {}", v.size().width);
    let cross = button(&ui, "Remove condition 1");
    assert!(cross.absolute_position().y + cross.size().height <= top(&v), "the cross sits above the row of controls, at the card's corner");
    assert!(right(&cross) >= right(&v), "and reaches the card's right edge");
    assert!(right(&cross) <= 720.0 - 24.0, "inside the window's margin, which the rail keeps too");
    let (add, pick) = (button(&ui, "Add a condition"), button(&ui, "⌖ from a window"));
    assert!(add.absolute_position().y < top(&f) && pick.absolute_position().y < top(&f), "the heading's doors are above the cards");
    assert!((add.absolute_position().y + add.size().height / 2.0 - pick.absolute_position().y - pick.size().height / 2.0).abs() < 2.0, "on one line");
    assert!(add.absolute_position().x < pick.absolute_position().x && add.absolute_position().x > f.absolute_position().x + 40.0, "right-aligned, not at the heading");
}

/// The Layer control writes the rule.action words; Default takes the row away.
#[test]
fn the_layer_control_follows_the_rule_and_default_takes_the_row_away() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    row(&ui, "terminal").invoke_accessible_default_action();
    assert_eq!(radio(&ui, "Layer").accessible_value().as_deref(), Some("Tile"));
    assert!(absent(&ui, "Never manage this window") && absent(&ui, "Floating"), "the switches are gone");

    radio(&ui, "Layer").set_accessible_value("Don't manage");
    pump.answer(&ui, &said);
    assert_eq!(radio(&ui, "Layer").accessible_value().as_deref(), Some("Don't manage"));
    radio(&ui, "Layer").set_accessible_value("Float");
    pump.answer(&ui, &said);
    assert_eq!(radio(&ui, "Layer").accessible_value().as_deref(), Some("Float"));
    assert_eq!(field(&ui, "Initial width").accessible_enabled(), Some(true), "Float shows the rectangle");
    radio(&ui, "Layer").set_accessible_value("Sticky");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("rule.action", text(2, "Sticky"))));
    pump.answer(&ui, &said);
    assert_eq!(radio(&ui, "Layer").accessible_value().as_deref(), Some("Sticky"));
    assert_eq!(field(&ui, "Initial width").accessible_enabled(), Some(true), "a sticky window floats too");
    radio(&ui, "Layer").set_accessible_value("Default");
    pump.answer(&ui, &said);
    assert!(absent(&ui, "Layer") && absent(&ui, "Initial width"), "no Layer set, no rectangle");
}

/// `+ Add effect` lists what applies, each with its description, and adding sends the default.
#[test]
fn the_add_menu_lists_only_what_applies_and_adding_sends_the_default() {
    let (ui, said) = window();
    let mut pump = Pump::new("[[column]]\nname = \"chat\"\n[[window-rule]]\nmatch = { class-equals = \"X\" }\n");
    show(&ui, &pump.snapshot());
    assert!(absent(&ui, "Add Layer"), "closed until asked");

    let all = ["Layer", "Workspace", "Monitor", "Column", "Width", "Keys to the app"];
    button(&ui, "Add an effect").invoke_accessible_default_action();
    for label in all {
        button(&ui, &format!("Add {label}"));
    }
    assert!(shows_text(&ui, "Tile it, float it, keep it on every workspace, or leave it alone"), "each entry says what it does");

    for (label, edit) in [
        ("Layer", Intent::Edit("rule.action", text(0, "Tile"))),
        ("Workspace", Intent::Edit("rule.open-on-workspace", text(0, "1"))),
        ("Monitor", Intent::Edit("rule.open-on-output", text(0, r"\\.\DISPLAY1"))),
        ("Column", Intent::Edit("rule.open-in-column", text(0, "chat"))),
        ("Width", Intent::Edit("rule.default-width", text(0, "1/2"))),
        ("Corners", Intent::Edit("rule.corners", text(0, "square"))),
        ("Keys to the app", Intent::Edit("rule.inhibit-binds", ruled(0, Value::Flag(true)))),
        ("Keep focus", Intent::Edit("rule.hold-focus", ruled(0, Value::Flag(true)))),
        ("Opacity", Intent::Edit("rule.opacity", text(0, "on"))),
    ] {
        if absent(&ui, &format!("Add {label}")) {
            button(&ui, "Add an effect").invoke_accessible_default_action();
        }
        button(&ui, &format!("Add {label}")).invoke_accessible_default_action();
        assert_eq!(*said.borrow(), vec![edit], "{label}");
        pump.answer(&ui, &said);
        assert!(shows_text(&ui, &format!("Stop setting {label}")), "{label} is now a row");
        assert!(absent(&ui, &format!("Add {label}")), "the menu closed");
    }
    button(&ui, "Add an effect").invoke_accessible_default_action();
    assert!(shows_text(&ui, "Nothing else applies."));
}

/// No Column or Width while the rule floats; no Column when none is declared.
#[test]
fn the_add_menu_leaves_out_column_and_width_while_float_and_column_when_none_is_declared() {
    let (ui, _) = window();
    show(&ui, &Pump::new(RULES).snapshot());
    button(&ui, "Add an effect").invoke_accessible_default_action();
    assert!(shows_text(&ui, "Add Workspace") && shows_text(&ui, "Add Keys to the app"));
    assert!(absent(&ui, "Add Column") && absent(&ui, "Add Width") && absent(&ui, "Add Layer"), "browser floats, Layer is set");

    row(&ui, r#"title contains "Gmail""#).invoke_accessible_default_action();
    button(&ui, "Add an effect").invoke_accessible_default_action();
    assert!(shows_text(&ui, "Add Monitor") && shows_text(&ui, "Add Width") && shows_text(&ui, "Add Column"));

    ui.set_rule_add_open(false);
    show(&ui, &Pump::new("[[window-rule]]\nmatch = { class-equals = \"X\" }\n").snapshot());
    button(&ui, "Add an effect").invoke_accessible_default_action();
    assert!(shows_text(&ui, "Add Width") && absent(&ui, "Add Column"), "no column declared");
}

/// A title condition leaves Layer and Keys to the app on offer: the rule's verdict is latched
/// per window, so nothing in the panel stands between them.
#[test]
fn a_title_rule_offers_layer_and_keys_to_the_app() {
    let (ui, _) = window();
    let pump = Pump::new(
        "[[window-rule]]
open-on-workspace = \"web\"
match = { class-equals = \"C\", title-contains = \"Gmail\" }
",
    );
    show(&ui, &pump.snapshot());
    button(&ui, "Add an effect").invoke_accessible_default_action();
    for offered in ["Add Layer", "Add Keys to the app", "Add Monitor"] {
        assert!(shows_text(&ui, offered), "{offered}");
    }
}

/// No conditions and no effects: two large choices stand in for the sentence.
#[test]
fn an_empty_rule_offers_pick_a_window_and_write_conditions() {
    let (ui, said) = window();
    let mut pump = Pump::new("[[window-rule]]\n");
    show(&ui, &pump.snapshot());
    assert!(absent(&ui, "When a window") && absent(&ui, "It will") && absent(&ui, "Add an effect"));

    button(&ui, "Pick a window").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartPickInto(0)], "arms the crosshair for this rule: the release appends");
    said.borrow_mut().clear();
    pump.answer(&ui, &said);

    button(&ui, "Write conditions").invoke_accessible_default_action();
    assert!(said.borrow().is_empty(), "an empty card says nothing");
    assert!(shows_text(&ui, "When a window") && shows_text(&ui, "It will"));
    assert_eq!(dropdown(&ui, "Condition 1 field").accessible_value().as_deref(), Some("Executable"));
    field(&ui, "Condition 1 value").set_accessible_value("x.exe");
    assert_eq!(said.borrow().len(), 1);

    // A rule with only conditions, or only an effect, is not empty.
    show(&ui, &Pump::new("[[window-rule]]\nfloating = true\n").snapshot());
    assert!(absent(&ui, "Pick a window") && shows_text(&ui, "It will"));
}

/// A conflict sits under the row it overrides, with the link and Move above.
#[test]
fn a_conflict_sits_under_the_effect_row_it_overrides() {
    let (ui, _) = window();
    let pump = Pump::new(
        "[[window-rule]]\nname = \"viewer\"\nfloating = true\nopen-on-workspace-slot = 1\nmatch = { class-equals = \"V\" }\n\
         [[window-rule]]\nfloating = false\nopen-on-workspace-slot = 1\nmatch = { exe-ends-with = \"x.exe\" }\n",
    );
    ui.set_rule_current(1);
    let viewer = Identity { class: Some("V".into()), exe: Some(r"C:\x.exe".into()), title: Some("One".into()) };
    show(&ui, &Snapshot { windows: vec![viewer], ..pump.snapshot() });
    ui.show().expect("shown on the testing backend");
    let y = |e: &ElementHandle| e.absolute_position().y;

    let layer = radio(&ui, "Layer");
    let workspace = dropdown(&ui, "Workspace");
    let conflict = labelled(&ui, "Layer is decided by #1 viewer for One", AccessibleRole::Text);
    assert!(y(&layer) < y(&conflict) && y(&conflict) < y(&workspace), "Layer's conflict is between Layer and Workspace");
    assert_eq!(ui.get_rule_conflicts().row_count(), 1);
    button(&ui, "Move above #1");
}

#[test]
fn delete_then_undo_puts_the_rule_back_and_chooses_it() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    let gmail = r#"title contains "Gmail""#;
    row(&ui, gmail).invoke_accessible_default_action();
    // Named by its conditions, as the retired window worded it.
    let deleted = format!("Rule deleted: {}.", pump.live.rules[1].describe());

    // The panel's Delete deletes the chosen rule; the rail has no button of its own.
    button(&ui, "Delete this rule").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::DeleteRule(1)]);
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui).len(), 2);
    assert!(shows_text(&ui, &deleted));
    assert!(shows_text(&ui, "1 unsaved edits"));

    button(&ui, "Undo the delete").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::UndoRuleDelete]);
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui).len(), 3);
    assert_eq!(row(&ui, gmail).accessible_item_selected(), Some(true), "the rule put back is chosen");
    assert!(!shows_text(&ui, &deleted));

    // Deleting the first rule chooses the one that takes its place.
    row(&ui, "browser").invoke_accessible_default_action();
    button(&ui, "Delete this rule").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::DeleteRule(0)]);
    pump.answer(&ui, &said);
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some(""), "the next rule is chosen");
}

#[test]
fn add_says_add_rule_and_chooses_the_new_rule() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());

    button(&ui, "Add a rule").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::AddRule]);
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui).len(), 4);
    assert_eq!(row(&ui, "any window").accessible_item_selected(), Some(true));
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some(""));
    assert!(shows_text(&ui, "Pick a window") && absent(&ui, "Layer"), "a new rule starts from the window");
}

fn ctrl_key(ui: &ConfigWindow, key: Key) {
    let w = ui.window();
    w.dispatch_event(WindowEvent::KeyPressed { text: Key::Control.into() });
    w.dispatch_event(WindowEvent::KeyPressed { text: key.into() });
    w.dispatch_event(WindowEvent::KeyReleased { text: key.into() });
    w.dispatch_event(WindowEvent::KeyReleased { text: Key::Control.into() });
}

fn move_intent(from: usize, to: usize) -> Intent {
    Intent::Edit("rule.move", ruled(from, Value::Selected(to)))
}

/// R-16: Ctrl+Up / Ctrl+Down move the chosen row; the moved rule stays chosen.
#[test]
fn ctrl_down_and_ctrl_up_move_the_chosen_row_and_it_stays_chosen() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    ui.show().expect("shown on the testing backend");
    // A click on the row puts the keyboard on the list.
    let first = row(&ui, "browser");
    press_at(&ui, &first);
    release_at(&ui, &first);
    said.borrow_mut().clear();

    ctrl_key(&ui, Key::DownArrow);
    assert_eq!(*said.borrow(), vec![move_intent(0, 1)]);
    pump.answer(&ui, &said);
    let titles: Vec<_> = rows(&ui).iter().map(|r| r.accessible_label().unwrap().to_string()).collect();
    assert_eq!(titles, ["title contains \"Gmail\"", "browser", "terminal"]);
    assert_eq!(row(&ui, "browser").accessible_item_selected(), Some(true), "the moved rule stays chosen");
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some("browser"));

    ctrl_key(&ui, Key::UpArrow);
    assert_eq!(*said.borrow(), vec![move_intent(1, 0)]);
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui)[0].accessible_label().as_deref(), Some("browser"));

    // Past either end there is nowhere to go.
    ctrl_key(&ui, Key::UpArrow);
    assert!(said.borrow().is_empty());
}

/// R-16: a row's handle is pressed, dragged over another row and let go there.
#[test]
fn dragging_a_handle_onto_another_row_says_the_move() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    ui.show().expect("shown on the testing backend");

    let (from, over) = (button(&ui, "Move browser"), row(&ui, "terminal"));
    press_at(&ui, &from);
    let (at, size) = (over.absolute_position(), over.size());
    let position = slint::LogicalPosition::new(from.absolute_position().x + 4.0, at.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Left });
    assert_eq!(*said.borrow(), vec![move_intent(0, 2)]);
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui)[2].accessible_label().as_deref(), Some("browser"));
    assert_eq!(row(&ui, "browser").accessible_item_selected(), Some(true), "the dragged rule is the chosen one");

    // Let go on its own row: nothing moved.
    let handle = button(&ui, "Move terminal");
    press_at(&ui, &handle);
    release_at(&ui, &handle);
    assert!(said.borrow().is_empty());
}

/// Review B1: an edit right after a move, before the snapshot comes back, is built from the
/// moved rule's own conditions - not from the neighbour that used to sit at that index.
#[test]
fn an_edit_right_after_a_move_carries_the_moved_rules_own_conditions() {
    let (ui, said) = window();
    let pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    ui.invoke_move_rule(0, 1);
    assert_eq!(ui.get_rule_current(), 1);
    said.borrow_mut().clear();
    ui.invoke_condition_removed(0);
    let dialog = (Field::Class, Op::Contains, true, "Dialog".to_string());
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.conditions", ruled(1, Value::Conditions(vec![dialog])))]);
}

#[test]
fn copy_as_toml_says_copy_rules_toml() {
    let (ui, said) = window();
    show(&ui, &Pump::new(RULES).snapshot());
    button(&ui, "Copy as TOML").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::CopyRulesToml]);
}

/// With no rules the panel explains what a rule is; Add is still there.
#[test]
fn with_no_rules_the_panel_explains_and_add_is_there() {
    let (ui, said) = window();
    let mut pump = Pump::new("");
    show(&ui, &pump.snapshot());
    assert!(rows(&ui).is_empty());
    assert_eq!(ui.get_rule_current(), -1);
    assert!(ElementHandle::find_by_accessible_label(&ui, "Name").next().is_none(), "no panel for no rule");

    button(&ui, "Add a rule").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui).len(), 1);
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some(""));
}

/// An unfamiliar live value is kept and marked, never replaced by one of the list's words.
#[test]
fn a_value_the_lists_do_not_know_is_kept_and_marked() {
    let (ui, _) = window();
    show(
        &ui,
        &Pump::new(
            r#"
            [[window-rule]]
            open-in-column = "gone"
            open-on-output = '\\.\DISPLAY9'
            match = { class-equals = "X" }
            "#,
        )
        .snapshot(),
    );
    assert_eq!(dropdown(&ui, "Column").accessible_value().as_deref(), Some("gone"));
    assert_eq!(dropdown(&ui, "Monitor").accessible_value().as_deref(), Some(r"\\.\DISPLAY9"));
    assert!(ui.get_rule_column().alarm && ui.get_rule_monitor().alarm);
    assert!(!ui.get_rule_width().alarm);
    // The gone monitor is the shown value only: the offers are the monitors connected now.
    let offers: Vec<String> = ui.get_rule_monitor().options.iter().map(|s| s.to_string()).collect();
    assert_eq!(offers, vec![r"\\.\DISPLAY1 (primary)", r"\\.\DISPLAY2", r"\\.\DISPLAY9"]);
}

/// **The monitor list is the monitors connected now, the primary marked** - the mark is the
/// list's, never the file's: choosing the primary writes its bare device name.
#[test]
fn the_monitor_list_marks_the_primary_and_writes_its_bare_name() {
    let (ui, said) = window();
    let mut pump = Pump::new(
        r#"[[window-rule]]
open-on-output = '\\.\DISPLAY2'
match = { class-equals = "X" }
"#,
    );
    show(&ui, &pump.snapshot());
    let offers = |ui: &ConfigWindow| -> Vec<String> { ui.get_rule_monitor().options.iter().map(|s| s.to_string()).collect() };
    assert_eq!(offers(&ui), vec![r"\\.\DISPLAY1 (primary)", r"\\.\DISPLAY2"]);

    // A screen reader naming the marked word writes the bare name too.
    dropdown(&ui, "Monitor").set_accessible_value(r"\\.\DISPLAY1 (primary)");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.open-on-output", text(0, r"\\.\DISPLAY1"))]);
    said.borrow_mut().clear();

    dropdown(&ui, "Monitor").invoke_accessible_decrement_action();
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.open-on-output", text(0, r"\\.\DISPLAY1"))]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[0].properties.output.as_deref(), Some(r"\\.\DISPLAY1"));
    assert_eq!(dropdown(&ui, "Monitor").accessible_value().as_deref(), Some(r"\\.\DISPLAY1 (primary)"));
    assert!(!ui.get_rule_monitor().alarm, "the primary is connected, not unfamiliar");

    // Unplugged while the window is open: the next snapshot's list follows, and the saved
    // monitor stays shown, flagged.
    show(&ui, &Snapshot { outputs: vec![Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: true, key: None, label: None }], ..pump.snapshot() });
    assert_eq!(offers(&ui), vec![r"\\.\DISPLAY2 (primary)", r"\\.\DISPLAY1"]);
    assert_eq!(dropdown(&ui, "Monitor").accessible_value().as_deref(), Some(r"\\.\DISPLAY1"));
    assert!(ui.get_rule_monitor().alarm);
}

/// **A keyed monitor is picked by its key**: the word shown is the list's, the value written
/// is the full key; a `DISPLAYn` already in the file is shown as written until re-picked.
#[test]
fn picking_a_keyed_monitor_writes_its_key() {
    let (ui, said) = window();
    let pump = Pump::new("[[window-rule]]\nopen-on-output = '\\\\.\\DISPLAY2'\nmatch = { class-equals = \"X\" }\n");
    let outputs = vec![
        Output { name: r"\\.\DISPLAY1".into(), id: MonitorId(1), primary: true, key: Some("SAM LC27G7xT H4ZNB02126".into()), label: None },
        Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: false, key: None, label: None },
    ];
    show(&ui, &Snapshot { outputs, ..pump.snapshot() });
    dropdown(&ui, "Monitor").set_accessible_value(r"\\.\DISPLAY1 (primary)");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.open-on-output", text(0, "SAM LC27G7xT H4ZNB02126"))]);
}

/// Twins are told apart by a position word, the primary still marked; a legacy `DISPLAYn`
/// value is shown as written (flagged) and a label writes its key.
#[test]
fn twin_monitors_are_labelled_by_position_and_a_label_writes_its_key() {
    let (ui, said) = window();
    let pump = Pump::new("[[window-rule]]\nopen-on-output = '\\\\.\\DISPLAY9'\nmatch = { class-equals = \"X\" }\n");
    let twin = |n: u64, primary, serial: &str, word: &str| Output {
        name: format!(r"\\.\DISPLAY{n}"),
        id: MonitorId(n),
        primary,
        key: Some(format!("SAM LC27G7xT {serial}")),
        label: Some(format!("LC27G7xT \u{00B7} {word}")),
    };
    let outputs = vec![twin(1, false, "A1", "left"), twin(2, true, "B2", "right")];
    show(&ui, &Snapshot { outputs, ..pump.snapshot() });
    let offers: Vec<String> = ui.get_rule_monitor().options.iter().map(|s| s.to_string()).collect();
    assert_eq!(offers, vec!["LC27G7xT \u{00B7} left", "LC27G7xT \u{00B7} right (primary)", r"\\.\DISPLAY9"]);
    dropdown(&ui, "Monitor").set_accessible_value("LC27G7xT \u{00B7} right (primary)");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.open-on-output", text(0, "SAM LC27G7xT B2"))]);
}

/// The accessible label of the mark a rail row wears when no program picture resolves.
const NO_ICON: &str = "No program icon";

/// The rail's icon is the executable's own - read from the file, through the bar's cache.
#[test]
fn a_rule_naming_a_real_executable_shows_its_icon_and_one_naming_none_shows_the_neutral_mark() {
    let (ui, _) = window();
    show(
        &ui,
        &Pump::new(
            r#"
            [[window-rule]]
            match = { exe-equals = 'C:\Windows\System32\notepad.exe' }

            [[window-rule]]
            match = { class-equals = "X" }

            [[window-rule]]
            match = { exe-ends-with = '\dopus.exe' }
            "#,
        )
        .snapshot(),
    );
    let rows = ui.get_rule_rows();
    assert!(rows.row_data(0).unwrap().icon.size().width > 0, "notepad has an icon");
    assert_eq!(rows.row_data(1).unwrap().icon.size().width, 0);
    assert_eq!(rows.row_data(2).unwrap().icon.size().width, 0, "a bare file name resolves to nothing");
    // The two rows without a picture carry the neutral mark instead.
    assert_eq!(ElementHandle::find_by_accessible_label(&ui, NO_ICON).count(), 2);
}

// ------------------------------------------------ Pick Window and its card (rules-redesign/04)

fn terminal() -> Identity {
    Identity {
        class: Some("CASCADIA_HOSTING_WINDOW_CLASS".into()),
        exe: Some(r"C:\Program Files\WindowsApps\wt.exe".into()),
        title: Some("管理者: PowerShell".into()),
    }
}

fn esc(ui: &ConfigWindow) {
    ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Escape.into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Escape.into() });
}

fn switch(ui: &ConfigWindow, label: &str) -> ElementHandle {
    labelled(ui, label, AccessibleRole::Switch)
}

fn absent(ui: &ConfigWindow, label: &str) -> bool {
    !shows_text(ui, label)
}

/// The labels of the buttons on the card, in order.
fn card_buttons(ui: &ConfigWindow) -> Vec<String> {
    ElementHandle::query_descendants(&labelled(ui, "Picked window", AccessibleRole::Groupbox))
        .match_accessible_role(AccessibleRole::Button)
        .find_all()
        .into_iter()
        .filter_map(|b| b.accessible_label().map(|l| l.to_string()))
        .collect()
}

/// A pump and window with the crosshair already answered by `id`: the card is up.
fn card_for(id: Identity, text: &str) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>, Pump) {
    let (ui, said) = window();
    let mut pump = Pump::new(text);
    show(&ui, &pump.snapshot());
    said.borrow_mut().extend([Intent::StartPick, Intent::Picked(Some(id))]);
    pump.answer(&ui, &said);
    (ui, said, pump)
}

/// Pick Window asks for the crosshair; while it is up the tab says how to use it, every door
/// is shut, and `Esc` takes it down rather than closing the window.
#[test]
fn pick_window_asks_for_the_crosshair_and_esc_leaves_it() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    ui.show().expect("shown on the testing backend");
    assert_eq!(button(&ui, "Pick Window").accessible_enabled(), Some(true));
    assert_eq!(button(&ui, "⌖ from a window").accessible_enabled(), Some(true));

    button(&ui, "Pick Window").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartPick]);
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Click any window to pick what should recognise it. Esc cancels."));
    assert_eq!(button(&ui, "Pick Window").accessible_enabled(), Some(false));
    assert_eq!(button(&ui, "⌖ from a window").accessible_enabled(), Some(false));

    esc(&ui);
    assert_eq!(*said.borrow(), vec![Intent::CancelPick], "Esc leaves the pick, not the window");
    pump.answer(&ui, &said);
    assert!(ui.window().is_visible());
    assert_eq!(button(&ui, "Pick Window").accessible_enabled(), Some(true));
    assert_eq!(ui.get_pick_note(), "");
}

/// The capture button beside the name is gone, and the panel's `⌖ from a window` arms the
/// crosshair for the chosen rule (A-1a): whichever rule is chosen is the one named.
#[test]
fn the_panel_has_no_capture_button_and_from_a_window_arms_the_pick_for_the_chosen_rule() {
    let (ui, said) = window();
    show(&ui, &Pump::new(RULES).snapshot());
    assert!(absent(&ui, "Capture a window into this rule"));

    button(&ui, "⌖ from a window").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartPickInto(0)]);
    said.borrow_mut().clear();
    row(&ui, "terminal").invoke_accessible_default_action();
    said.borrow_mut().clear();
    button(&ui, "⌖ from a window").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartPickInto(2)]);
}

/// **Through the real session**: the panel's pick appends to the chosen rule, the cards show the
/// new conditions, and no pick card appears.
#[test]
fn a_pick_from_the_panel_appends_cards_to_the_rule_and_shows_no_card() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    row(&ui, r#"title contains "Gmail""#).invoke_accessible_default_action();
    said.borrow_mut().clear();

    button(&ui, "⌖ from a window").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Click any window to pick what should recognise it. Esc cancels."));
    said.borrow_mut().push(Intent::Picked(Some(terminal())));
    pump.answer(&ui, &said);

    assert!(absent(&ui, "Picked window"), "no card");
    assert_eq!(
        cards(&ui),
        [
            "Title / Contains / Gmail",
            r"Executable / Ends with / \wt.exe",
            "Class / Equals / CASCADIA_HOSTING_WINDOW_CLASS",
            "Title / Contains / 管理者: PowerShell",
        ]
    );
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some("wt"), "an unnamed rule takes the program's name");
    assert_eq!(pump.live.rules.len(), 3);

    // A rule that floats takes the title too: its verdict is latched per window.
    row(&ui, "browser").invoke_accessible_default_action();
    button(&ui, "⌖ from a window").invoke_accessible_default_action();
    said.borrow_mut().push(Intent::Picked(Some(terminal())));
    pump.answer(&ui, &said);
    assert_eq!(cards(&ui).len(), 5, "program, class and title added");
    assert!(ui.get_pick_note().is_empty());
}

fn press_at(ui: &ConfigWindow, e: &ElementHandle) {
    let (at, size) = (e.absolute_position(), e.size());
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed { position, button: slint::platform::PointerEventButton::Left });
}

fn release_at(ui: &ConfigWindow, e: &ElementHandle) {
    let (at, size) = (e.absolute_position(), e.size());
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Left });
}

/// The pointer leaves the window and lets go out there - the drag onto another program.
fn release_outside(ui: &ConfigWindow) {
    let position = slint::LogicalPosition::new(-400.0, -300.0);
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button: slint::platform::PointerEventButton::Left });
}

/// **Press, drag, release** (decision 9): pressing Pick Window - or the panel's `from a
/// window` - says `HoldPick` at once - the crosshair is the drag - and the release, out over
/// another program, says `DropPick`, even though the snapshot greyed the button in between.
#[test]
fn pick_window_pressed_holds_the_pick_and_the_release_anywhere_drops_it() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    ui.show().expect("shown on the testing backend");

    press_at(&ui, &button(&ui, "Pick Window"));
    assert_eq!(*said.borrow(), vec![Intent::HoldPick]);
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Hold and drag the crosshair onto a window, then let go. Esc cancels."));
    assert_eq!(button(&ui, "Pick Window").accessible_enabled(), Some(false));

    release_outside(&ui);
    assert_eq!(*said.borrow(), vec![Intent::DropPick], "the release is heard outside the window");
    // What the shell reads under the pointer comes back as `Picked`.
    said.borrow_mut().push(Intent::Picked(Some(terminal())));
    pump.answer(&ui, &said);
    assert!(labelled(&ui, "Picked window", AccessibleRole::Groupbox).accessible_label().is_some());

    // The panel's own door does the same gesture.
    button(&ui, "Cancel the pick").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    press_at(&ui, &button(&ui, "⌖ from a window"));
    assert_eq!(*said.borrow(), vec![Intent::HoldPickInto(0)], "the panel's door names the chosen rule");
    pump.answer(&ui, &said);
    release_outside(&ui);
    assert_eq!(*said.borrow(), vec![Intent::DropPick]);
}

/// The card renders from the snapshot in the panel's place - a CJK title as it came - and its
/// link chooses the catching rule, which closes it.
#[test]
fn the_card_renders_in_the_panels_place_and_its_link_chooses_the_catching_rule() {
    let (ui, said, mut pump) = card_for(terminal(), RULES);

    assert!(labelled(&ui, "Picked window", AccessibleRole::Groupbox).accessible_label().is_some());
    assert!(shows_text(&ui, "管理者: PowerShell"));
    assert!(absent(&ui, "No rule catches this window yet."));
    assert!(absent(&ui, "Name"), "the card stands in the panel's place");
    assert_eq!(ui.get_rule_current(), 0);

    button(&ui, "Already caught by #3 terminal").invoke_accessible_default_action();
    assert_eq!(ui.get_rule_current(), 2, "the link chooses the rule that caught it");
    assert_eq!(*said.borrow(), vec![Intent::CloseReport]);
    pump.answer(&ui, &said);
    assert!(absent(&ui, "Picked window"));
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some("terminal"));
}

#[test]
fn a_window_nothing_catches_says_so_and_offers_no_link() {
    let stranger = Identity { class: Some("Notepad".into()), exe: Some(r"C:\Windows\notepad.exe".into()), title: Some("Untitled".into()) };
    let (ui, _, _) = card_for(stranger, RULES);
    assert!(shows_text(&ui, "No rule catches this window yet."));
    assert_eq!(card_buttons(&ui), ["Create rule \"notepad\"", "Cancel the pick"], "the card only creates");
}

/// Program is ticked with *file name is*, Class and Title are not; an unread field has no row.
#[test]
fn the_card_offers_program_ticked_by_file_name_and_class_and_title_unticked() {
    let (ui, _, _) = card_for(terminal(), RULES);
    assert_eq!(switch(&ui, "Program").accessible_checked(), Some(true));
    assert_eq!(switch(&ui, "Class").accessible_checked(), Some(false));
    assert_eq!(switch(&ui, "Title").accessible_checked(), Some(false));
    assert_eq!(labelled(&ui, "Program match", AccessibleRole::RadioGroup).accessible_value().as_deref(), Some("file name is"));
    assert!(shows_text(&ui, "wt.exe"), "the file name, not the path");
    assert!(shows_text(&ui, "CASCADIA_HOSTING_WINDOW_CLASS"));
    assert_eq!(field(&ui, "Title contains").accessible_value().as_deref(), Some("管理者: PowerShell"), "prefilled with the whole title");
    assert_eq!(field(&ui, "Title contains").accessible_enabled(), Some(false), "until it is ticked");
    assert!(absent(&ui, "Titles change as often as a browser tab. Layer, Keys and Every workspace follow the title a window opens with (its first 3 seconds) and hold until it closes."));
}

#[test]
fn an_unread_field_has_no_row() {
    let blind = Identity { class: None, exe: Some(r"C:\x\a.exe".into()), title: None };
    let (ui, _, _) = card_for(blind, RULES);
    let has = |label: &str, role| ElementHandle::find_by_accessible_label(&ui, label).any(|e| e.accessible_role() == Some(role));
    assert!(!has("Class", AccessibleRole::Switch), "no class read, no class row");
    assert!(!has("Title", AccessibleRole::Switch));
    assert!(!has("Title contains", AccessibleRole::TextInput));
    assert_eq!(switch(&ui, "Program").accessible_checked(), Some(true));
}

/// The full path shows once *full path is* is chosen, and Create writes it as `equals`.
#[test]
fn the_program_mode_switches_between_the_file_name_and_the_full_path() {
    let (ui, said, _) = card_for(terminal(), RULES);
    assert!(absent(&ui, r"C:\Program Files\WindowsApps\wt.exe"));
    labelled(&ui, "Program match", AccessibleRole::RadioGroup).set_accessible_value("full path is");
    assert!(shows_text(&ui, r"C:\Program Files\WindowsApps\wt.exe"));

    button(&ui, "Create rule \"wt\"").invoke_accessible_default_action();
    assert_eq!(
        *said.borrow(),
        vec![Intent::CreateFromPick(vec![(Field::Exe, Op::Equals, false, r"C:\Program Files\WindowsApps\wt.exe".to_string())])]
    );
}

fn open(exe: &str, title: &str) -> Identity {
    Identity { class: Some("C".into()), exe: Some(exe.into()), title: Some(title.into()) }
}

/// **Live "would catch"** (glue only, no model round-trip per tick): the count and titles follow
/// each tick and the edited title text.
#[test]
fn the_would_catch_line_follows_the_ticks_and_the_title_text() {
    let (ui, said) = window();
    let mut pump = Pump::new(RULES);
    pump.windows = vec![
        open(r"C:\Program Files\WindowsApps\wt.exe", "管理者: PowerShell"),
        open(r"C:\Other\wt.exe", "second"),
        open(r"C:\Other\mywt.exe", "not this one"),
    ];
    show(&ui, &pump.snapshot());
    said.borrow_mut().extend([Intent::StartPick, Intent::Picked(Some(terminal()))]);
    pump.answer(&ui, &said);
    let line = |ui: &ConfigWindow| ui.get_card_count_line().to_string();

    assert_eq!(line(&ui), "Would catch 2 open windows: 管理者: PowerShell, second", "the backslash keeps mywt.exe out");
    labelled(&ui, "Program match", AccessibleRole::RadioGroup).set_accessible_value("full path is");
    assert_eq!(line(&ui), "Would catch 1 open window: 管理者: PowerShell");
    // The class (`C`) of the open windows is not the terminal's: ticking it catches none.
    switch(&ui, "Class").invoke_accessible_default_action();
    assert_eq!(line(&ui), "Would catch no open window.");
    switch(&ui, "Class").invoke_accessible_default_action();
    // The title, edited: it contains the words, whatever else the title says.
    switch(&ui, "Title").invoke_accessible_default_action();
    field(&ui, "Title contains").set_accessible_value("PowerShell");
    assert_eq!(line(&ui), "Would catch 1 open window: 管理者: PowerShell");
    field(&ui, "Title contains").set_accessible_value("second");
    assert_eq!(line(&ui), "Would catch no open window.", "the full path and a title of another window");
    switch(&ui, "Program").invoke_accessible_default_action();
    assert_eq!(line(&ui), "Would catch 1 open window: second");
    assert!(said.borrow().is_empty(), "ticking says nothing to the model");
}

#[test]
fn ticking_the_title_warns_that_it_changes_and_the_always_flags_hold() {
    let (ui, _, _) = card_for(terminal(), RULES);
    let warning = "Titles change as often as a browser tab. Layer, Keys and Every workspace follow the title a window opens with (its first 3 seconds) and hold until it closes.";
    assert!(absent(&ui, warning));
    switch(&ui, "Title").invoke_accessible_default_action();
    assert!(shows_text(&ui, warning));
    assert_eq!(field(&ui, "Title contains").accessible_enabled(), Some(true));
}

/// Nothing ticked disables Create; ticking brings it back.
#[test]
fn with_nothing_ticked_create_is_disabled() {
    let (ui, _, _) = card_for(terminal(), RULES);
    assert_eq!(button(&ui, "Create rule \"wt\"").accessible_enabled(), Some(true));

    switch(&ui, "Program").invoke_accessible_default_action();
    assert_eq!(button(&ui, "Create rule \"wt\"").accessible_enabled(), Some(false));
    assert!(shows_text(&ui, "Tick something to recognise this window by."));

    switch(&ui, "Class").invoke_accessible_default_action();
    assert_eq!(button(&ui, "Create rule \"wt\"").accessible_enabled(), Some(true));
}

/// Create appends the rule, chooses it, names it after the program and closes the card - the
/// whole way through the real session.
#[test]
fn create_appends_a_named_rule_chooses_it_and_closes_the_card() {
    let (ui, said, mut pump) = card_for(terminal(), RULES);
    switch(&ui, "Class").invoke_accessible_default_action();
    button(&ui, "Create rule \"wt\"").invoke_accessible_default_action();
    assert_eq!(
        *said.borrow(),
        vec![Intent::CreateFromPick(vec![
            (Field::Exe, Op::EndsWith, false, r"\wt.exe".to_string()),
            (Field::Class, Op::Equals, false, "CASCADIA_HOSTING_WINDOW_CLASS".to_string()),
        ])]
    );
    pump.answer(&ui, &said);
    assert_eq!(rows(&ui).len(), 4);
    assert_eq!(ui.get_rule_current(), 3, "the new rule is chosen");
    assert!(absent(&ui, "Picked window"));
    assert_eq!(field(&ui, "Name").accessible_value().as_deref(), Some("wt"));
    assert_eq!(cards(&ui), [r"Executable / Ends with / \wt.exe", "Class / Equals / CASCADIA_HOSTING_WINDOW_CLASS"]);
}

#[test]
fn cancel_and_esc_close_the_card_and_write_nothing() {
    let (ui, said, mut pump) = card_for(terminal(), RULES);
    ui.show().expect("shown on the testing backend");
    button(&ui, "Cancel the pick").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::CloseReport]);
    pump.answer(&ui, &said);
    assert!(absent(&ui, "Picked window"));
    assert_eq!(pump.live, Config::parse(RULES));

    said.borrow_mut().extend([Intent::StartPick, Intent::Picked(Some(terminal()))]);
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Picked window"));
    esc(&ui);
    assert_eq!(*said.borrow(), vec![Intent::CloseReport], "Esc cancels the card, not the window");
    pump.answer(&ui, &said);
    assert!(ui.window().is_visible());
    assert!(absent(&ui, "Picked window"));
}

/// Review B3: pressing a row's handle chooses the row like a click on it, so the card closes.
#[test]
fn pressing_a_handle_closes_the_card_like_a_row_press() {
    let (ui, said, _) = card_for(terminal(), RULES);
    ui.show().expect("shown on the testing backend");
    press_at(&ui, &button(&ui, "Move terminal"));
    assert!(said.borrow().contains(&Intent::CloseReport), "{:?}", said.borrow());
}

/// Choosing any rule in the rail closes the card too.
#[test]
fn a_rail_choice_closes_the_card() {
    let (ui, said, _) = card_for(terminal(), RULES);
    row(&ui, "browser").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::CloseReport]);
}

// ------------------------------------------------ the open windows a rule catches (rules-redesign/02)

fn open_window(exe: &str, title: &str) -> Identity {
    Identity { class: Some("C".into()), exe: Some(exe.into()), title: Some(title.into()) }
}

fn with_windows(pump: &Pump, windows: Vec<Identity>) -> Snapshot {
    Snapshot { windows, ..pump.snapshot() }
}

#[test]
fn the_conditions_are_followed_by_a_chip_per_caught_window() {
    let (ui, _) = window();
    let pump = Pump::new(RULES);
    let notepad = r"C:\Windows\System32\notepad.exe";
    let snap = with_windows(
        &pump,
        vec![open_window(r"C:\Apps\firefox.exe", "Home"), open_window(notepad, "notes.txt"), open_window(r"C:\Apps\firefox.exe", "Docs")],
    );
    show(&ui, &snap);
    assert!(shows_text(&ui, "Catches 2 open windows now:"));
    assert!(shows_text(&ui, "Open window: Home") && shows_text(&ui, "Open window: Docs"));
    assert!(!shows_text(&ui, "Open window: notes.txt"));
    assert_eq!(ui.get_rule_catch_chips().row_count(), 2);
}

#[test]
fn a_rule_with_no_conditions_shows_the_alarm_and_no_chips() {
    let (ui, _) = window();
    let pump = Pump::new("[[window-rule]]\nfloating = true\n");
    show(&ui, &with_windows(&pump, vec![open_window("a.exe", "A"), open_window("b.exe", "B")]));
    assert!(shows_text(&ui, "No conditions — this rule catches every window (2 open now)"));
    assert!(ui.get_rule_catch_alarm());
    assert_eq!(ui.get_rule_catch_chips().row_count(), 0);
}

#[test]
fn conditions_that_catch_nothing_say_so_without_an_alarm() {
    let (ui, _) = window();
    let pump = Pump::new(RULES);
    show(&ui, &with_windows(&pump, vec![open_window("a.exe", "A")]));
    assert!(shows_text(&ui, "No open window matches right now."));
    assert!(!ui.get_rule_catch_alarm());
    assert_eq!(ui.get_rule_catch_chips().row_count(), 0);
}

#[test]
fn the_rail_icon_is_the_first_caught_windows_program() {
    let (ui, _) = window();
    // The rule names an exe that does not exist; the window it catches by title is notepad.
    let pump = Pump::new("[[window-rule]]\nmatch = { title-contains = \"note\" }\n");
    let notepad = r"C:\Windows\System32\notepad.exe";
    show(&ui, &with_windows(&pump, vec![open_window(notepad, "notes")]));
    assert!(ui.get_rule_rows().row_data(0).unwrap().icon.size().width > 0);
    assert_eq!(ElementHandle::find_by_accessible_label(&ui, NO_ICON).count(), 0);
    show(&ui, &with_windows(&pump, vec![]));
    assert_eq!(ElementHandle::find_by_accessible_label(&ui, NO_ICON).count(), 1, "no picture: the neutral mark stands in");
}

// ------------------------------------------------ certain conflicts (rules-redesign/03)

const CONFLICT: &str = r#"
    [[window-rule]]
    name = "viewer"
    floating = true
    match = { class-equals = "V" }

    [[window-rule]]
    floating = false
    match = { exe-ends-with = "x.exe" }
"#;

fn conflicted() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    let (ui, said) = window();
    let pump = Pump::new(CONFLICT);
    ui.set_rule_current(1);
    let viewer = Identity { class: Some("V".into()), exe: Some(r"C:\x.exe".into()), title: Some("One".into()) };
    show(&ui, &with_windows(&pump, vec![viewer]));
    (ui, said)
}

#[test]
fn a_conflict_reads_as_a_sentence_and_its_link_chooses_the_earlier_rule() {
    let (ui, said) = conflicted();
    assert!(shows_text(&ui, "Layer is decided by #1 viewer for One"));
    button(&ui, "Go to #1 viewer").invoke_accessible_default_action();
    assert_eq!(ui.get_rule_current(), 0);
    assert!(said.borrow().is_empty(), "choosing is not an edit");
}

#[test]
fn move_above_sends_the_move_to_the_earlier_rules_place_and_keeps_the_rule_chosen() {
    let (ui, said) = conflicted();
    button(&ui, "Move above #1").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![move_intent(1, 0)]);
    assert_eq!(ui.get_rule_current(), 0);
}

#[test]
fn a_rail_row_with_a_conflict_carries_the_warning_and_the_clean_row_does_not() {
    let (ui, _) = conflicted();
    let rail = ui.get_rule_rows();
    assert!(rail.row_data(1).unwrap().warn && !rail.row_data(0).unwrap().warn);
    let described = rows(&ui)[1].accessible_description().unwrap();
    assert!(described.contains("conflicts with an earlier rule"), "{described}");
    // Without the open window the same pair is no certain conflict.
    show(&ui, &Pump::new(CONFLICT).snapshot());
    assert!(!ui.get_rule_rows().row_data(1).unwrap().warn);
    assert_eq!(ui.get_rule_conflicts().row_count(), 0);
}

/// A width none of the four names is kept, lit as a fifth choice, and said so.
#[test]
fn a_width_none_of_the_four_names_is_kept_and_marked() {
    let (ui, _) = window();
    show(&ui, &Pump::new("[[window-rule]]\ndefault-width = \"0.42\"\nmatch = { class-equals = \"X\" }\n").snapshot());
    assert!(ui.get_rule_width().alarm);
    assert!(shows_text(&ui, "Kept as written: it is none of the four."));
    assert_eq!(radio(&ui, "Width").accessible_value().as_deref(), Some("0.42"));
}

// ---------------------------------------------------------------- variant A's badges and icons

/// Badge kinds, as the one source keys them: Exe blue square 0, Class violet diamond 1, Title amber pill 2.
fn badge(ui: &ConfigWindow, label: &str) -> String {
    labelled(ui, label, AccessibleRole::Text).accessible_description().unwrap().to_string()
}

#[test]
fn each_condition_row_wears_its_fields_badge_and_the_dropdown_offers_the_same_kinds() {
    let (ui, _) = window();
    let pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    // The browser rule: an exe condition, then a class one.
    assert_eq!(badge(&ui, "Condition 1 badge"), "exe");
    assert_eq!(badge(&ui, "Condition 2 badge"), "class");
    let kinds: Vec<i32> = ui.get_condition_field_badges().iter().collect();
    let words: Vec<String> = ui.get_condition_fields().iter().map(|w| w.to_string()).collect();
    let by_word = |w: &str| kinds[words.iter().position(|x| x == w).unwrap()];
    assert_eq!((by_word("Executable"), by_word("Class"), by_word("Title")), (0, 1, 2));
}

#[test]
fn each_effect_row_shows_its_icon_square() {
    let (ui, _) = window();
    let pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    for label in ["Effect icon: Float size & position", "Effect icon: Layer"] {
        labelled(&ui, label, AccessibleRole::Text);
    }
}

#[test]
fn the_light_theme_leaves_the_badge_kinds_alone() {
    let (ui, _) = window();
    let pump = Pump::new(RULES);
    show(&ui, &pump.snapshot());
    let before = (badge(&ui, "Condition 1 badge"), ui.get_condition_field_badges().iter().collect::<Vec<_>>());
    ui.set_dark_page(false);
    assert_eq!((badge(&ui, "Condition 1 badge"), ui.get_condition_field_badges().iter().collect::<Vec<_>>()), before);
}

// --------------------------------------------------------------------------------
// Exceptions on the card (`rule-exceptions/04`)
// --------------------------------------------------------------------------------

const TELEGRAM: &str = r#"
    [[window-rule]]
    name = "Telegram"
    open-on-workspace = "web"
    default-width = "1/2"
    match = { exe-ends-with = "Telegram.exe" }
    [[window-rule.except]]
    match = { title-contains = "Media viewer" }
    floating = true
    [[window-rule.except]]
    match = { title-contains = "Call" }
    exclude = true
    [[window-rule]]
    name = "other"
    match = { class-equals = "Other" }
"#;

#[test]
fn a_rule_with_exceptions_shows_sub_cards_inherited_rows_and_the_dont_manage_line() {
    let (ui, _said) = window();
    show(&ui, &Pump::new(TELEGRAM).snapshot());

    let all = rows(&ui);
    assert_eq!(all.len(), 2, "one rail row per tree");
    assert_eq!(all[0].accessible_description().as_deref(), Some("workspace web, width 1/2 \u{00B7} 2 exceptions"));
    let marks: Vec<bool> = ui.get_rule_rows().iter().map(|r| r.branch).collect();
    assert_eq!(marks, [true, false], "the branch icon only where there are exceptions");

    button(&ui, "Delete exception 1");
    button(&ui, "Delete exception 2");
    assert!(shows_text(&ui, "Except when a window"));
    assert!(shows_text(&ui, "Same as Telegram \u{00B7} pick a value to change it here"), "inherited rows read as inherited");
    assert!(shows_text(&ui, "Inherited effect icon: Exception 1 Workspace"));
    assert!(shows_text(&ui, "Nothing else from Telegram applies: the window is left alone"));
    assert!(!shows_text(&ui, "Add a condition, or pick a window to match its title."));

    row(&ui, "other").invoke_accessible_default_action();
    assert!(absent(&ui, "Delete exception 1"), "a rule without exceptions has no sub-card");
}

#[test]
fn plus_exception_adds_an_empty_one_that_says_what_to_do() {
    let (ui, said) = window();
    let mut pump = Pump::new(TELEGRAM);
    show(&ui, &pump.snapshot());
    row(&ui, "other").invoke_accessible_default_action();

    button(&ui, "Add an exception").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.new", ruled(1, Value::Pressed))]);
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Add a condition, or pick a window to match its title."));
    button(&ui, "Delete exception 1");
}

#[test]
fn an_exception_has_its_own_delete_and_undo_brings_it_back() {
    let (ui, said) = window();
    let mut pump = Pump::new(TELEGRAM);
    show(&ui, &pump.snapshot());

    button(&ui, "Delete exception 1").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::DeleteException(0, 0)]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[0].exceptions.len(), 1);
    assert!(absent(&ui, "Delete exception 2"));
    assert!(shows_text(&ui, "Exception deleted: title contains \"Media viewer\"."));

    button(&ui, "Undo the delete").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::UndoRuleDelete]);
    pump.answer(&ui, &said);
    assert_eq!(Config::parse(TELEGRAM).rules, pump.live.rules, "back exactly in place");
    button(&ui, "Delete exception 2");
}

// Editing inside an exception (`rule-exceptions/05`)

#[test]
fn an_exceptions_from_a_window_is_the_rules_capture_button_and_its_hold_picks_into_that_exception() {
    let (ui, said) = window();
    show(&ui, &Pump::new(TELEGRAM).snapshot());
    // The rule's button and one per exception are the one component (U+2316 is in no icon font).
    assert_eq!(ElementHandle::find_by_element_type_name(&ui, "CaptureButton").count(), 3);

    button(&ui, "Exception 2 from a window").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartPickIntoException(0, 1)]);
    said.borrow_mut().clear();
    press_at(&ui, &button(&ui, "Exception 2 from a window"));
    assert_eq!(*said.borrow(), vec![Intent::HoldPickIntoException(0, 1)]);
    said.borrow_mut().clear();
    release_outside(&ui);
    assert_eq!(*said.borrow(), vec![Intent::DropPick]);
}

#[test]
fn an_exceptions_effect_rows_carry_the_rules_control_kinds() {
    let (ui, _said) = window();
    show(&ui, &Pump::new(TELEGRAM).snapshot());
    // Exception 1 sets Layer itself and inherits Workspace and Width from Telegram.
    radio(&ui, "Exception 1 Layer");
    dropdown(&ui, "Exception 1 Workspace");
    assert_eq!(radio(&ui, "Exception 1 Width").accessible_value().as_deref(), Some("1/2"));
    assert!(absent(&ui, "Stop setting Exception 1 Workspace"), "an inherited row has nothing to stop");
    assert!(shows_text(&ui, "Effect icon: Exception 1 Layer"), "its own: the green square");
    button(&ui, "Stop setting Exception 1 Layer");
}

#[test]
fn a_value_chosen_on_a_greyed_effect_makes_it_the_exceptions_own_and_stopping_it_greys_it_again() {
    let (ui, said) = window();
    let mut pump = Pump::new(TELEGRAM);
    show(&ui, &pump.snapshot());
    assert!(shows_text(&ui, "Inherited effect icon: Exception 1 Workspace"));

    dropdown(&ui, "Exception 1 Workspace").set_accessible_value("media");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.open-on-workspace", ruled(0, ruled(0, Value::Text("media".into()))))]);
    pump.answer(&ui, &said);
    assert!(absent(&ui, "Inherited effect icon: Exception 1 Workspace"), "now its own");
    assert!(shows_text(&ui, "Effect icon: Exception 1 Workspace"));
    assert_eq!(pump.live.rules[0].properties.workspace.as_deref(), Some("web"), "the parent is untouched");

    button(&ui, "Stop setting Exception 1 Workspace").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.open-on-workspace", ruled(0, ruled(0, Value::Text(String::new()))))]);
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Inherited effect icon: Exception 1 Workspace"), "greyed again, with the parent's value");
}

#[test]
fn an_exceptions_width_is_chosen_with_the_rules_segments() {
    let (ui, said) = window();
    let mut pump = Pump::new(TELEGRAM);
    show(&ui, &pump.snapshot());
    radio(&ui, "Exception 1 Width").set_accessible_value("1/3");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.default-width", ruled(0, ruled(0, Value::Text("1/3".into()))))]);
    pump.answer(&ui, &said);
    assert_eq!(radio(&ui, "Exception 1 Width").accessible_value().as_deref(), Some("1/3"));
    assert!(shows_text(&ui, "Effect icon: Exception 1 Width"));
}

const FLOATER: &str = r#"
    [[window-rule]]
    name = "pip"
    floating = true
    floating-size = "400x300"
    relative-to = "bottom-right"
    open-on-workspace = "web"
    match = { class-equals = "Pip" }
    [[window-rule.except]]
    match = { title-contains = "Big" }
"#;

#[test]
fn an_exceptions_choice_data_is_what_the_rules_would_be_for_the_same_value() {
    let (ui, _said) = window();
    show(&ui, &Pump::new(FLOATER).snapshot());
    let x = ui.get_rule_exceptions().row_data(0).unwrap().choices;
    // A `ChoiceData` holds its words in a model: read them out to compare.
    let words = |c: &ChoiceData| (c.options.iter().collect::<Vec<_>>(), c.current, c.alarm);
    assert_eq!(words(&x.workspace), words(&ui.get_rule_workspace()));
    assert_eq!(words(&x.monitor), words(&ui.get_rule_monitor()));
    assert_eq!(words(&x.width), words(&ui.get_rule_width()));
    assert_eq!(words(&x.column), words(&ui.get_rule_column()));
    assert_eq!(words(&x.corners), words(&ui.get_rule_corners()));
    assert_eq!(words(&x.anchor), words(&ui.get_rule_anchor()));
    assert_eq!(x.layer, ui.get_rule_layer());
    assert_eq!(x.float.iter().collect::<Vec<_>>(), ui.get_rule_float().iter().collect::<Vec<_>>());
    assert_eq!(x.float.row_data(0).as_deref(), Some("400"));
}

#[test]
fn an_exceptions_float_rows_are_the_rules_fields_and_anchor_greyed_until_edited() {
    let (ui, said) = window();
    let pump = Pump::new(FLOATER);
    show(&ui, &pump.snapshot());
    assert!(shows_text(&ui, "Inherited effect icon: Exception 1 Float size & position"));
    assert_eq!(field(&ui, "Exception 1 Initial width").accessible_value().as_deref(), Some("400"));
    dropdown(&ui, "Exception 1 Position relative to");

    field(&ui, "Exception 1 Initial width").set_accessible_value("500");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.floating-w", ruled(0, ruled(0, Value::Text("500".into()))))]);
}

/// Snapshots come whenever any window changes; a clicked field keeps its focus and its draft
/// through them, in the rule and in an exception alike.
#[test]
fn a_clicked_float_field_keeps_the_keyboard_across_snapshots() {
    let (ui, said) = window();
    let mut pump = Pump::new(FLOATER);
    show(&ui, &pump.snapshot());
    ui.show().expect("shown on the testing backend");
    let mut lost = Vec::new();
    for label in ["Initial width", "Initial X", "Exception 1 Initial width", "Exception 1 Initial X"] {
        let clicked = field(&ui, label);
        press_at(&ui, &clicked);
        release_at(&ui, &clicked);
        for key in [slint::SharedString::from("7"), "5".into(), Key::Return.into()] {
            pump.windows.push(open_window(r"C:\Apps\other.exe", "another window"));
            show(&ui, &pump.snapshot());
            ui.window().dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
            ui.window().dispatch_event(WindowEvent::KeyReleased { text: key });
        }
        if !said.borrow_mut().drain(..).any(|i| format!("{i:?}").contains("75")) {
            lost.push(label);
        }
    }
    assert!(lost.is_empty(), "typed 75 and it was not heard in: {lost:?}");
}

#[test]
fn an_exceptions_conditions_are_the_rules_cards_removed_and_added_in_the_sub_card() {
    let (ui, said) = window();
    let mut pump = Pump::new(TELEGRAM);
    show(&ui, &pump.snapshot());
    assert!(shows_text(&ui, "Exception 1 condition 1 badge"));
    dropdown(&ui, "Exception 1 condition 1 operator");
    assert_eq!(field(&ui, "Exception 1 condition 1 value").accessible_value().as_deref(), Some("Media viewer"));
    assert!(absent(&ui, "Exception 1 title contains"), "no typed title-only field");

    // "+ Condition" opens a new card whose field and operator can be chosen.
    button(&ui, "Exception 1 add a condition").invoke_accessible_default_action();
    dropdown(&ui, "Exception 1 condition 2 field");
    dropdown(&ui, "Exception 1 condition 2 operator").set_accessible_value("Starts with");
    assert!(said.borrow().is_empty(), "a draft says nothing until it has a needle");
    field(&ui, "Exception 1 condition 2 value").set_accessible_value("Story");
    pump.answer(&ui, &said);
    let added = &pump.live.rules[0].exceptions[0].criteria[1];
    assert_eq!((added.raw(), added.op()), ("Story", Op::StartsWith));

    button(&ui, "Remove exception 1 condition 1").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    let left: Vec<_> = pump.live.rules[0].exceptions[0].criteria.iter().map(|c| c.raw().to_string()).collect();
    assert_eq!(left, ["Story"]);
}

#[test]
fn an_exceptions_condition_changes_its_field_and_operator_in_place() {
    let (ui, said) = window();
    show(&ui, &Pump::new(TELEGRAM).snapshot());
    let one = |f, o| Value::Conditions(vec![(f, o, false, "Media viewer".to_string())]);

    dropdown(&ui, "Exception 1 condition 1 field").set_accessible_value("Class");
    assert_eq!(said.borrow_mut().pop(), Some(Intent::Edit("rule.conditions", ruled(0, ruled(0, one(Field::Class, Op::Contains))))));
    dropdown(&ui, "Exception 1 condition 1 operator").set_accessible_value("Starts with");
    assert_eq!(said.borrow_mut().pop(), Some(Intent::Edit("rule.conditions", ruled(0, ruled(0, one(Field::Title, Op::StartsWith))))));
}

#[test]
fn an_exception_can_add_an_effect_its_parent_does_not_set() {
    let (ui, said) = window();
    let mut pump = Pump::new(TELEGRAM);
    show(&ui, &pump.snapshot());
    assert!(absent(&ui, "Exception 1 add Keys to the app"), "closed until asked");

    button(&ui, "Exception 1 add an effect").invoke_accessible_default_action();
    assert!(absent(&ui, "Exception 1 add Workspace"), "the parent's: it has a greyed row to pick a value on");
    button(&ui, "Exception 1 add Keys to the app").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.inhibit-binds", ruled(0, ruled(0, Value::Flag(true))))]);
    pump.answer(&ui, &said);
    assert!(pump.live.rules[0].exceptions[0].properties.inhibit_binds);
    assert!(!pump.live.rules[0].properties.inhibit_binds, "the parent is untouched");
}

// --------------------------------------------------------------------------------
// Exceptions in catches and caught-by (`rule-exceptions/07`)
// --------------------------------------------------------------------------------

#[test]
fn the_catches_chip_tags_a_window_an_exception_takes() {
    let (ui, _said) = window();
    let pump = Pump::new(TELEGRAM);
    let tg = r"C:\Apps\Telegram.exe";
    show(&ui, &with_windows(&pump, vec![open_window(tg, "Media viewer"), open_window(tg, "Chats")]));
    assert!(shows_text(&ui, "exception 1"));
    assert!(!shows_text(&ui, "exception 2"));
    assert_eq!(ui.get_rule_catch_chips().row_count(), 2);
}

#[test]
fn the_link_of_a_window_an_exception_caught_opens_the_parent() {
    let tg = r"C:\Apps\Telegram.exe";
    let id = Identity { class: Some("C".into()), exe: Some(tg.into()), title: Some("Media viewer".into()) };
    let (ui, _said, _pump) = card_for(id, TELEGRAM);
    assert!(shows_text(&ui, "Already caught by #1 Telegram"));
}

// The "Or" button and the ANY OF THESE block (`rule-exceptions/06`)

const ANY: &str = r#"
    [[window-rule]]
    name = "Telegram"
    match = { class-equals = "Chat" }
    match-any = [ { exe-ends-with = "Telegram.exe" }, { class-equals = "TelegramWnd" } ]
    [[window-rule.except]]
    match-any = [ { title-contains = "Media viewer" }, { title-contains = "Медиа" } ]
    [[window-rule]]
    match = { exe-ends-with = "a.exe", class-equals = "A" }
"#;

#[test]
fn the_any_of_block_shows_or_between_entries_their_badges_and_its_own_or_button() {
    let (ui, _said) = window();
    show(&ui, &Pump::new(ANY).snapshot());

    assert!(shows_text(&ui, "ANY OF THESE"));
    assert_eq!(badge(&ui, "Any-of entry 1 badge"), "exe");
    assert_eq!(badge(&ui, "Any-of entry 2 badge"), "class");
    assert_eq!(badge(&ui, "Exception 1 any-of entry 1 badge"), "title");
    assert_eq!(ElementHandle::find_by_accessible_label(&ui, "or").count(), 2, "one between each pair");
    button(&ui, "Or");
    button(&ui, "Exception 1 Or");
}

#[test]
fn or_asks_for_the_block_and_a_value_typed_after_it_adds_an_entry() {
    let (ui, said) = window();
    let mut pump = Pump::new(ANY);
    show(&ui, &pump.snapshot());
    // The second rule has plain conditions and no block: its Or turns the last one into one.
    rows(&ui)[1].invoke_accessible_default_action();
    pump.answer(&ui, &said);
    said.borrow_mut().clear();
    button(&ui, "Or").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.or", ruled(1, Value::Pressed))]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[1].any_of.len(), 1);

    field(&ui, "Or value").set_accessible_value("b.exe");
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[1].any_of.len(), 2);

    button(&ui, "Remove any-of entry 1").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    assert_eq!((pump.live.rules[1].any_of.len(), pump.live.rules[1].criteria.len()), (0, 2));
}

#[test]
fn an_exceptions_block_adds_and_removes_entries_too() {
    let (ui, said) = window();
    let mut pump = Pump::new(ANY);
    show(&ui, &pump.snapshot());
    button(&ui, "Exception 1 Or").invoke_accessible_default_action();
    field(&ui, "Exception 1 Or value").set_accessible_value("Story");
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[0].exceptions[0].any_of.len(), 3);
    button(&ui, "Remove exception 1 any-of entry 3").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[0].exceptions[0].any_of.len(), 2);
}

// ------------------------------------------------ the Opacity effect (window-opacity/07)

fn tick(ui: &ConfigWindow, label: &str) -> ElementHandle {
    labelled(ui, label, AccessibleRole::Checkbox)
}

/// Each half is a tick box over a slider: ticking writes the Appearance value, the slider writes its percent
/// (and ticks the box when greyed), unticking removes the key; all of it through the real session.
#[test]
fn each_opacity_half_ticks_slides_and_unticks_its_own_key() {
    let (ui, said) = window();
    let mut pump = Pump::new("[window]\ninactive-opacity = 60\n[[window-rule]]\nactive-opacity = 90\nmatch = { class-equals = \"V\" }\n");
    show(&ui, &pump.snapshot());
    assert!(shows_text(&ui, "Not set: the Appearance page decides (60 %)"));

    tick(&ui, "Set While not focused").invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.inactive-opacity", text(0, "on"))]);
    pump.answer(&ui, &said);
    assert_eq!((pump.live.rules[0].properties.active_opacity, pump.live.rules[0].properties.inactive_opacity), (Some(90), Some(60)));

    labelled(&ui, "While focused opacity", AccessibleRole::Slider).set_accessible_value("75");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.active-opacity", text(0, "75"))]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.rules[0].properties.active_opacity, Some(75));

    tick(&ui, "Set While focused").invoke_accessible_default_action();
    tick(&ui, "Set While not focused").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    assert_eq!((pump.live.rules[0].properties.active_opacity, pump.live.rules[0].properties.inactive_opacity), (None, None));
    assert!(absent(&ui, "Set While focused"), "the last box unticked removes the row");

    // A greyed slider dragged ticks its box.
    show(&ui, &Pump::new("[[window-rule]]\ninactive-opacity = 70\nmatch = { class-equals = \"V\" }\n").snapshot());
    labelled(&ui, "While focused opacity", AccessibleRole::Slider).set_accessible_value("50");
    assert_eq!(*said.borrow(), vec![Intent::Edit("rule.active-opacity", text(0, "50"))]);
}

/// An opacity value an earlier rule decides is a conflict under the Opacity row, named by its half.
#[test]
fn a_shadowed_opacity_half_shows_in_the_conflict_view() {
    let (ui, _) = window();
    let pump = Pump::new(
        "[[window-rule]]\nname = \"viewer\"\nactive-opacity = 90\nmatch = { class-equals = \"V\" }\n\
         [[window-rule]]\nactive-opacity = 50\ninactive-opacity = 70\nmatch = { exe-ends-with = \"x.exe\" }\n",
    );
    ui.set_rule_current(1);
    let viewer = Identity { class: Some("V".into()), exe: Some(r"C:\x.exe".into()), title: Some("One".into()) };
    show(&ui, &Snapshot { windows: vec![viewer], ..pump.snapshot() });
    labelled(&ui, "Opacity while focused is decided by #1 viewer for One", AccessibleRole::Text);
    assert_eq!(ui.get_rule_conflicts().row_count(), 1, "the not-focused half is nobody's but this rule's");
}
