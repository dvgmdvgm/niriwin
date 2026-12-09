//! **The configurator seam, from the window's side** (`configurator-port/03`, `/04`): the
//! Settings tab's test file. The Slint
//! window driven headless through Slint's testing backend. A snapshot goes in through
//! [`show`], elements are found by their accessible label - the same names a screen reader
//! reads - and what comes out is the list of intents [`wire`] emitted.
//!
//! Element lookup needs Slint's element debug info, which `build.rs` compiles into dev and
//! test builds only.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::{Config, Margin, NamedColumn, NamedWorkspace, Output};
use niriwin::model::ids::MonitorId;
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::model::settings::{entries, PresetAxis, Value};
use niriwin::shell::config_ui::{show, wire, ConfigWindow, Theme};
use niriwin::model::width::WidthPreset;
use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, Model};

/// A fresh window on the testing backend, wired to a plain list of intents. Tall enough
/// that every card is on screen: the element search skips what a settings page has
/// scrolled out of view (`the_settings_page_scrolls_by_keyboard...` covers scrolling).
fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    window_sized(900.0, 6000.0)
}

fn window_sized(w: f32, h: f32) -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(w, h));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    (ui, said)
}

fn snapshot(gap: f64, dirty: usize) -> Snapshot {
    let cfg = Config { gap, ..Config::default() };
    let mut session = Session::new(&cfg);
    let mut live = cfg.clone();
    for n in 0..dirty {
        // Distinct keys, so the count is `dirty`.
        let key = ["layout.gap", "layout.margin-left", "appearance.ring"][n];
        session.apply(&mut live, &Intent::Edit(key, Value::Text("2".into())));
    }
    Snapshot { config: cfg, ..session.snapshot(&live) }
}

const TABS: i32 = 11;

/// Every element called `text`, looked for as a person would: on the tab showing, then on
/// each tab in turn. The search skips a hidden tab, so the tab that has one stays chosen.
fn find(ui: &ConfigWindow, text: &str) -> Vec<ElementHandle> {
    let here = ui.get_tab();
    for t in std::iter::once(here).chain(0..TABS) {
        ui.set_tab(t);
        let found: Vec<_> = ElementHandle::find_by_accessible_label(ui, text).collect();
        if !found.is_empty() {
            return found;
        }
    }
    ui.set_tab(here);
    Vec::new()
}

fn gap_slider(ui: &ConfigWindow) -> ElementHandle {
    let found: Vec<_> = find(ui, "Gap between columns")
        .into_iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Slider))
        .collect();
    assert_eq!(found.len(), 1, "exactly one gap slider");
    found.into_iter().next().unwrap()
}

fn button(ui: &ConfigWindow, label: &str) -> ElementHandle {
    let found: Vec<_> = find(ui, label)
        .into_iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::Button))
        .collect();
    assert_eq!(found.len(), 1, "exactly one {label} button");
    found.into_iter().next().unwrap()
}

fn shows_text(ui: &ConfigWindow, text: &str) -> bool {
    !find(ui, text).is_empty()
}

#[test]
fn moving_the_gap_slider_says_one_edit_intent() {
    let (ui, said) = window();
    show(&ui, &snapshot(16.0, 0));

    let slider = gap_slider(&ui);
    assert_eq!(slider.accessible_value().as_deref(), Some("16"));
    slider.set_accessible_value("24");

    assert_eq!(*said.borrow(), vec![Intent::Edit("layout.gap", Value::Text("24".into()))]);
}

#[test]
fn a_changed_snapshot_moves_the_displayed_value() {
    let (ui, _) = window();
    show(&ui, &snapshot(16.0, 0));
    show(&ui, &snapshot(30.0, 1));

    assert_eq!(gap_slider(&ui).accessible_value().as_deref(), Some("30"));
    assert!(shows_text(&ui, "30 px"));
}

#[test]
fn a_gap_past_the_declared_scale_stretches_the_scale_not_the_value() {
    let (ui, _) = window();
    show(&ui, &snapshot(200.0, 0));

    let slider = gap_slider(&ui);
    assert_eq!(slider.accessible_value().as_deref(), Some("200"));
    assert_eq!(slider.accessible_value_maximum(), Some(200.0));
}

#[test]
fn on_a_clean_snapshot_apply_and_save_are_disabled_and_cancel_is_not() {
    let (ui, said) = window();
    show(&ui, &snapshot(16.0, 0));

    assert_eq!(button(&ui, "Apply").accessible_enabled(), Some(false));
    assert_eq!(button(&ui, "Save & Close").accessible_enabled(), Some(false));
    assert_eq!(button(&ui, "Cancel").accessible_enabled(), Some(true));
    assert!(shows_text(&ui, "All edits saved"));

    button(&ui, "Apply").invoke_accessible_default_action();
    assert!(said.borrow().is_empty(), "a disabled Apply says nothing");
}

#[test]
fn on_a_dirty_snapshot_the_strip_counts_and_every_button_speaks() {
    let (ui, said) = window();
    show(&ui, &snapshot(16.0, 2));

    assert!(shows_text(&ui, "2 unsaved edits"));
    button(&ui, "Apply").invoke_accessible_default_action();
    button(&ui, "Save & Close").invoke_accessible_default_action();
    button(&ui, "Cancel").invoke_accessible_default_action();

    assert_eq!(*said.borrow(), vec![Intent::Apply, Intent::SaveAndClose, Intent::Cancel]);
}


// ------------------------------------------------------------------ ticket 04
//
// One control of each kind, found by the settings table's own label (so the markup's
// words cannot drift from the table), driven the way a screen reader drives it, and
// judged by the intent it emits. Where the model refuses, the refused intent goes through
// the real `Session` and the window is shown the snapshot that comes back.

/// The table's label for a key - what the control must be called.
fn label(id: &str) -> &'static str {
    entries().iter().find(|e| e.id == id).unwrap_or_else(|| panic!("{id} in the table")).label
}

fn note(id: &str) -> &'static str {
    entries().iter().find(|e| e.id == id).unwrap().note
}

/// The one element called `id`'s table label that has `role`.
fn control(ui: &ConfigWindow, id: &str, role: AccessibleRole) -> ElementHandle {
    labelled(ui, label(id), role)
}

fn labelled(ui: &ConfigWindow, text: &str, role: AccessibleRole) -> ElementHandle {
    let found: Vec<_> = find(ui, text)
        .into_iter()
        .filter(|e| e.accessible_role() == Some(role))
        .collect();
    assert_eq!(found.len(), 1, "exactly one {role:?} called {text:?}");
    found.into_iter().next().unwrap()
}

/// The pump's half, in miniature: a session and its live config.
struct Pump {
    session: Session,
    live: Config,
    /// The monitors "connected", as the real pump reads them before publishing.
    outputs: Vec<Output>,
}

impl Pump {
    fn new(cfg: Config) -> Self {
        Pump { session: Session::new(&cfg), live: cfg, outputs: Vec::new() }
    }
    fn snapshot(&self) -> Snapshot {
        Snapshot { outputs: self.outputs.clone(), ..self.session.snapshot(&self.live) }
    }
    /// Applies what the window said and shows it the snapshot that comes back.
    fn answer(&mut self, ui: &ConfigWindow, said: &Rc<RefCell<Vec<Intent>>>) -> Vec<bool> {
        let changed = said.borrow_mut().drain(..).map(|i| self.session.apply(&mut self.live, &i).changed).collect();
        show(ui, &self.snapshot());
        changed
    }
}

fn edit(id: &'static str, value: Value) -> Intent {
    Intent::Edit(id, value)
}

fn text(s: &str) -> Value {
    Value::Text(s.into())
}

