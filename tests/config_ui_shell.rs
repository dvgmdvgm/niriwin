//! **The configurator's one Shell tab** (unified-shell ticket 19, stories 63-70), driven
//! headless like `tests/config_ui_bar.rs`: a snapshot in through `show`, controls found by their
//! accessible label, intents out of `wire`.
//!
//! The parity test: every key the shell takes in the file has a control here.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::Config;
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::model::shell_config::{self, SIDES};
use niriwin::model::settings::{self, Value};
use niriwin::shell::config_ui::{show, show_tray, wire, ConfigWindow};
use niriwin::shell::tray_host::TrayIcon;
use slint::{ComponentHandle, Model};

const SHELL_TAB: i32 = 6;
const SHELF_TAB: i32 = 7;

fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(1100.0, 9000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(SHELL_TAB);
    (ui, said)
}

fn snapshot(cfg: &Config) -> Snapshot {
    Session::new(cfg).snapshot(cfg)
}

fn plain(cfg: &Config) -> Snapshot {
    Session::new(cfg).snapshot(cfg)
}

fn tab(ui: &ConfigWindow, name: &str) -> Option<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, name).find(|e| e.accessible_role() == Some(AccessibleRole::Tab))
}

/// The controls labelled `label` on the Shell tab: anything a person can act on, not a card's
/// title, the tab itself or a line of text.
fn controls(ui: &ConfigWindow, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(ui, label)
        .filter(|e| {
            !matches!(
                e.accessible_role(),
                None | Some(
                    AccessibleRole::None
                        | AccessibleRole::Groupbox
                        | AccessibleRole::Text
                        | AccessibleRole::Tab
                        | AccessibleRole::TabPanel
                )
            )
        })
        .collect()
}

/// Every part of the Shell tab in turn, then the builder on each edge and with each part of the inspector;
/// `each` says when to stop there.
fn everywhere(ui: &ConfigWindow, mut each: impl FnMut() -> bool) -> bool {
    ui.set_studio(false);
    for part in 0..4 {
        ui.set_shell_part(part);
        if each() {
            return true;
        }
    }
    ui.set_studio(true);
    for (edge, facet) in (0..4).flat_map(|e| (0..3).map(move |f| (e, f))) {
        ui.set_rail_edge(edge);
        ui.set_facet(facet);
        if each() {
            return true;
        }
    }
    false
}

fn one(ui: &ConfigWindow, label: &str, role: AccessibleRole) -> ElementHandle {
    let there = |ui: &ConfigWindow| controls(ui, label).into_iter().any(|e| e.accessible_role() == Some(role));
    if !there(ui) {
        everywhere(ui, || there(ui));
    }
    let all: Vec<_> = controls(ui, label).into_iter().filter(|e| e.accessible_role() == Some(role)).collect();
    assert!(!all.is_empty(), "no {role:?} labelled {label:?} on the Shell tab");
    all.into_iter().next().unwrap()
}

fn label_of(id: &str) -> &'static str {
    settings::entries().iter().find(|e| e.id == id).map(|e| e.label).unwrap_or_else(|| panic!("{id} has no row"))
}

#[test]
fn the_shell_scale_is_a_slider_and_the_frame_sketch_reads_it() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.frame.scale = 1.5;
    show(&ui, &plain(&cfg));
    let scale = one(&ui, label_of("frame.scale"), AccessibleRole::Slider);
    assert_eq!(scale.accessible_value().as_deref(), Some("1.5"));
    scale.set_accessible_value("1.2");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.scale", Value::Text("1.2".into()))));
    // The sketch on the frame's page is drawn at that scale.
    show(&ui, &plain(&cfg));
    assert_eq!(ui.get_shell_knobs().row_data(ui.get_preview_at().shell_scale as usize).unwrap().value, 1.5);
}

