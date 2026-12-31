//! **The bar's controls on the configurator's Shell tab** (ADR 0008, ADR 0011), driven headless like `tests/config_ui.rs`: a
//! snapshot in through `show`, controls found by their accessible label, intents out of `wire`.
//!
//! The parity test is the one the goal names: every key `[bar]` takes in the file has a
//! control here, and so does every field of a widget.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::bar_style::TokenVal;
use niriwin::model::bar_widgets::{self as bw, Kind, Zone};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::model::settings::{self, Value};
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::ComponentHandle;

const BAR_TAB: i32 = 6;

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(BAR_TAB);
    ui.set_shell_part(1);
    (ui, said)
}

fn snapshot(cfg: &Config) -> Snapshot {
    Session::new(cfg).snapshot(cfg)
}

fn found(ui: &ConfigWindow, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label).collect()
}

fn one(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> ElementHandle {
    let all: Vec<_> = found(ui, label).into_iter().filter(|e| e.accessible_role() == Some(role)).collect();
    assert!(!all.is_empty(), "no {role:?} labelled {label:?} on the Bar tab");
    all.into_iter().next().unwrap()
}

#[test]
fn a_preset_tile_chooses_the_preset() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    one(&ui, "A — Amber Native", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert!(said.borrow().contains(&Intent::Edit("bar.preset", Value::Chosen("amber"))), "{:?}", said.borrow());
}

#[test]
fn style_tokens_speak_through_the_one_edit_door() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    one(&ui, "Hairline", AccessibleRole::Switch).invoke_accessible_default_action();
    assert!(said.borrow().contains(&Intent::Edit("bar.hairline", Value::Flag(false))), "{:?}", said.borrow());
    // A slider token's value is shown as the config holds it.
    let pad = one(&ui, "Pill rounding", AccessibleRole::Slider);
    assert_eq!(pad.accessible_value().as_deref(), Some("8"));
}

#[test]
fn a_widget_field_is_the_whole_list_with_one_change() {
    let (ui, said) = window();
    let cfg = Config::default();
    show(&ui, &snapshot(&cfg));
    let list = cfg.widgets();
    let clock = list.iter().position(|w| w.kind == Kind::Clock).unwrap();
    ui.invoke_widget_pick(clock as i32);
    ui.invoke_widget_field(clock as i32, "right".into(), "toggle-overview".into());
    let got = said.borrow().last().cloned();
    let Some(Intent::Edit("bar.widgets", Value::Widgets(v))) = got else { panic!("{got:?}") };
    assert_eq!(v[clock].action(bw::Button::Right).map(|a| a.as_str()), Some("toggle-overview"));
    assert_eq!(v.len(), list.len());
}

// ---- widget edits through the edit door (the drags themselves are tests/config_ui_shell_drag.rs's, on the mock)

use niriwin::model::shell_config::{Side, WidgetEdit, WIDGETS};

#[test]
fn cancel_undoes_the_moves() {
    let mut cfg = Config::default();
    let mut session = Session::new(&cfg);
    let flat = |c: &Config| c.shell_settings().edges.iter().flat_map(|e| e.widgets.clone()).collect::<Vec<_>>();
    let before = flat(&cfg);
    let mv = WidgetEdit::Move { index: 0, edge: Side::Top, zone: Zone::Right, position: None };
    session.apply(&mut cfg, &Intent::Edit(WIDGETS, Value::Widget(mv)));
    assert_ne!(flat(&cfg), before);
    session.apply(&mut cfg, &Intent::Cancel);
    assert_eq!(flat(&cfg), before);
}

#[test]
fn adding_and_removing_widgets() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    let media = bw::KINDS.iter().position(|k| *k == Kind::Media).unwrap();
    ui.invoke_widget_add(media as i32);
    let got = said.borrow().last().cloned();
    // A kind added from its button is one insert at its default place, through the same door as a drop.
    let want = WidgetEdit::Insert { kind: Kind::Media, edge: Side::Top, zone: Zone::Right, position: None };
    assert_eq!(got, Some(Intent::Edit(WIDGETS, Value::Widget(want))));
    ui.invoke_widget_remove(0);
    let got = said.borrow().last().cloned();
    assert_eq!(got, Some(Intent::Edit(WIDGETS, Value::Widget(WidgetEdit::Remove(0)))));
}

/// The app answers every edit with a fresh snapshot; this does the same for the test.
fn after_edit(ui: &ConfigWindow, cfg: &Config) {
    show(ui, &snapshot(cfg));
}