const SETTINGS_TAB_KEYS: [(&str, AccessibleRole); 16] = [
    ("mouse.mod", AccessibleRole::Combobox),
    ("mouse.px-per-unit", AccessibleRole::Slider),
    ("keyboard.keytip-alphabet", AccessibleRole::TextInput),
    ("keyboard.chord-sheet", AccessibleRole::Switch),
    ("layout.gap", AccessibleRole::Slider),
    ("layout.margin-left", AccessibleRole::Slider),
    ("layout.margin-right", AccessibleRole::Slider),
    ("layout.margin-top", AccessibleRole::Slider),
    ("layout.margin-bottom", AccessibleRole::Slider),
    ("layout.center-focused-column", AccessibleRole::RadioGroup),
    ("layout.floating-width", AccessibleRole::Slider),
    ("layout.floating-height", AccessibleRole::Slider),
    ("window.default-width", AccessibleRole::RadioGroup),
    ("window.width-cycle", AccessibleRole::List),
    ("window.full-width-when-alone", AccessibleRole::Switch),
    ("window.corners", AccessibleRole::Combobox),
];

#[test]
fn every_control_of_the_three_cards_wears_its_table_label_and_note() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    for (id, role) in SETTINGS_TAB_KEYS {
        let c = control(&ui, id, role);
        assert_eq!(c.accessible_description().as_deref(), Some(note(id)), "{id}: the note");
    }
}

#[test]
fn the_dropdown_says_the_chosen_word_and_refuses_one_it_does_not_list() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let modifier = control(&ui, "mouse.mod", AccessibleRole::Combobox);
    assert_eq!(modifier.accessible_value().as_deref(), Some("win"));
    modifier.set_accessible_value("alt");
    modifier.set_accessible_value("hyper");
    assert_eq!(*said.borrow(), vec![edit("mouse.mod", Value::Chosen("alt"))], "an unlisted word says nothing");

    pump.answer(&ui, &said);
    assert_eq!(modifier.accessible_value().as_deref(), Some("alt"), "the snapshot moves it");
    modifier.invoke_accessible_increment_action();
    assert_eq!(*said.borrow(), vec![edit("mouse.mod", Value::Chosen("shift"))], "the next word in the list");
}

#[test]
fn the_window_section_offers_the_corner_shape_as_a_dropdown() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let corners = control(&ui, "window.corners", AccessibleRole::Combobox);
    assert_eq!(corners.accessible_value().as_deref(), Some("round"));
    corners.set_accessible_value("square");
    corners.set_accessible_value("pointy");
    assert_eq!(*said.borrow(), vec![edit("window.corners", Value::Chosen("square"))], "an unlisted word says nothing");
    pump.answer(&ui, &said);
    assert_eq!(corners.accessible_value().as_deref(), Some("square"), "the snapshot moves it");
}

#[test]
fn the_ratio_slider_speaks_in_tenths_and_the_model_refuses_a_zero() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let speed = control(&ui, "mouse.px-per-unit", AccessibleRole::Slider);
    assert_eq!(speed.accessible_value_minimum(), Some(0.1));
    assert_eq!(speed.accessible_value_maximum(), Some(5.0));
    speed.set_accessible_value("1.5");
    speed.set_accessible_value("9");
    assert_eq!(
        *said.borrow(),
        vec![edit("mouse.px-per-unit", text("1.5")), edit("mouse.px-per-unit", text("5"))],
        "a value past the scale is held at its end"
    );
    pump.answer(&ui, &said);
    assert_eq!(speed.accessible_value().as_deref(), Some("5"));

    // A zero the file could not hold: typed into the seam, refused by the model, and the
    // window shown the old value again.
    said.borrow_mut().push(edit("mouse.px-per-unit", text("0")));
    assert_eq!(pump.answer(&ui, &said), vec![false], "refused");
    assert_eq!(speed.accessible_value().as_deref(), Some("5"));
}

#[test]
fn the_margin_slider_says_whole_pixels() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());

    let margin = control(&ui, "layout.margin-left", AccessibleRole::Slider);
    margin.set_accessible_value("12.4");
    margin.invoke_accessible_increment_action();
    assert_eq!(*said.borrow(), vec![edit("layout.margin-left", text("12")), edit("layout.margin-left", text("13"))]);
}

#[test]
fn each_margin_side_has_its_own_field() {
    let (ui, said) = window();
    let cfg = Config { margin: Margin { left: 1.0, right: 2.0, top: 3.0, bottom: 4.0 }, ..Config::default() };
    show(&ui, &Pump::new(cfg).snapshot());
    for (side, shown) in [("left", "1"), ("right", "2"), ("top", "3"), ("bottom", "4")] {
        let id = format!("layout.margin-{side}");
        let s = control(&ui, &id, AccessibleRole::Slider);
        assert_eq!(s.accessible_value().as_deref(), Some(shown), "{id}");
    }
    let top = control(&ui, "layout.margin-top", AccessibleRole::Slider);
    top.set_accessible_value("20");
    assert_eq!(*said.borrow(), vec![edit("layout.margin-top", text("20"))]);
}

#[test]
fn the_floating_size_sliders_say_whole_pixels() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());

    let width = control(&ui, "layout.floating-width", AccessibleRole::Slider);
    assert_eq!(width.accessible_value().as_deref(), Some("1280"));
    width.set_accessible_value("1000.4");
    assert_eq!(*said.borrow(), vec![edit("layout.floating-width", text("1000"))]);

    said.borrow_mut().clear();
    let height = control(&ui, "layout.floating-height", AccessibleRole::Slider);
    height.set_accessible_value("600");
    assert_eq!(*said.borrow(), vec![edit("layout.floating-height", text("600"))]);
}

#[test]
fn the_keytip_letters_field_shows_the_alphabet_and_refuses_a_bad_one() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let letters = control(&ui, "keyboard.keytip-alphabet", AccessibleRole::TextInput);
    assert_eq!(letters.accessible_value().as_deref(), Some("asdghklqwertyuiopzxcvbnmfj"));
    letters.set_accessible_value("jkl");
    assert_eq!(*said.borrow(), vec![edit("keyboard.keytip-alphabet", text("jkl"))]);
    assert_eq!(pump.answer(&ui, &said), vec![true]);
    assert_eq!(letters.accessible_value().as_deref(), Some("jkl"));
    for refused in ["j", "ab;"] {
        letters.set_accessible_value(refused);
        assert_eq!(pump.answer(&ui, &said), vec![false], "{refused} refused");
        assert_eq!(letters.accessible_value().as_deref(), Some("jkl"));
    }
}

#[test]
fn the_segmented_choice_says_the_pressed_width_and_lights_what_the_snapshot_says() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let widths = control(&ui, "window.default-width", AccessibleRole::RadioGroup);
    let before = widths.accessible_value().unwrap();
    let other = if before == "2/3" { "1/3" } else { "2/3" };

    labelled(&ui, other, AccessibleRole::RadioButton).invoke_accessible_default_action();
    widths.set_accessible_value("1/2");
    assert_eq!(
        *said.borrow(),
        vec![edit("window.default-width", Value::Chosen(other)), edit("window.default-width", Value::Chosen("1/2"))]
    );
    said.borrow_mut().clear();

    said.borrow_mut().push(edit("window.default-width", Value::Chosen(other)));
    pump.answer(&ui, &said);
    assert_eq!(widths.accessible_value().as_deref(), Some(other));
    assert_eq!(labelled(&ui, other, AccessibleRole::RadioButton).accessible_checked(), Some(true));
    assert_eq!(labelled(&ui, &before, AccessibleRole::RadioButton).accessible_checked(), Some(false));
}

#[test]
fn the_switch_says_the_opposite_of_what_it_shows() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let alone = control(&ui, "window.full-width-when-alone", AccessibleRole::Switch);
    assert_eq!(alone.accessible_checked(), Some(false));
    alone.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("window.full-width-when-alone", Value::Flag(true))]);
    pump.answer(&ui, &said);
    assert_eq!(alone.accessible_checked(), Some(true));
}

#[test]
fn the_chord_sheet_switch_starts_on_and_says_off_when_pressed() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let sheet = control(&ui, "keyboard.chord-sheet", AccessibleRole::Switch);
    assert_eq!(sheet.accessible_checked(), Some(true));
    sheet.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("keyboard.chord-sheet", Value::Flag(false))]);
    pump.answer(&ui, &said);
    assert_eq!(sheet.accessible_checked(), Some(false));
}