#[test]
fn every_preview_reads_its_row_by_key() {
    let (ui, _) = window();
    show(&ui, &snapshot(&Config::default()));
    let at = ui.get_preview_at();
    let key = |m: slint::ModelRc<niriwin::shell::config_ui::KnobData>, i: i32| m.row_data(i as usize).map(|k| k.key.to_string());
    for (got, want) in [
        (key(ui.get_ring_knobs(), at.ring), "appearance.ring"),
        (key(ui.get_chrome_knobs(), at.tab_strip), "appearance.tab-strip"),
        (key(ui.get_shell_knobs(), at.shell_scale), "frame.scale"),
        (key(ui.get_shelf_knobs(), at.shelf_hold), "shelf.open-on-hold"),
        (key(ui.get_overview_knobs(), at.overview_zoom), "layout.overview-zoom"),
    ] {
        assert_eq!(got.as_deref(), Some(want));
    }
    let token = |i: i32| ui.get_bar_tokens().row_data(i as usize).map(|t| t.key.to_string());
    for (got, want) in [
        (token(at.bar_shape), "bar.shape"),
        (token(at.bar_theme), "bar.theme"),
        (token(at.bar_radius), "bar.radius"),
        (token(at.bar_pill_radius), "bar.pill-radius"),
    ] {
        assert_eq!(got.as_deref(), Some(want));
    }
}

#[test]
fn no_show_the_top_bar_control_remains() {
    let (ui, _) = window();
    show(&ui, &plain(&Config::default()));
    assert!(controls(&ui, "Show the top bar").is_empty());
}

#[test]
fn a_switch_and_a_slider_speak_through_the_one_edit_door() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    let rounding = one(&ui, label_of("frame.rounding"), AccessibleRole::Slider);
    assert_eq!(rounding.accessible_value().as_deref(), Some("25"));
    rounding.set_accessible_value("14");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.rounding", Value::Text("14".into()))));
}

#[test]
fn units_are_chosen_by_their_words() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    one(&ui, "imperial", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.units", Value::Chosen("imperial"))));
}

#[test]
fn the_dashboard_fields_are_typed_text() {
    let (ui, said) = window();
    show(&ui, &snapshot(&Config::default()));
    let field = one(&ui, label_of("frame.weather-location"), AccessibleRole::TextInput);
    field.set_accessible_value("Valencia");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.weather-location", Value::Text("Valencia".into()))));
    one(&ui, label_of("frame.avatar"), AccessibleRole::TextInput).set_accessible_value("C:\\me.png");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.avatar", Value::Text("C:\\me.png".into()))));
}

/// One icon of Telegram's in the notification area, as the frame's tray host hands it over.
fn telegram() -> TrayIcon {
    TrayIcon {
        key: 7,
        tip: "Telegram\n3 unread".into(),
        exe: "C:\\Apps\\Telegram.exe".into(),
        id: "1".into(),
        bgra: Some((1, 1, std::sync::Arc::new(vec![0, 0, 255, 255]))),
        hidden: false,
    }
}

#[test]
fn the_tray_card_lists_the_icons_present_with_their_switches_and_the_absent_with_forget() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.frame.tray.pinned = vec!["steam.exe".into()];
    cfg.frame.tray.hidden = vec!["onedrive.exe".into(), "steam.exe".into()];
    show(&ui, &snapshot(&cfg));
    show_tray(&ui, &cfg, &[telegram()]);

    let pin = one(&ui, label_of("frame.tray-pinned"), AccessibleRole::Switch);
    assert_eq!(pin.accessible_description().as_deref(), Some("telegram.exe"));
    assert_eq!(pin.accessible_checked(), Some(false));
    pin.invoke_accessible_default_action();
    assert_eq!(
        said.borrow().last(),
        Some(&Intent::Edit("frame.tray-pinned", Value::Text("steam.exe, telegram.exe#1".into())))
    );
    one(&ui, label_of("frame.tray-hidden"), AccessibleRole::Switch).invoke_accessible_default_action();
    assert_eq!(
        said.borrow().last(),
        Some(&Intent::Edit("frame.tray-hidden", Value::Text("onedrive.exe, steam.exe, telegram.exe#1".into())))
    );

    // Steam is in both lists and not running: one Forget takes it out of both.
    let forget = controls(&ui, "Forget");
    assert_eq!(forget.len(), 2, "steam.exe, then onedrive.exe");
    said.borrow_mut().clear();
    forget[0].invoke_accessible_default_action();
    assert_eq!(
        *said.borrow(),
        vec![
            Intent::Edit("frame.tray-pinned", Value::Text("".into())),
            Intent::Edit("frame.tray-hidden", Value::Text("onedrive.exe".into())),
        ]
    );
}

