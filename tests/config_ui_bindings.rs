//! **The Bindings tab, headless** (`configurator-port/09`): the rail of every action and
//! its chord, the filter above it, Record, the typed chord and the conflict note - driven
//! through Slint's testing backend the way `config_ui.rs` drives the Settings tab. Rows and
//! controls are found by their accessible labels; what comes out is the intents [`wire`]
//! emitted, and where it matters they go through the real `Session` and back.

use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::{AccessibleRole, ElementHandle};
use niriwin::model::config::{parse_chord, Config};
use niriwin::model::configurator::{Intent, Session, Snapshot};
use niriwin::model::settings::{binding_lines, filtered_bindings, verb_of, Value, BINDINGS_CHORD};
use niriwin::shell::config_ui::{show, wire, ConfigWindow};
use slint::ComponentHandle;

/// A window tall enough that all of the rail's rows are in view: the element search skips
/// what a `Flickable` has scrolled away.
fn window() -> (ConfigWindow, Rc<RefCell<Vec<Intent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let ui = ConfigWindow::new().expect("the window builds");
    ui.window().set_size(slint::LogicalSize::new(900.0, 6000.0));
    let said = Rc::new(RefCell::new(Vec::new()));
    let sink = said.clone();
    wire(&ui, move |intent| sink.borrow_mut().push(intent));
    ui.set_tab(9);
    (ui, said)
}

/// The pump's half, in miniature: a session and its live config.
struct Pump {
    session: Session,
    live: Config,
}