// ---------------------------------------------------------------------- the chips

fn three_rungs() -> Config {
    Config { width_cycle: vec![WidthPreset::OneThird, WidthPreset::Half, WidthPreset::Full], ..Config::default() }
}

fn cycle(pump: &Pump) -> Vec<&'static str> {
    pump.live.width_cycle.iter().map(|p| niriwin::model::settings::width_word(*p)).collect()
}

#[test]
fn the_chips_reorder_add_and_remove_each_say_the_new_cycle() {
    let (ui, said) = window();
    let mut pump = Pump::new(three_rungs());
    show(&ui, &pump.snapshot());

    labelled(&ui, "Move 1/3 later", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("window.width-cycle", text("1/2, 1/3, full"))]);
    pump.answer(&ui, &said);
    assert_eq!(cycle(&pump), ["1/2", "1/3", "full"]);

    labelled(&ui, "Move 1/3 earlier", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("window.width-cycle", text("1/3, 1/2, full"))]);
    pump.answer(&ui, &said);

    labelled(&ui, "Add a width", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("window.width-cycle", text("1/3, 1/2, 2/3, full"))]);
    pump.answer(&ui, &said);
    assert_eq!(cycle(&pump), ["1/3", "1/2", "2/3", "full"]);
    assert!(
        !shows_text(&ui, "Add a width"),
        "all four widths in: nothing left to add"
    );

    labelled(&ui, "Remove 1/2", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("window.width-cycle", text("1/3, 2/3, full"))]);
    pump.answer(&ui, &said);
    assert_eq!(cycle(&pump), ["1/3", "2/3", "full"]);
}

#[test]
fn the_full_chip_is_pinned_last_and_its_buttons_say_nothing() {
    let (ui, said) = window();
    show(&ui, &Pump::new(three_rungs()).snapshot());

    for pinned in ["Move full earlier", "Move full later", "Remove full", "Move 1/3 earlier", "Move 1/2 later"] {
        let b = labelled(&ui, pinned, AccessibleRole::Button);
        assert_eq!(b.accessible_enabled(), Some(false), "{pinned} is disabled");
        b.invoke_accessible_default_action();
    }
    assert!(said.borrow().is_empty());
}

// ------------------------------------------------------------ presets (ticket 05)

fn tile(ui: &ConfigWindow, axis: &str, name: &str) -> ElementHandle {
    labelled(ui, &format!("{axis}: {name}"), AccessibleRole::RadioButton)
}

#[test]
fn the_palette_tiles_fit_the_canvas_at_the_minimum_window_size() {
    let (ui, _) = window_sized(720.0, 520.0);
    show(&ui, &Pump::new(Config::default()).snapshot());
    ui.set_tab(0);
    let page = labelled(&ui, "Appearance", AccessibleRole::TabPanel);
    let right = page.absolute_position().x + page.size().width;
    for name in ["Native", "Nord", "Gruvbox", "Catppuccin Mocha", "Tokyo Night", "Solarized Light"] {
        let t = tile(&ui, "Palette", name);
        let edge = t.absolute_position().x + t.size().width;
        assert!(edge <= right, "{name} ends at {edge} px, past the canvas at {right}");
    }
}

/// The pointer, moved onto the middle of `e` - a hover, on the testing backend's window
/// only, never the desktop's.
fn hover(ui: &ConfigWindow, e: &ElementHandle) {
    let (at, size) = (e.absolute_position(), e.size());
    point(ui, at.x + size.width / 2.0, at.y + size.height / 2.0);
}

fn point(ui: &ConfigWindow, x: f32, y: f32) {
    ui.window().dispatch_event(WindowEvent::PointerMoved { position: slint::LogicalPosition::new(x, y) });
    // `changed` handlers run on the next turn of the event loop; this is that turn.
    slint::platform::update_timers_and_animations();
}

#[test]
fn the_presets_card_shows_three_axes_with_the_table_words_and_lights_the_detected_tile() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());

    // The axes sit on Appearance, Layout and Motion; the menu also has a "Motion" tab, so the
    // section is chosen before its group is looked for.
    for (id, axis, section) in
        [("presets.palette", "Palette", 0), ("presets.density", "Density", 1), ("presets.motion", "Motion", 3)]
    {
        ui.set_tab(section);
        let group = control(&ui, id, AccessibleRole::RadioGroup);
        assert_eq!(group.accessible_description().as_deref(), Some(note(id)), "{id}: the note");
        assert_eq!(label(id), axis);
    }
    assert_eq!(control(&ui, "presets.palette", AccessibleRole::RadioGroup).accessible_value().as_deref(), Some("Native"));
    assert_eq!(tile(&ui, "Palette", "Native").accessible_checked(), Some(true));
    assert_eq!(tile(&ui, "Palette", "Nord").accessible_checked(), Some(false));
    assert_eq!(tile(&ui, "Density", "Normal").accessible_checked(), Some(true));
    for name in ["Native", "Nord", "Gruvbox", "Catppuccin Mocha", "Tokyo Night", "Solarized Light"] {
        tile(&ui, "Palette", name);
    }
    for name in ["No motion", "Normal", "Fast", "Springy", "macOS"] {
        tile(&ui, "Motion", name);
    }
}

#[test]
fn clicking_a_tile_says_apply_preset_and_the_next_snapshot_lights_it() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    tile(&ui, "Palette", "Nord").invoke_accessible_default_action();
    tile(&ui, "Density", "Compact").invoke_accessible_default_action();
    tile(&ui, "Motion", "Springy").invoke_accessible_default_action();
    assert_eq!(
        *said.borrow(),
        vec![
            Intent::ApplyPreset(PresetAxis::Palette, 1),
            Intent::ApplyPreset(PresetAxis::Density, 0),
            Intent::ApplyPreset(PresetAxis::Motion, 3),
        ]
    );
    pump.answer(&ui, &said);
    assert_eq!(tile(&ui, "Palette", "Nord").accessible_checked(), Some(true));
    assert_eq!(tile(&ui, "Palette", "Native").accessible_checked(), Some(false));
    assert_eq!(control(&ui, "layout.gap", AccessibleRole::Slider).accessible_value().as_deref(), Some("4"), "the axis keys moved");
    assert_eq!(ui.get_motion_demo_plays(), 1, "a motion press plays the demo");
}

#[test]
fn an_axis_matching_no_preset_reads_custom() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config { gap: 7.0, ..Config::default() }).snapshot());
    assert_eq!(control(&ui, "presets.density", AccessibleRole::RadioGroup).accessible_value().as_deref(), Some("Custom"));
    assert!(shows_text(&ui, "Custom"));
}

#[test]
fn revert_is_enabled_only_when_the_snapshot_offers_it_and_then_says_revert_preset() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let revert = || labelled(&ui, "Revert Palette", AccessibleRole::Button);
    assert_eq!(revert().accessible_enabled(), Some(false));
    revert().invoke_accessible_default_action();
    assert!(said.borrow().is_empty(), "a disabled Revert says nothing");

    tile(&ui, "Palette", "Nord").invoke_accessible_default_action();
    pump.answer(&ui, &said);
    assert_eq!(revert().accessible_enabled(), Some(true));
    assert_eq!(labelled(&ui, "Revert Density", AccessibleRole::Button).accessible_enabled(), Some(false));

    revert().invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::RevertPreset(PresetAxis::Palette)]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.palette, Config::default().palette);
    assert_eq!(revert().accessible_enabled(), Some(false), "one level: spent");
}

#[test]
fn from_wallpaper_sits_on_the_palette_row_alone_and_says_from_wallpaper() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    let found = find(&ui, "From wallpaper");
    assert_eq!(found.len(), 1, "one button, on the Palette row only");
    found[0].invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::FromWallpaper]);
}