fn side_title(word: &str) -> String {
    format!("{}{} edge", word[..1].to_uppercase(), &word[1..])
}

/// The label a key of the new shape wears on the tab.
fn shell_label(id: &str) -> String {
    let rest = id.strip_prefix("shell.").unwrap();
    let drawer = |n: &str| settings::entries().iter().find(|e| e.id == format!("frame.{n}")).unwrap().label.to_string();
    if let Some((side, key)) = rest.split_once('.') {
        return format!("{} {key}", side_title(side));
    }
    match (rest.strip_suffix("-edge"), rest.strip_suffix("-zone")) {
        (Some(d), _) => format!("{} edge", drawer(d)),
        (_, Some(d)) => format!("{} zone", drawer(d)),
        _ => drawer(rest),
    }
}

#[test]
fn the_tab_row_has_one_shell_tab_and_no_bar_or_frame_tab() {
    let (ui, _) = window();
    show(&ui, &plain(&Config::default()));
    for gone in ["Top bar", "Bar", "Frame"] {
        assert!(tab(&ui, gone).is_none(), "{gone} is not a tab any more");
    }
    let tabs: Vec<_> = ElementHandle::find_by_accessible_label(&ui, "Shell")
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Tab))
        .collect();
    assert_eq!(tabs.len(), 1);
    tabs[0].invoke_accessible_default_action();
    assert_eq!(ui.get_tab(), SHELL_TAB);
    // The menu still holds every section, one row each, inside the window.
    let rows: Vec<_> = ["Appearance", "Layout", "Workspaces", "Motion", "Overview", "Rules", "Shell", "Shelf", "Input", "Bindings", "Program"]
        .iter()
        .map(|n| tab(&ui, n).unwrap_or_else(|| panic!("no {n} tab")))
        .collect();
    let bottom = rows.iter().map(|r| r.absolute_position().y + r.size().height).fold(0.0, f32::max);
    assert!(bottom <= ui.window().size().height as f32 / ui.window().scale_factor(), "the tab row fits the window");
}

/// A label on the tab.
fn on_the_tab_as_it_is(ui: &ConfigWindow, label: &str) -> bool {
    everywhere(ui, || !controls(ui, label).is_empty())
}

fn on_the_tab(ui: &ConfigWindow, label: &str) -> bool {
    let cfg = Config::default();
    show(ui, &plain(&cfg));
    show_tray(ui, &cfg, &[telegram()]);
    everywhere(ui, || !controls(ui, label).is_empty())
}