impl Pump {
    fn new() -> Self {
        Pump { session: Session::new(&Config::default()), live: Config::default() }
    }
    fn snapshot(&self) -> Snapshot {
        self.session.snapshot(&self.live)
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
    ElementHandle::query_descendants(&labelled(ui, "Actions and their chords", AccessibleRole::List))
        .match_accessible_role(AccessibleRole::ListItem)
        .find_all()
}

fn row(ui: &ConfigWindow, action: &str) -> ElementHandle {
    labelled(ui, action, AccessibleRole::ListItem)
}

fn shows_text(ui: &ConfigWindow, text: &str) -> bool {
    ElementHandle::find_by_accessible_label(ui, text).next().is_some()
}

fn record(ui: &ConfigWindow) -> ElementHandle {
    labelled(ui, "Record the next chord", AccessibleRole::Button)
}

fn chord_field(ui: &ConfigWindow) -> ElementHandle {
    labelled(ui, "Chord", AccessibleRole::TextInput)
}

#[test]
fn the_rail_lists_every_action_with_its_chord_and_the_first_is_chosen() {
    let (ui, said) = window();
    show(&ui, &Pump::new().snapshot());

    let lines = binding_lines(&Config::default());
    let all = rows(&ui);
    assert_eq!(all.len(), lines.len());
    assert_eq!(all[0].accessible_label().as_deref(), Some(verb_of(&lines[0])));
    assert_eq!(all[0].accessible_item_selected(), Some(true));
    assert_eq!(row(&ui, "center-column").accessible_value().as_deref(), Some("Win+C"));
    assert_eq!(row(&ui, "toggle-full-width").accessible_value().as_deref(), Some("none"));
    assert_eq!(row(&ui, "keytip-click").accessible_value().as_deref(), Some("Win+H"));
    assert_eq!(row(&ui, "toggle-shelf-panel").accessible_value().as_deref(), Some("Win+V"));
    assert!(said.borrow().is_empty());
}

#[test]
fn filter_text_narrows_the_rail_and_says_nothing() {
    let (ui, said) = window();
    show(&ui, &Pump::new().snapshot());

    labelled(&ui, "Filter", AccessibleRole::TextInput).set_accessible_value("WORKSPACE");
    let lines = binding_lines(&Config::default());
    let kept = filtered_bindings(&lines, "WORKSPACE");
    let shown = rows(&ui);
    assert!(!kept.is_empty() && kept.len() < lines.len());
    assert_eq!(shown.len(), kept.len());
    for r in &shown {
        assert!(r.accessible_label().unwrap().contains("workspace"), "{:?}", r.accessible_label());
    }

    labelled(&ui, "Filter", AccessibleRole::TextInput).set_accessible_value("");
    assert_eq!(rows(&ui).len(), lines.len(), "an empty filter keeps every row");
    assert!(said.borrow().is_empty(), "the filter is a view, never an edit");
}

#[test]
fn choosing_a_row_shows_its_chord_and_record_says_start_chord_record() {
    let (ui, said) = window();
    let mut pump = Pump::new();
    show(&ui, &pump.snapshot());

    row(&ui, "center-column").invoke_accessible_default_action();
    assert_eq!(row(&ui, "center-column").accessible_item_selected(), Some(true));
    assert_eq!(chord_field(&ui).accessible_value().as_deref(), Some("Win+C"));
    assert!(said.borrow().is_empty(), "choosing is not an edit");

    record(&ui).invoke_accessible_default_action();
    assert_eq!(*said.borrow(), vec![Intent::StartChordRecord("center-column".into())]);
    pump.answer(&ui, &said);
    assert_eq!(record(&ui).accessible_enabled(), Some(false), "one recording at a time");
    assert!(shows_text(&ui, "Press the chord now. Esc cancels."));

    // The pump hands in the chord the hook took.
    said.borrow_mut().push(Intent::ChordRecorded(parse_chord("Ctrl+Alt+F12").unwrap()));
    pump.answer(&ui, &said);
    assert_eq!(row(&ui, "center-column").accessible_value().as_deref(), Some("Ctrl+Alt+F12"));
    assert_eq!(chord_field(&ui).accessible_value().as_deref(), Some("Ctrl+Alt+F12"));
    assert!(shows_text(&ui, "Ctrl+Alt+F12 was free."));
    assert!(shows_text(&ui, "1 unsaved edits"));
    assert_eq!(record(&ui).accessible_enabled(), Some(true));
}

#[test]
fn a_chosen_row_the_filter_hides_keeps_its_panel() {
    let (ui, _) = window();
    show(&ui, &Pump::new().snapshot());

    row(&ui, "center-column").invoke_accessible_default_action();
    labelled(&ui, "Filter", AccessibleRole::TextInput).set_accessible_value("workspace");
    assert_eq!(ElementHandle::find_by_accessible_label(&ui, "center-column").filter(|e| e.accessible_role() == Some(AccessibleRole::ListItem)).count(), 0);
    assert_eq!(chord_field(&ui).accessible_value().as_deref(), Some("Win+C"));
}

#[test]
fn a_typed_chord_says_the_bindings_edit_for_the_chosen_action() {
    let (ui, said) = window();
    let mut pump = Pump::new();
    show(&ui, &pump.snapshot());

    row(&ui, "center-column").invoke_accessible_default_action();
    chord_field(&ui).set_accessible_value("Win+W");
    assert_eq!(
        *said.borrow(),
        vec![Intent::Edit(BINDINGS_CHORD, Value::Bound { action: "center-column".into(), chord: "Win+W".into() })]
    );
    pump.answer(&ui, &said);
    assert_eq!(row(&ui, "center-column").accessible_value().as_deref(), Some("Win+W"));
    assert_eq!(row(&ui, "toggle-tabbed-mode").accessible_value().as_deref(), Some("none"), "stolen");
    assert!(shows_text(&ui, "Win+W was toggle-tabbed-mode, which has no chord now."));
}

/// Free, already this action's, stolen from another, the shell's, unreachable - and Esc.
#[test]
fn each_conflict_kind_shows_its_note() {
    let (ui, said) = window();
    let cases = [
        ("toggle-tabbed-mode", "Win+W", "Win+W is what toggle-tabbed-mode already had."),
        ("center-column", "Win+W", "Win+W was toggle-tabbed-mode, which has no chord now."),
        ("center-column", "Win+K", "Win+K is the shell's: the Windows key belongs to the shell. NiriWin swallows it while it runs."),
        ("center-column", "Win+L", "Win+L never reaches NiriWin: Windows takes it before any hook is called."),
        ("center-column", "Ctrl+Alt+F12", "Ctrl+Alt+F12 was free."),
        ("center-column", "Esc", "Nothing recorded."),
    ];
    for (action, chord, note) in cases {
        let mut pump = Pump::new();
        show(&ui, &pump.snapshot());
        row(&ui, action).invoke_accessible_default_action();
        record(&ui).invoke_accessible_default_action();
        said.borrow_mut().push(Intent::ChordRecorded(parse_chord(chord).unwrap()));
        pump.answer(&ui, &said);
        assert!(shows_text(&ui, note), "{action} <- {chord}: {note:?}");
    }
}

/// A note belongs to the action it was about: another row shows none.
#[test]
fn the_note_shows_only_on_its_own_action() {
    let (ui, said) = window();
    let mut pump = Pump::new();
    show(&ui, &pump.snapshot());
    row(&ui, "center-column").invoke_accessible_default_action();
    record(&ui).invoke_accessible_default_action();
    said.borrow_mut().push(Intent::ChordRecorded(parse_chord("Ctrl+Alt+F12").unwrap()));
    pump.answer(&ui, &said);
    assert!(shows_text(&ui, "Ctrl+Alt+F12 was free."));

    row(&ui, "toggle-overview").invoke_accessible_default_action();
    assert!(!shows_text(&ui, "Ctrl+Alt+F12 was free."));
    row(&ui, "center-column").invoke_accessible_default_action();
    assert!(shows_text(&ui, "Ctrl+Alt+F12 was free."));
}