#[test]
fn hovering_a_tile_says_preview_preset_once_and_leaving_says_none() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());

    hover(&ui, &tile(&ui, "Palette", "Nord"));
    assert_eq!(*said.borrow(), vec![Intent::PreviewPreset(Some((PresetAxis::Palette, 1)))]);
    said.borrow_mut().clear();

    hover(&ui, &tile(&ui, "Palette", "Gruvbox"));
    assert_eq!(
        said.borrow().last(),
        Some(&Intent::PreviewPreset(Some((PresetAxis::Palette, 2)))),
        "tile to tile ends on the new tile, whichever of leave and enter Slint reports first"
    );
    said.borrow_mut().clear();

    point(&ui, 1.0, 1.0);
    assert_eq!(*said.borrow(), vec![Intent::PreviewPreset(None)]);
}

#[test]
fn a_hovered_palette_recolours_the_window_and_leaving_restores_it() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());
    let native = ui.global::<Theme>().get_background();

    hover(&ui, &tile(&ui, "Palette", "Nord"));
    pump.answer(&ui, &said);
    assert_eq!(ui.global::<Theme>().get_background(), slint::Color::from_rgb_u8(0x2E, 0x34, 0x40));
    assert_eq!(pump.snapshot().dirty, 0, "a preview is not an edit");

    point(&ui, 1.0, 1.0);
    pump.answer(&ui, &said);
    assert_eq!(ui.global::<Theme>().get_background(), native);
}

/// Story 31, as the retired window had it: the demo plays on a press, not on hover - and it
/// plays the model's spring, frame by frame: Springy overshoots the slot, then settles on it.
#[test]
fn the_motion_demo_plays_on_a_press_only_and_travels_on_the_models_spring() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    hover(&ui, &tile(&ui, "Motion", "Springy"));
    assert_eq!(ui.get_motion_demo_plays(), 0, "a hover previews, it does not play");
    assert_eq!(said.borrow().last(), Some(&Intent::PreviewPreset(Some((PresetAxis::Motion, 3)))));

    let path: Vec<f32> = ui.get_motion_presets().row_data(3).unwrap().path.iter().collect();
    assert_eq!(path, niriwin::model::settings::motion_demo(3), "the tile carries the model's path");

    tile(&ui, "Motion", "Springy").invoke_accessible_default_action();
    assert_eq!(ui.get_motion_demo_plays(), 1);
    let mut seen = vec![ui.get_motion_demo_offset()];
    for _ in 0..path.len() + 10 {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(16));
        slint::platform::update_timers_and_animations();
        seen.push(ui.get_motion_demo_offset());
    }
    assert_eq!(seen[0], path[0], "the first frame at once");
    assert!(seen.iter().any(|x| *x > 1.0), "it overshoots, as the spring does: {seen:?}");
    assert_eq!(*seen.last().unwrap(), 1.0, "and comes to rest on the new slot");
}

/// Its timer runs only while Motion is shown, like the shelf's and the shell's sketches.
#[test]
fn the_motion_demo_stops_when_motion_is_not_shown() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    let tick = || {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(16));
        slint::platform::update_timers_and_animations();
    };
    tile(&ui, "Motion", "Springy").invoke_accessible_default_action();
    tick();
    ui.set_tab(0);
    tick();
    let rest = ui.get_motion_demo_offset();
    for _ in 0..20 {
        tick();
    }
    assert_eq!(ui.get_motion_demo_offset(), rest, "a hidden demo does not move");
}

/// The preview leads its section, above the cards (the section map).
#[test]
fn the_previews_lead_their_sections() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    for (section, preview, card) in [(3, "Motion demo", "Motion"), (4, "Overview zoom preview", "Overview zoom")] {
        ui.set_tab(section);
        let y = |label: &str, role| labelled(&ui, label, role).absolute_position().y;
        assert!(y(preview, AccessibleRole::Text) < y(card, AccessibleRole::Groupbox), "{preview} above {card}");
    }
}

/// Releasing a movement's speed slider plays the demo with that movement's speed and bounce;
/// the demo says which in its accessible value.
#[test]
fn releasing_a_strip_speed_slider_plays_the_demo_with_that_speed() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    let demo = || labelled(&ui, "Motion demo", AccessibleRole::Text);
    assert_eq!(ui.get_motion_demo_plays(), 0);

    control(&ui, "animations.strip.speed", AccessibleRole::Slider).set_accessible_value("2");
    assert_eq!(ui.get_motion_demo_plays(), 1);
    let bounce = Config::default().animations.strip.bounce;
    assert_eq!(demo().accessible_value().as_deref(), Some(format!("speed 2, bounce {bounce}").as_str()));
}

/// With the system in reduced motion (and "Respect the system animation setting" on) the
/// snapshot says so, and no preview in the window moves.
#[test]
fn reduced_motion_keeps_the_demo_still() {
    let (ui, _) = window();
    let snap = Snapshot { reduced_motion: true, ..Pump::new(Config::default()).snapshot() };
    show(&ui, &snap);

    control(&ui, "animations.strip.speed", AccessibleRole::Slider).set_accessible_value("2");
    tile(&ui, "Motion", "Springy").invoke_accessible_default_action();
    assert_eq!(ui.get_motion_demo_plays(), 0);
    assert_eq!(ui.get_motion_demo_offset(), 0.0);
}

// ------------------------------------------------- named records (ticket 06)

fn ws(name: &str, output: Option<&str>, slot: Option<usize>) -> NamedWorkspace {
    NamedWorkspace { name: name.into(), output: output.map(str::to_string), slot }
}

fn col(name: &str, tabbed: bool) -> NamedColumn {
    NamedColumn { name: name.into(), tabbed }
}

fn two_monitors(cfg: Config) -> Pump {
    let mut pump = Pump::new(cfg);
    pump.outputs = vec![
        Output { name: r"\\.\DISPLAY1".into(), id: MonitorId(1), primary: true, key: None, label: None },
        Output { name: r"\\.\DISPLAY2".into(), id: MonitorId(2), primary: false, key: None, label: None },
    ];
    pump
}

fn workspaces(list: Vec<NamedWorkspace>) -> Intent {
    edit("workspace", Value::Workspaces(list))
}

fn columns(list: Vec<NamedColumn>) -> Intent {
    edit("column", Value::Columns(list))
}

#[test]
fn the_two_record_lists_wear_their_table_labels_and_notes() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    for id in ["workspace", "column"] {
        let list = control(&ui, id, AccessibleRole::List);
        assert_eq!(list.accessible_description().as_deref(), Some(note(id)), "{id}: the note");
    }
}

#[test]
fn a_workspace_record_is_added_renamed_moved_and_removed_each_by_one_edit() {
    let (ui, said) = window();
    let mut pump = two_monitors(Config { workspaces: vec![ws("web", None, Some(0))], ..Config::default() });
    show(&ui, &pump.snapshot());

    labelled(&ui, "Add a workspace", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![workspaces(vec![ws("web", None, Some(0)), ws("Workspace 1", None, Some(1))])]);
    assert_eq!(pump.answer(&ui, &said), vec![true]);

    let name = labelled(&ui, "Workspace 2 name", AccessibleRole::TextInput);
    assert_eq!(name.accessible_value().as_deref(), Some("Workspace 1"));
    name.set_accessible_value("Почта, чат");
    assert_eq!(*said.borrow(), vec![workspaces(vec![ws("web", None, Some(0)), ws("Почта, чат", None, Some(1))])]);
    pump.answer(&ui, &said);
    assert_eq!(name.accessible_value().as_deref(), Some("Почта, чат"), "a Cyrillic name with a comma comes back whole");

    let slot = labelled(&ui, "Workspace 2 slot", AccessibleRole::Combobox);
    assert_eq!(slot.accessible_value().as_deref(), Some("2 \u{00B7} Почта, чат"));
    slot.set_accessible_value("5");
    assert_eq!(*said.borrow(), vec![workspaces(vec![ws("web", None, Some(0)), ws("Почта, чат", None, Some(4))])]);
    pump.answer(&ui, &said);

    let monitor = labelled(&ui, "Workspace 2 monitor", AccessibleRole::Combobox);
    assert_eq!(monitor.accessible_value().as_deref(), Some("Primary monitor"));
    monitor.set_accessible_value(r"\\.\DISPLAY2");
    assert_eq!(
        *said.borrow(),
        vec![workspaces(vec![ws("web", None, Some(0)), ws("Почта, чат", Some(r"\\.\DISPLAY2"), Some(4))])]
    );
    pump.answer(&ui, &said);
    assert_eq!(monitor.accessible_value().as_deref(), Some(r"\\.\DISPLAY2"));

    labelled(&ui, "Remove Workspace 1", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![workspaces(vec![ws("Почта, чат", Some(r"\\.\DISPLAY2"), Some(4))])]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.workspaces.len(), 1);
    assert_eq!(pump.snapshot().dirty, 1, "one key, touched");
}