#[test]
fn every_key_the_shell_takes_in_the_file_has_a_control_on_the_shell_tab() {
    let (ui, _) = window();
    show_tray(&ui, &Config::default(), &[telegram()]);
    // The new shape: a state, a thickness, a widget list per edge; a switch and an edge per
    // drawer.
    for id in shell_config::keys() {
        // A drawer's switch, edge and zone are set by dragging its palette chip onto the mock.
        let rest = id.strip_prefix("shell.").unwrap();
        let drawer = shell_config::DRAWERS.iter().find(|d| rest.strip_suffix("-edge").or(rest.strip_suffix("-zone")).unwrap_or(rest) == **d);
        // Trigger and hover-delay keys get their controls with the preview's trigger handles (shell-taskbar ticket 07).
        if id.ends_with("-trigger") || id.ends_with("-trigger-area") || id.ends_with("hover-delay") || id.ends_with("hover-grace") {
            continue;
        }
        // A zone's bindings are edited by selecting the empty zone in the preview (a later ticket).
        if shell_config::zone_binding_key(&id) {
            continue;
        }
        // An edge's widget list is the mock's chips.
        if id.ends_with(".widgets") {
            assert!(on_the_tab(&ui, "Monitor mock"), "`{id}` has no mock to hold it");
            continue;
        }
        let label = match drawer {
            _ if id == "shell.desk" => "Dressed empty desk".to_string(),
            Some(d) => format!("Drawer {}", shell_label(&format!("shell.{d}"))),
            None => shell_label(&id),
        };
        assert!(on_the_tab(&ui, &label), "`{id}` (\"{label}\") has no control on the Shell tab");
    }
    // The old keys, read still. Superseded by the new shape, and so without a row of their own:
    // the drawers' switches (`shell.<drawer>`), `bar.enabled` (the top
    // edge's state). The animation scale's control is on Motion.
    let old: Vec<String> = settings::frame_keys()
        .into_iter()
        .chain(settings::bar_keys())
        .filter(|id| !shell_config::DRAWERS.iter().any(|d| *id == format!("frame.{d}")))
        .collect();
    for id in old {
        let label = match id.as_str() {
            "bar.widgets" => "Widgets".to_string(),
            "bar.preset" => "A — Amber Native".to_string(),
            "bar.background" | "bar.foreground" | "bar.accent" | "bar.muted" | "bar.surface" => {
                format!("Bar {}", label_of(&id).to_lowercase())
            }
            other => label_of(other).to_string(),
        };
        // The preset tiles carry their own names; the widget list is the edges' lists.
        let found = match id.as_str() {
            "bar.widgets" => on_the_tab(&ui, "Monitor mock"),
            "bar.preset" => on_the_tab(&ui, &label),
            _ => on_the_tab(&ui, &label),
        };
        assert!(found, "`{id}` (\"{label}\") has no control on the Shell tab");
    }
    // Every field of a widget: select one, and each field wears its own control.
    // Label, icon and command are a custom button's only (widget-looks/13).
    let mut cfg = Config::default();
    assert!(settings::edit(
        &mut cfg,
        shell_config::WIDGETS,
        &Value::Widget(shell_config::WidgetEdit::Insert {
            kind: niriwin::model::bar_widgets::Kind::Custom,
            edge: shell_config::Side::Top,
            zone: niriwin::model::bar_widgets::Zone::Right,
            position: None,
        }),
    ));
    show(&ui, &plain(&cfg));
    let custom = cfg.shell_settings().edges.iter().flat_map(|e| e.widgets.iter()).position(|w| w.kind == niriwin::model::bar_widgets::Kind::Custom);
    ui.invoke_widget_pick(custom.unwrap() as i32);
    for label in niriwin::model::bar_widgets::FIELD_LABELS {
        // (A button has no panel of its own to open.)
        if label != "Panel opens on" {
            assert!(everywhere(&ui, || ElementHandle::find_by_accessible_label(&ui, label).next().is_some()), "the widget field \"{label}\" has no control");
        }
    }
}

#[test]
fn one_reset_button_returns_the_shell_to_its_default() {
    let (ui, said) = window();
    show(&ui, &plain(&Config::default()));
    for tile in ["Bar", "Frame", "Custom"] {
        assert!(ElementHandle::find_by_accessible_label(&ui, tile).all(|e| e.accessible_role() != Some(AccessibleRole::RadioButton)), "{tile}: no layout tiles");
    }
    one(&ui, "Reset arrangement", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::Edit(shell_config::RESET_SHELL, Value::Pressed)));
}

#[test]
fn four_edge_sections_each_say_their_state_and_thickness_and_the_mock_holds_the_widgets() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.shell_file.thickness[shell_config::Side::Left as usize] = Some(48.0);
    show(&ui, &plain(&cfg));
    for side in SIDES {
        let title = side_title(side.word());
        assert!(on_the_tab_as_it_is(&ui, &format!("{title} state")), "{title} state");
        assert!(on_the_tab_as_it_is(&ui, &format!("{title} thickness")), "{title} thickness");
    }
    assert_eq!(one(&ui, "Left edge thickness", AccessibleRole::Slider).accessible_value().as_deref(), Some("48"));
    // The top edge's widgets are chips on the mock; a click on one picks it.
    assert_eq!(ui.get_widget_selected(), -1);
    one(&ui, "Clock (mock)", AccessibleRole::Button).invoke_accessible_default_action();
    assert!(ui.get_widget_selected() >= 0);
    // A state and a thickness leave as the one key each.
    ui.invoke_chosen("shell.bottom.state".into(), 2);
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.bottom.state", Value::Chosen("band"))));
    one(&ui, "Left edge thickness", AccessibleRole::Slider).set_accessible_value("66");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.left.thickness", Value::Text("66".into()))));
    // The segmented state reads the file's.
    cfg.shell_file.state[shell_config::Side::Left as usize] = Some(shell_config::EdgeState::Band);
    show(&ui, &plain(&cfg));
    assert_eq!(one(&ui, "Left edge state", AccessibleRole::RadioGroup).accessible_value().as_deref(), Some("band"));
}