#[test]
fn a_bar_style_slider_follows_a_whole_drag() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    show(&ui, &snapshot(&cfg));
    // A pointer drag across the track: a row rebuilt under the pointer would end it early.
    let slider = one(&ui, "Bar opacity", AccessibleRole::Slider);
    let (at, size) = (slider.absolute_position(), slider.size());
    let y = at.y + size.height / 2.0;
    let x = |f: f32| at.x + 8.0 + (size.width - 16.0) * f;
    let w = ui.window();
    use slint::platform::{PointerEventButton::Left, WindowEvent};
    w.dispatch_event(WindowEvent::PointerPressed { position: slint::LogicalPosition::new(x(0.2), y), button: Left });
    for f in [0.35, 0.5, 0.65, 0.8] {
        w.dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x(f), y) });
        // The app answers each edit with a fresh snapshot.
        let last = said.borrow().iter().rev().find_map(|i| match i {
            Intent::Edit("bar.opacity", Value::Text(t)) => t.parse::<u32>().ok(),
            _ => None,
        });
        cfg.bar_style.opacity = last.unwrap_or(cfg.bar_style.opacity);
        after_edit(&ui, &cfg);
    }
    w.dispatch_event(WindowEvent::PointerReleased { position: slint::LogicalPosition::new(x(0.8), y), button: Left });
    let edits: Vec<_> = said.borrow().iter().filter(|i| matches!(i, Intent::Edit("bar.opacity", _))).cloned().collect();
    assert_eq!(edits.len(), 5, "{edits:?}");
    // 20..100 over the track: released at 0.8 of it.
    assert_eq!(edits.last(), Some(&Intent::Edit("bar.opacity", Value::Text("84".into()))));
}

#[test]
fn every_bar_colour_entry_writes_its_value() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    let press = |label: &str, want: &str, key: &'static str| {
        one(&ui, label, AccessibleRole::RadioButton).invoke_accessible_default_action();
        assert_eq!(said.borrow().last(), Some(&Intent::Edit(key, Value::Text(want.into()))), "{label}");
    };
    press("Bar background: As the palette", "palette", "bar.background");
    press("Bar accent: Wallpaper", "wallpaper", "bar.accent");
    let hex = format!("#{:06X}", settings::role_swatches("bar.muted")[1]);
    press(&format!("Bar quiet ink: {hex}"), &hex, "bar.muted");
    one(&ui, "Bar surface: More…", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::PickColour("bar.surface")));
    assert!(found(&ui, "Bar foreground: As the palette").len() == 1, "every colour row has the entry");
    assert!(found(&ui, "Bar quiet ink").iter().all(|e| e.accessible_role() != Some(AccessibleRole::TextInput)), "the text fields are gone");
}

#[test]
fn the_file_s_palette_wallpaper_or_hex_lights_the_matching_swatch() {
    use niriwin::model::bar_style::Tint;
    let (ui, _) = window();
    let mut cfg = Config::default();
    let hex = settings::role_swatches("bar.surface")[0];
    cfg.bar_style.background = Tint::Palette;
    cfg.bar_style.accent = Tint::Wallpaper;
    cfg.bar_style.surface = Tint::Rgb(hex);
    show(&ui, &snapshot(&cfg));
    let lit = |label: &str| one(&ui, label, AccessibleRole::RadioButton).accessible_checked();
    assert_eq!(lit("Bar background: As the palette"), Some(true));
    assert_eq!(lit("Bar accent: Wallpaper"), Some(true));
    assert_eq!(lit("Bar accent: As the palette"), Some(false));
    assert_eq!(lit(&format!("Bar surface: #{hex:06X}")), Some(true));
    assert_eq!(lit("Bar surface: As the palette"), Some(false));
}

#[test]
fn a_broken_file_is_said_in_the_window_while_the_last_config_stays() {
    let (ui, _) = window();
    let cfg = Config::default();
    let mut session = Session::new(&cfg);
    let error = niriwin::model::config::parse_error("[bar\nheight = 3").expect("not toml");
    session.set_file_error(Some(error.clone()));
    show(&ui, &session.snapshot(&cfg));
    assert!(!found(&ui, &error).is_empty(), "the error is on screen");
    session.set_file_error(None);
    show(&ui, &session.snapshot(&cfg));
    assert!(found(&ui, &error).is_empty(), "and gone once the file reads");
}

// ------------------------------------------------------------------ the widget page (widget-looks/13)

fn door_edit(cfg: &mut Config, op: WidgetEdit) {
    assert!(settings::edit(cfg, WIDGETS, &Value::Widget(op)));
}

fn last_edit(said: &Rc<RefCell<Vec<Intent>>>) -> WidgetEdit {
    let got = said.borrow().last().cloned();
    let Some(Intent::Edit(WIDGETS, Value::Widget(op))) = got else { panic!("{got:?}") };
    op
}