#[test]
fn an_empty_name_is_refused_and_the_field_shows_the_old_one() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config { workspaces: vec![ws("web", None, Some(0))], ..Config::default() });
    show(&ui, &pump.snapshot());

    let name = labelled(&ui, "Workspace 1 name", AccessibleRole::TextInput);
    name.set_accessible_value("   ");
    assert!(said.borrow().is_empty(), "a record cannot lose its name");
    pump.answer(&ui, &said);
    assert_eq!(name.accessible_value().as_deref(), Some("web"));
}

#[test]
fn a_column_record_is_added_renamed_tabbed_and_removed_each_by_one_edit() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config { columns: vec![col("work", false)], ..Config::default() });
    show(&ui, &pump.snapshot());

    labelled(&ui, "Add a column", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![columns(vec![col("work", false), col("Column 1", false)])]);
    pump.answer(&ui, &said);

    labelled(&ui, "Column 2 name", AccessibleRole::TextInput).set_accessible_value("заметки");
    assert_eq!(*said.borrow(), vec![columns(vec![col("work", false), col("заметки", false)])]);
    pump.answer(&ui, &said);

    let tabbed = labelled(&ui, "Column 2 tabbed", AccessibleRole::Switch);
    assert_eq!(tabbed.accessible_checked(), Some(false));
    tabbed.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![columns(vec![col("work", false), col("заметки", true)])]);
    pump.answer(&ui, &said);
    assert_eq!(tabbed.accessible_checked(), Some(true));

    labelled(&ui, "Remove Column 1", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![columns(vec![col("заметки", true)])]);
    pump.answer(&ui, &said);
    assert_eq!(pump.live.columns, vec![col("заметки", true)]);
}

#[test]
fn a_monitor_not_connected_is_shown_marked_and_survives_an_edit_of_its_record() {
    let (ui, said) = window();
    let mut pump = two_monitors(Config { workspaces: vec![ws("away", Some(r"\\.\DISPLAY9"), Some(3))], ..Config::default() });
    show(&ui, &pump.snapshot());

    let monitor = labelled(&ui, "Workspace 1 monitor", AccessibleRole::Combobox);
    assert_eq!(monitor.accessible_value().as_deref(), Some(r"\\.\DISPLAY9 (unfamiliar)"));

    labelled(&ui, "Workspace 1 name", AccessibleRole::TextInput).set_accessible_value("далеко");
    assert_eq!(*said.borrow(), vec![workspaces(vec![ws("далеко", Some(r"\\.\DISPLAY9"), Some(3))])]);
    pump.answer(&ui, &said);
    assert_eq!(monitor.accessible_value().as_deref(), Some(r"\\.\DISPLAY9 (unfamiliar)"), "kept, not replaced");
}

/// The monitor list offers the monitors connected now with the primary marked; a screen
/// reader naming the bare device still finds it, and the file gets the bare name.
#[test]
fn the_workspace_monitor_list_marks_the_primary_and_stores_its_bare_name() {
    let (ui, said) = window();
    let mut pump = two_monitors(Config { workspaces: vec![ws("web", None, Some(0))], ..Config::default() });
    show(&ui, &pump.snapshot());
    let offers: Vec<String> = ui.get_workspaces().row_data(0).unwrap().outputs.iter().map(|s| s.to_string()).collect();
    assert_eq!(offers, vec!["Primary monitor", r"\\.\DISPLAY1 (primary)", r"\\.\DISPLAY2"]);

    let monitor = labelled(&ui, "Workspace 1 monitor", AccessibleRole::Combobox);
    monitor.set_accessible_value(r"\\.\DISPLAY1");
    assert_eq!(*said.borrow(), vec![workspaces(vec![ws("web", Some(r"\\.\DISPLAY1"), Some(0))])]);
    pump.answer(&ui, &said);
    assert_eq!(monitor.accessible_value().as_deref(), Some(r"\\.\DISPLAY1 (primary)"));
}

// ------------------------------------------------------------ theme and tabs

#[test]
fn a_palette_edit_recolours_the_window_on_the_next_snapshot() {
    let (ui, _) = window();
    let mut cfg = Config::default();
    show(&ui, &Pump::new(cfg.clone()).snapshot());
    cfg.palette.accent = 0x3080f0;
    cfg.palette.background = 0x202020;
    show(&ui, &Pump::new(cfg).snapshot());

    let theme = ui.global::<Theme>();
    assert_eq!(theme.get_accent(), slint::Color::from_rgb_u8(0x30, 0x80, 0xf0));
    assert_eq!(theme.get_background(), slint::Color::from_rgb_u8(0x20, 0x20, 0x20));
}

/// The side menu's sections, by the section number the map gives them.
const MENU: [(&str, i32); 11] = [
    ("Appearance", 0),
    ("Layout", 1),
    ("Workspaces", 2),
    ("Motion", 3),
    ("Overview", 4),
    ("Rules", 5),
    ("Shell", 6),
    ("Shelf", 7),
    ("Input", 8),
    ("Bindings", 9),
    ("Program", 10),
];

#[test]
fn the_side_menu_holds_the_sections_in_their_order_and_switches_between_them() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());

    let tab = |name: &str| labelled(&ui, name, AccessibleRole::Tab);
    for (name, section) in MENU {
        tab(name).invoke_accessible_default_action();
        assert_eq!(ui.get_tab(), section, "{name}");
        assert_eq!(tab(name).accessible_item_selected(), Some(true));
        // Its page is the one showing, a tab panel of the same name.
        assert!(!ElementHandle::find_by_accessible_label(&ui, name)
            .filter(|e| e.accessible_role() == Some(AccessibleRole::TabPanel))
            .collect::<Vec<_>>()
            .is_empty(), "{name} has a tab panel on show");
    }
    assert_eq!(tab("Appearance").accessible_item_selected(), Some(false));

    tab("Rules").invoke_accessible_default_action();
    // The Rules tab is built (`configurator-port/10`): its own acts are there.
    assert!(ElementHandle::find_by_accessible_label(&ui, "Add a rule").next().is_some());
    assert!(said.borrow().is_empty(), "switching sections is not an edit");
}

#[test]
fn group_headings_are_in_the_menu_but_are_not_tabs() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    for heading in ["Windows", "System"] {
        let found: Vec<_> = ElementHandle::find_by_accessible_label(&ui, heading).collect();
        assert!(!found.is_empty(), "{heading} is drawn");
        assert!(found.iter().all(|e| e.accessible_role() != Some(AccessibleRole::Tab)), "{heading} is not a tab");
    }
}

#[test]
fn the_side_menu_fits_a_minimum_size_window_and_the_canvas_is_to_its_right() {
    let (ui, _) = window_sized(720.0, 520.0);
    show(&ui, &Pump::new(Config::default()).snapshot());
    // The last item in the menu sits above the bottom strip (65 px), with no scrolling.
    let last = labelled(&ui, "Program", AccessibleRole::Tab);
    let bottom = last.absolute_position().y + last.size().height;
    assert!(bottom <= 520.0 - 65.0, "the last item ends at {bottom} px");
    let menu_right = last.absolute_position().x + last.size().width;
    assert!(menu_right <= 201.0, "the menu is about 200 px wide, not {menu_right}");

    ui.set_tab(1);
    let canvas = labelled(&ui, "Layout", AccessibleRole::TabPanel);
    assert!(canvas.absolute_position().x >= menu_right, "the canvas starts at {}", canvas.absolute_position().x);
}