#[test]
fn a_widget_names_its_edge_and_the_whole_list_leaves_with_that_one_change() {
    let (ui, said) = window();
    let cfg = Config::default();
    show(&ui, &plain(&cfg));
    let flat: Vec<_> = cfg.shell_settings().edges.iter().flat_map(|e| e.widgets.clone()).collect();
    let clock = flat.iter().position(|w| w.kind == niriwin::model::bar_widgets::Kind::Clock).unwrap();
    ui.invoke_widget_pick(clock as i32);
    one(&ui, "Widget edge", AccessibleRole::Combobox);
    ui.invoke_widget_field(clock as i32, "edge".into(), "left".into());
    let got = said.borrow().last().cloned();
    let Some(Intent::Edit("bar.widgets", Value::Widgets(v))) = got else { panic!("{got:?}") };
    assert_eq!(v.len(), flat.len());
    assert_eq!(v[clock].edge, shell_config::Side::Left);
    assert!(v.iter().enumerate().all(|(i, w)| i == clock || *w == flat[i]));
}

#[test]
fn the_drawers_are_a_palette_on_the_mock_and_their_keys_still_speak_through_the_edit_door() {
    let (ui, said) = window();
    show(&ui, &plain(&Config::default()));
    for d in shell_config::DRAWERS {
        one(&ui, &format!("Drawer {}", shell_label(&format!("shell.{d}"))), AccessibleRole::Button);
    }
    ui.invoke_chosen("shell.osd-edge".into(), 3);
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("shell.osd-edge", Value::Chosen("bottom"))));
}

#[test]
fn there_is_one_style_the_preset_s_and_no_scheme_controls() {
    let (ui, _) = window();
    show(&ui, &plain(&Config::default()));
    assert!(on_the_tab_as_it_is(&ui, label_of("bar.shape")) && on_the_tab_as_it_is(&ui, label_of("frame.rounding")));
    for gone in ["Scheme source", "Scheme variant", "Frame light or dark", "Frame opacity", "Transparency", "scheme"] {
        assert!(!on_the_tab_as_it_is(&ui, gone), "{gone} is gone with the Frame look");
    }
}

#[test]
fn shelf_is_available_in_every_layout_and_says_nothing_about_the_bar() {
    let (ui, _) = window();
    let mut cfg = Config::default();
    for (key, value) in [("shell.top.state", "band"), ("shell.left.state", "band"), ("shell.top.state", "off")] {
        assert!(settings::edit(&mut cfg, key, &Value::Chosen(value)));
        show(&ui, &plain(&cfg));
        let shelf = tab(&ui, "Shelf").unwrap();
        assert_eq!((shelf.accessible_enabled(), shelf.accessible_description().unwrap_or_default().as_str()), (Some(true), ""), "{value}");
        ui.set_tab(SHELF_TAB);
        for text in ["needs the top bar", "needs the Frame shell"] {
            assert!(ElementHandle::find_by_accessible_label(&ui, text).next().is_none(), "{text} under {value}");
        }
    }
}

#[test]
fn a_skin_is_chosen_by_its_word() {
    let (ui, said) = window();
    let mut cfg = Config::default();
    cfg.frame.skin = niriwin::model::skin::Skin::Glass;
    show(&ui, &snapshot(&cfg));
    assert_eq!(one(&ui, "Glass", AccessibleRole::RadioButton).accessible_checked(), Some(true));
    one(&ui, "Amber", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.skin", Value::Chosen("amber"))));
    // Every skin the program has can be chosen here.
    for skin in niriwin::model::skin::SKINS {
        one(&ui, skin.title(), AccessibleRole::RadioButton);
    }
    one(&ui, "Skin", AccessibleRole::RadioGroup).set_accessible_value("shade");
    assert_eq!(said.borrow().last(), Some(&Intent::Edit("frame.skin", Value::Chosen("shade"))));
}