fn own_tokens(ui: &ConfigWindow) -> Vec<String> {
    use slint::Model;
    ui.get_widget_looks().iter().filter(|t| t.own).map(|t| t.key.to_string()).collect()
}

fn page_of(cfg: &Config, index: usize) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    let (ui, said) = window();
    show(&ui, &snapshot(cfg));
    ui.set_studio(true);
    ui.invoke_widget_pick(index as i32);
    (ui, said)
}

fn token_label(name: &str) -> &'static str {
    niriwin::model::bar_style::token(name).unwrap().label
}

#[test]
fn an_override_is_own_the_rest_shared_and_its_reset_clears_it() {
    use slint::Model;
    let mut cfg = Config::default();
    door_edit(&mut cfg, WidgetEdit::SetOverride { index: 0, token: "active", value: TokenVal::Word("fill") });
    let (ui, said) = page_of(&cfg, 0);
    assert_eq!(own_tokens(&ui), ["active"]);
    assert_eq!(ui.get_widget_looks().row_count(), bw::OVERRIDABLE.len());
    one(&ui, &format!("Back to the shell's {}", token_label("active").to_lowercase()), AccessibleRole::Button)
        .invoke_accessible_default_action();
    assert_eq!(last_edit(&said), WidgetEdit::ClearOverride { index: 0, token: "active" });
    door_edit(&mut cfg, last_edit(&said));
    show(&ui, &snapshot(&cfg));
    assert!(own_tokens(&ui).is_empty());
}

#[test]
fn a_changed_token_becomes_the_widgets_own() {
    let (ui, said) = page_of(&Config::default(), 0);
    ui.invoke_widget_look("lowercase".into(), "true".into());
    assert_eq!(last_edit(&said), WidgetEdit::SetOverride { index: 0, token: "lowercase", value: TokenVal::Flag(true) });
}

#[test]
fn whole_widget_reset_and_reset_widgets_send_their_intents() {
    let mut cfg = Config::default();
    door_edit(&mut cfg, WidgetEdit::SetOverride { index: 0, token: "active", value: TokenVal::Word("fill") });
    let (ui, said) = page_of(&cfg, 0);
    one(&ui, "Back to the shell's look", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(last_edit(&said), WidgetEdit::Reset(0));
    // With nothing chosen the whole shell's own page has the rest.
    ui.set_widget_selected(-1);
    one(&ui, "Reset widgets", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(last_edit(&said), WidgetEdit::ResetAll);
}

#[test]
fn a_clock_page_has_no_workspaces_settings_and_a_workspaces_page_its_count() {
    let cfg = Config::default();
    let clock = cfg.widgets().iter().position(|w| w.kind == Kind::Clock).unwrap();
    let (ui, said) = page_of(&cfg, clock);
    let keys = |ui: &ConfigWindow| -> Vec<String> { slint::Model::iter(&ui.get_widget_options()).map(|o| o.key.to_string()).collect() };
    assert_eq!(keys(&ui), ["date"]);
    assert!(found(&ui, "Workspaces shown").is_empty());
    ui.invoke_widget_pick(0);
    assert_eq!(keys(&ui), ["names", "icons", "workspaces"]);
    let shown = one(&ui, "Workspaces shown", AccessibleRole::TextInput);
    assert_eq!(shown.accessible_value().as_deref(), Some("5"));
    shown.set_accessible_value("7");
    assert_eq!(last_edit(&said), WidgetEdit::SetOption { index: 0, key: "workspaces", value: "7".into() });
    one(&ui, "Program icons", AccessibleRole::Combobox).set_accessible_value("active");
    assert_eq!(last_edit(&said), WidgetEdit::SetOption { index: 0, key: "icons", value: "active".into() });
    one(&ui, "Names", AccessibleRole::Combobox).set_accessible_value("none");
    assert_eq!(last_edit(&said), WidgetEdit::SetOption { index: 0, key: "names", value: "none".into() });
}

#[test]
fn a_kind_added_to_an_edge_that_is_off_makes_it_a_band_first() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::parse("[shell]\nkind = \"bar\"\n[shell.top]\nstate = \"off\"\n")));
    let media = bw::KINDS.iter().position(|k| *k == Kind::Media).unwrap();
    ui.invoke_widget_add(media as i32);
    let got = said.borrow().last().cloned();
    let Some(Intent::EditAll(edits)) = got else { panic!("{got:?}") };
    assert_eq!((edits[0].0, &edits[0].1), ("shell.top.state", &Value::Chosen("band")));
    assert!(matches!(&edits[1].1, Value::Widget(WidgetEdit::Insert { kind: Kind::Media, edge: Side::Top, .. })));
}