#[test]
fn the_section_chosen_is_the_one_the_window_reopens_on() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    labelled(&ui, "Shelf", AccessibleRole::Tab).invoke_accessible_default_action();
    // Close only hides, and a fresh snapshot is what a reopen shows.
    show(&ui, &Pump::new(Config::default()).snapshot());
    assert_eq!(ui.get_tab(), 7);
    assert_eq!(labelled(&ui, "Shelf", AccessibleRole::Tab).accessible_item_selected(), Some(true));
}

#[test]
fn each_settings_card_is_on_its_section() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    // A card shows its title as text; one control of each stands in for the card.
    for (tab, controls) in [
        (0, &["Palette", "Background", "Focus ring thickness", "Floating focus ring", "Tab strip height", "Window corners"][..]),
        (1, &["Density", "Gap between columns", "Default window width", "Floating window width"]),
        (2, &["Stay on an emptied workspace", "Named workspaces", "Named columns"]),
        (3, &["Motion", "Along the strip: animate", "Between workspaces: animate", "Animate", "Animation speed", "Animation bounce", "Respect the system animation setting", "Animation scale"]),
        (4, &["Overview zoom", "Hot corner: top left", "Left-drag on empty space", "Shift and wheel", "Holding a load over a tile"]),
        (8, &["Mouse modifier", "Native frame resize", "KeyTip letters", "Show the chord sheet", "Masking key", "Keyboard", "Guess a carried load", "Hold time"]),
        (7, &["Shelf", "Shelf button", "Open on hold", "Clipboard history", "History size"]),
        (10, &["Start with Windows", "Open log"]),
    ] {
        ui.set_tab(tab);
        for name in controls {
            assert!(ElementHandle::find_by_accessible_label(&ui, name).next().is_some(), "{name} on section {tab}");
        }
    }
}

/// Every regrouped key's control is on the section the map names, and on no other.
#[test]
fn each_regrouped_key_is_found_on_its_section_and_nowhere_else() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    let controls = [
        AccessibleRole::Slider,
        AccessibleRole::Switch,
        AccessibleRole::Checkbox,
        AccessibleRole::Combobox,
        AccessibleRole::RadioGroup,
        AccessibleRole::TextInput,
        AccessibleRole::List,
    ];
    let sections: [(i32, &[&str]); 6] = [
        (0, &[
            "presets.palette", "appearance.background", "appearance.follow-wallpaper", "appearance.ring",
            "appearance.floating-ring", "appearance.sticky-ring", "window.inactive-opacity", "appearance.tab-strip", "window.corners",
        ]),
        (1, &[
            "presets.density", "layout.gap", "layout.center-focused-column", "window.default-width",
            "window.full-width-when-alone", "layout.floating-width",
        ]),
        (2, &["layout.stay-on-empty-workspace", "layout.open-on-pointer-monitor"]),
        (3, &[
            "presets.motion", "animations.strip.speed", "animations.workspace.enabled", "animations.overview.bounce",
            "animations.respect-system-animation-setting", "animations.scale",
        ]),
        (4, &[
            "layout.overview-zoom", "hot-corners.top-left", "hot-corners.bottom-right", "hot-corner-effects.ripple",
            "layout.overview-left-drag", "layout.overview-shift-wheel", "layout.overview-load-hold",
        ]),
        (8, &[
            "mouse.mod", "mouse.px-per-unit", "experimental.native-resize", "keyboard.keytip-alphabet",
            "keyboard.chord-sheet", "content-drag.keyboard", "content-drag.guess", "content-drag.hold-ms",
        ]),
    ];
    for (section, ids) in sections {
        for id in ids {
            let name = label(id);
            let on: Vec<i32> = (0..TABS)
                .filter(|t| {
                    ui.set_tab(*t);
                    ElementHandle::find_by_accessible_label(&ui, name)
                        .any(|e| e.accessible_role().is_some_and(|r| controls.contains(&r)))
                })
                .collect();
            assert_eq!(on, vec![section], "{id} ({name})");
        }
    }
}

#[test]
fn the_overview_tab_has_no_open_by_a_carried_load_row() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    ui.set_tab(4);
    assert!(ElementHandle::find_by_accessible_label(&ui, "Open by a carried load").next().is_none());
}

#[test]
fn the_overview_section_keeps_the_movement_and_no_advanced_fold_is_left() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    ui.set_tab(4);
    for name in ["Animate", "Animation speed", "Animation bounce"] {
        assert!(ElementHandle::find_by_accessible_label(&ui, name).next().is_none(), "{name} moved to Motion");
    }
    ui.set_tab(8);
    assert!(ElementHandle::find_by_accessible_label(&ui, "Advanced").next().is_none(), "no Advanced fold");
}

#[test]
fn the_input_section_has_no_zoomed_view_or_arrows() {
    let (ui, _) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    ui.set_tab(8);
    for name in ["Zoomed view", "Arrows", "Zoomed view scale"] {
        assert!(ElementHandle::find_by_accessible_label(&ui, name).next().is_none(), "{name} is gone");
    }
}

/// The one animation scale is never greyed, never "needs the Frame shell".
#[test]
fn the_animation_scale_is_live() {
    let (ui, said) = window();
    let pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());
    ui.set_tab(3);
    let scale = control(&ui, "animations.scale", AccessibleRole::Slider);
    assert_eq!(scale.accessible_enabled(), Some(true));
    assert_eq!(scale.accessible_description().as_deref(), Some(note("animations.scale")));
    said.borrow_mut().clear();
    control(&ui, "animations.scale", AccessibleRole::Slider).set_accessible_value("2");
    assert_eq!(*said.borrow(), vec![edit("animations.scale", text("2"))]);
}

#[test]
fn the_settings_page_scrolls_by_keyboard_to_a_card_below_the_fold() {
    let (ui, _) = window_sized(1000.0, 520.0);
    show(&ui, &Pump::new(Config::default()).snapshot());
    ui.show().expect("shown on the testing backend");
    // Appearance is the longest page.
    ui.set_tab(0);

    let last = || {
        ElementHandle::find_by_accessible_label(&ui, label("window.corners"))
            .filter(|e| e.accessible_role() == Some(AccessibleRole::Combobox))
            .count()
    };
    assert_eq!(last(), 0, "the last card starts below the fold of a minimum-size window");

    ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::End.into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: Key::End.into() });
    assert!(last() > 0, "End brings the last card into view");

    ui.window().dispatch_event(WindowEvent::KeyPressed { text: Key::Home.into() });
    ui.window().dispatch_event(WindowEvent::KeyReleased { text: Key::Home.into() });
    assert_eq!(last(), 0, "Home goes back to the top");
}

// ------------------------------------------------ Appearance and Top bar (ticket 07)

const ROLES: [&str; 7] = [
    "appearance.background",
    "appearance.foreground",
    "appearance.accent",
    "appearance.muted",
    "appearance.alarm",
    "appearance.floating-ring",
    "appearance.sticky-ring",
];

fn hex(c: u32) -> String {
    format!("#{c:06X}")
}

#[test]
fn every_colour_role_is_a_swatch_group_with_the_table_words_showing_the_live_colour() {
    let (ui, _) = window();
    let pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());
    for id in ROLES {
        let group = control(&ui, id, AccessibleRole::RadioGroup);
        assert_eq!(group.accessible_description().as_deref(), Some(note(id)), "{id}: the note");
        let live = match niriwin::model::settings::value_of(&pump.live, id) {
            Some(niriwin::model::settings::Val::Rgb(c)) => c,
            other => panic!("{id}: {other:?}"),
        };
        assert_eq!(group.accessible_value(), Some(hex(live).into()), "{id}: the live colour");
        for c in niriwin::model::settings::role_swatches(id) {
            labelled(&ui, &format!("{}: {}", label(id), hex(c)), AccessibleRole::RadioButton);
        }
        labelled(&ui, &format!("{}: More…", label(id)), AccessibleRole::Button);
    }
}

#[test]
fn a_swatch_says_one_edit_and_the_next_snapshot_lights_it() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let nord = niriwin::model::settings::palette_presets()[1].palette.accent;
    let swatch = labelled(&ui, &format!("Accent: {}", hex(nord)), AccessibleRole::RadioButton);
    assert_eq!(swatch.accessible_checked(), Some(false));
    swatch.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("appearance.accent", text(&hex(nord)))]);

    assert_eq!(pump.answer(&ui, &said), vec![true]);
    assert_eq!(swatch.accessible_checked(), Some(true));
    assert_eq!(ui.global::<Theme>().get_accent(), slint::Color::from_argb_encoded(0xFF00_0000 | nord), "live");
}

#[test]
fn more_says_pick_colour_for_its_own_role() {
    let (ui, said) = window();
    show(&ui, &Pump::new(Config::default()).snapshot());
    labelled(&ui, "Floating focus ring: More…", AccessibleRole::Button).invoke_accessible_default_action();
    labelled(&ui, "Background: More…", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(
        *said.borrow(),
        vec![Intent::PickColour("appearance.floating-ring"), Intent::PickColour("appearance.background")]
    );
}

#[test]
fn the_accent_alone_offers_the_windows_accent_when_the_snapshot_carries_it() {
    let (ui, said) = window();
    let pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());
    assert!(!shows_text(&ui, "Accent: System"), "none known, none shown");

    show(&ui, &Snapshot { system_accent: Some(0x0063B1), ..pump.snapshot() });
    labelled(&ui, "Accent: System", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("appearance.accent", text("#0063B1"))]);
    assert!(!shows_text(&ui, "Background: System"));
}

#[test]
fn the_contrast_note_shows_exactly_when_the_snapshot_carries_one() {
    let (ui, _) = window();
    let mut cfg = Config::default();
    cfg.palette.foreground = 0xFFFFFF;
    cfg.palette.background = 0x000000;
    cfg.palette.accent = 0x000000;
    show(&ui, &Pump::new(cfg.clone()).snapshot());
    assert!(!shows_text(&ui, "Contrast"), "white on black: quiet");

    cfg.palette.background = 0xF0F0F0;
    let snap = Pump::new(cfg).snapshot();
    assert_eq!(snap.contrast.len(), 1);
    show(&ui, &snap);
    assert!(shows_text(&ui, &snap.contrast[0]));
}

#[test]
fn ring_tab_strip_and_the_top_bar_rows_wear_the_table_words_and_say_their_edits() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    for (id, role) in [
        ("appearance.ring", AccessibleRole::Slider),
        ("appearance.tab-strip", AccessibleRole::Slider),
    ] {
        assert_eq!(control(&ui, id, role).accessible_description().as_deref(), Some(note(id)), "{id}");
    }
    let ring = control(&ui, "appearance.ring", AccessibleRole::Slider);
    assert_eq!((ring.accessible_value_minimum(), ring.accessible_value_maximum()), (Some(0.0), Some(16.0)));
    let strip = control(&ui, "appearance.tab-strip", AccessibleRole::Slider);
    assert_eq!(strip.accessible_value_maximum(), Some(48.0));

    ring.set_accessible_value("5");
    strip.set_accessible_value("30");
    assert_eq!(
        *said.borrow(),
        vec![
            edit("appearance.ring", text("5")),
            edit("appearance.tab-strip", text("30")),
        ]
    );
    assert_eq!(pump.answer(&ui, &said), vec![true; 2]);

    // A value the window did not move itself still reaches the slider it was dragged on.
    said.borrow_mut().push(edit("appearance.ring", text("3")));
    pump.answer(&ui, &said);
    assert_eq!(ring.accessible_value().as_deref(), Some("3"));
}

#[test]
fn the_window_opacity_card_slides_both_keys_live_over_20_to_100() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());
    let active = control(&ui, "window.active-opacity", AccessibleRole::Slider);
    let other = control(&ui, "window.inactive-opacity", AccessibleRole::Slider);
    assert_eq!((active.accessible_value_minimum(), active.accessible_value_maximum()), (Some(20.0), Some(100.0)));
    assert_eq!(other.accessible_value().as_deref(), Some("100"));
    other.set_accessible_value("70");
    assert_eq!(*said.borrow(), vec![edit("window.inactive-opacity", text("70"))]);
    assert_eq!(pump.answer(&ui, &said), vec![true]);
    assert_eq!(other.accessible_value().as_deref(), Some("70"));
    assert_eq!(active.accessible_value().as_deref(), Some("100"));
}

#[test]
fn the_overview_zoom_range_sits_below_any_monitors_lowest_zoom() {
    // The lowest zoom is per monitor and the model clamps up to it; the range reaches below all.
    assert_eq!(niriwin::model::settings::slider_bounds("layout.overview-zoom"), (1.0, 75.0));
}

#[test]
fn content_drag_rows_say_their_edits_and_the_shelf_switch_waits_for_a_shelf_widget() {
    use niriwin::model::bar_widgets::Kind;
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let hold = control(&ui, "content-drag.hold-ms", AccessibleRole::Slider);
    assert_eq!((hold.accessible_value_minimum(), hold.accessible_value_maximum()), (Some(150.0), Some(2000.0)));
    assert_eq!(hold.accessible_value().as_deref(), Some("400"));
    hold.set_accessible_value("500");
    assert_eq!(*said.borrow(), vec![edit("content-drag.hold-ms", text("500"))]);
    pump.answer(&ui, &said);

    // The tab row also has a "Shelf": look on the Shelf tab for its switch.
    ui.set_tab(7);
    let shelf = || control(&ui, "content-drag.shelf", AccessibleRole::Switch);
    assert_eq!(shelf().accessible_enabled(), Some(true));
    assert_eq!(shelf().accessible_description().as_deref(), Some(note("content-drag.shelf")));

    // No enabled Shelf widget: greyed, the note names Shelf, "add Shelf" puts one back.
    let mut cfg = Config::default();
    cfg.bar_widgets = Some(vec![]);
    let mut pump = Pump::new(cfg);
    show(&ui, &pump.snapshot());
    assert_eq!(shelf().accessible_enabled(), Some(false));
    assert!(shelf().accessible_description().unwrap_or_default().contains("Shelf"));
    said.borrow_mut().clear();
    ElementHandle::find_by_accessible_label(&ui, "add Shelf").find(|e| e.accessible_role() == Some(AccessibleRole::Button)).expect("an add Shelf button").invoke_accessible_default_action();
    let added = said.borrow().iter().any(|i| matches!(i, Intent::Edit("shell.widgets", Value::Widget(niriwin::model::shell_config::WidgetEdit::Insert { kind: Kind::Shelf, .. }))));
    assert!(added, "{:?}", said.borrow());
    pump.answer(&ui, &said);
    assert_eq!(shelf().accessible_enabled(), Some(true));

    for id in ["content-drag.keyboard", "content-drag.guess"] {
        assert_eq!(control(&ui, id, AccessibleRole::Switch).accessible_enabled(), Some(true), "{id} needs no widget");
    }

    // A Shelf on an edge that is off is not placed: the switch stays greyed.
    let off = Config::parse("[bar]
widgets = []
[shell.bottom]
state = \"off\"
widgets = [ { kind = \"shelf\" } ]
");
    show(&ui, &Pump::new(off).snapshot());
    assert_eq!(shelf().accessible_enabled(), Some(false));
}

// ------------------------------------------- Motion, Program, the masking key (ticket 08)

#[test]
fn each_movement_row_says_its_own_animations_edit() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    for m in ["strip", "workspace", "overview"] {
        let key = |k: &str| -> &'static str {
            entries().iter().find(|e| e.id == format!("animations.{m}.{k}")).unwrap().id
        };
        let on = control(&ui, key("enabled"), AccessibleRole::Switch);
        let was = on.accessible_checked().unwrap();
        on.invoke_accessible_default_action();
        let speed = control(&ui, key("speed"), AccessibleRole::Slider);
        assert_eq!((speed.accessible_value_minimum(), speed.accessible_value_maximum()), (Some(0.25), Some(4.0)));
        speed.set_accessible_value("2.5");
        let bounce = control(&ui, key("bounce"), AccessibleRole::Slider);
        assert_eq!((bounce.accessible_value_minimum(), bounce.accessible_value_maximum()), (Some(0.0), Some(1.0)));
        bounce.set_accessible_value("0.4");
        assert_eq!(
            *said.borrow(),
            vec![
                edit(key("enabled"), Value::Flag(!was)),
                edit(key("speed"), text("2.5")),
                edit(key("bounce"), text("0.4")),
            ],
            "{m}"
        );
        assert_eq!(pump.answer(&ui, &said), vec![true; 3], "{m}: the model takes all three");
        assert_eq!(speed.accessible_value().as_deref(), Some("2.5"));
    }
    let respect = control(&ui, "animations.respect-system-animation-setting", AccessibleRole::Switch);
    let was = respect.accessible_checked().unwrap();
    respect.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("animations.respect-system-animation-setting", Value::Flag(!was))]);
}

#[test]
fn the_program_card_shows_the_shells_facts_and_its_buttons_say_their_intents() {
    let (ui, said) = window();
    let pump = Pump::new(Config::default());
    show(&ui, &Snapshot { autostart: true, icon_font: "Segoe Fluent Icons".into(), ..pump.snapshot() });

    let autostart = control(&ui, "autostart", AccessibleRole::Switch);
    assert_eq!(autostart.accessible_checked(), Some(true));
    assert_eq!(autostart.accessible_description().as_deref(), Some(note("autostart")));
    autostart.invoke_accessible_default_action();
    control(&ui, "general.open-log", AccessibleRole::Button).invoke_accessible_default_action();
    control(&ui, "general.dump-refusals", AccessibleRole::Button).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::SetAutostart(false), Intent::OpenLog, Intent::DumpRefusals]);
    assert!(shows_text(&ui, "Icon glyphs: Segoe Fluent Icons"));
    assert!(shows_text(&ui, "#MadeWithSlint"), "the licence's credit is on the card");
}

#[test]
fn the_masking_key_button_says_start_mask_capture_and_waits_while_armed() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    let mask = control(&ui, "keyboard.mask-vk", AccessibleRole::Button);
    assert_eq!(mask.accessible_description().as_deref(), Some(note("keyboard.mask-vk")));
    let before = format!("0x{:02X}", Config::default().mask_vk);
    assert_eq!(mask.accessible_value().as_deref(), Some(before.as_str()));
    mask.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartMaskCapture]);

    pump.answer(&ui, &said);
    assert_eq!(mask.accessible_value().as_deref(), Some("Press a key…"));
    assert_eq!(mask.accessible_enabled(), Some(false), "armed: one capture at a time");

    // The pump hands in the key the hook took.
    said.borrow_mut().push(Intent::MaskCaptured(0x91));
    assert_eq!(pump.answer(&ui, &said), vec![true]);
    assert_eq!(mask.accessible_value().as_deref(), Some("0x91"));
    assert!(shows_text(&ui, "1 unsaved edits"));
}
#[test]
fn the_shelf_tab_rows_are_all_editable_whatever_the_master_switch() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());
    // The tab row also has a "Shelf": look on the Shelf tab itself.
    ui.set_tab(7);

    for id in ["content-drag.shelf", "shelf.open-on-hold", "shelf.clipboard-history"] {
        let s = control(&ui, id, AccessibleRole::Switch);
        assert_eq!(s.accessible_enabled(), Some(true), "{id}");
        assert_eq!(s.accessible_description().as_deref(), Some(note(id)), "{id}");
    }
    for id in ["shelf.clipboard-size"] {
        assert_ne!(control(&ui, id, AccessibleRole::Slider).accessible_enabled(), Some(false), "{id}");
    }
    let button = control(&ui, "shelf.button", AccessibleRole::RadioGroup);
    assert_eq!(button.accessible_value().as_deref(), Some("right"));
    labelled(&ui, "centre", AccessibleRole::RadioButton).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit("shelf.button", Value::Chosen("centre"))]);
    said.borrow_mut().clear();

    control(&ui, "shelf.clipboard-size", AccessibleRole::Slider).set_accessible_value("70");
    assert_eq!(*said.borrow(), vec![edit("shelf.clipboard-size", text("70"))]);
    pump.answer(&ui, &said);
}

// ------------------------------------------------- hot-corner effects as tiles

const CORNER_EFFECTS: [&str; 6] = [
    "hot-corner-effects.ripple",
    "hot-corner-effects.glow",
    "hot-corner-effects.sweep",
    "hot-corner-effects.arc",
    "hot-corner-effects.sparks",
    "hot-corner-effects.wash",
];

/// The six effects are tiles, as the prototype drew them: a tick box each, any number
/// ticked, and a preview that plays on a press and comes to rest.
#[test]
fn the_corner_effects_are_tiles_with_a_tick_box_and_a_preview_that_plays() {
    let (ui, said) = window();
    let mut pump = Pump::new(Config::default());
    show(&ui, &pump.snapshot());

    for (i, id) in CORNER_EFFECTS.iter().enumerate() {
        let tick = control(&ui, id, AccessibleRole::Checkbox);
        assert_eq!(tick.accessible_checked(), Some(i == 0), "{id}: only the ripple ships ticked");
        assert!(find(&ui, label(id)).iter().all(|e| e.accessible_role() != Some(AccessibleRole::Switch)), "{id} is not a switch row");
    }
    let sparks = control(&ui, CORNER_EFFECTS[4], AccessibleRole::Checkbox);
    sparks.invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![edit(CORNER_EFFECTS[4], Value::Flag(true))]);
    pump.answer(&ui, &said);
    assert_eq!(sparks.accessible_checked(), Some(true));
    assert_eq!(control(&ui, CORNER_EFFECTS[0], AccessibleRole::Checkbox).accessible_checked(), Some(true), "several at once");

    let preview = labelled(&ui, &format!("Preview: {}", label(CORNER_EFFECTS[0])), AccessibleRole::Image);
    assert_eq!(preview.accessible_value().as_deref(), Some("still"));
    preview.mock_single_click(slint::platform::PointerEventButton::Left);
    assert!(said.borrow().is_empty(), "a preview says nothing to the model");
    assert_eq!(preview.accessible_value().as_deref(), Some("playing"));
    for _ in 0..90 {
        i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(16));
        slint::platform::update_timers_and_animations();
    }
    assert_eq!(preview.accessible_value().as_deref(), Some("still"), "it comes to rest");
}

/// Every control of every tab sits inside its page, at the narrowest window and a common one:
/// nothing runs off under the right edge.
#[test]
fn every_tab_fits_its_page_at_the_narrowest_window() {
    let (ui, _said) = window_sized(820.0, 6000.0);
    show(&ui, &snapshot(8.0, 0));
    for width in [820.0, 900.0] {
        ui.window().set_size(slint::LogicalSize::new(width, 6000.0));
        let mut over = Vec::new();
        for tab in 0..TABS {
            ui.set_tab(tab);
            let pages: Vec<_> = i_slint_backend_testing::ElementQuery::from_root(&ui)
                .match_descendants()
                .match_accessible_role(AccessibleRole::TabPanel)
                .find_all()
                .into_iter()
                .filter(|p| p.size().width > 0.0 && p.computed_opacity() > 0.0)
                .collect();
            for page in pages {
                let right = page.absolute_position().x + page.size().width + 1.0;
                for e in page.query_descendants().match_predicate(|e| e.accessible_role().is_some_and(|r| r != AccessibleRole::None)).find_all() {
                    let at = e.absolute_position().x + e.size().width;
                    if e.size().width > 0.0 && at > right {
                        let line = format!("{width} tab {tab}: {:?} {:?} ends at {at}, page at {right}", e.accessible_role(), e.accessible_label());
                        if over.contains(&line) {
                            continue;
                        }
                        over.push(format!("{width} tab {tab}: {:?} {:?} ends at {at}, page at {right}", e.accessible_role(), e.accessible_label()));
                    }
                }
            }
        }
        assert!(over.is_empty(), "{} controls overflow:\n{}", over.len(), over.join("\n"));
    }
}
