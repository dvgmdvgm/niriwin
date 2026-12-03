//! The Tasks widget's right-click menu: what each item asks, called directly (pure, no Win32).

use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::tasks::{fold, menu, with_pin, Choice, Eligible, Facts, Group, Placed, Scope, Settings, Task};

const A: MonitorId = MonitorId(1);

fn el(id: u64, exe: &str) -> Eligible {
    Eligible { id: WindowId(id), exe: Some(exe.into()), title: format!("w{id}"), minimized: false, monitor: A }
}
fn tasks(pinned: &[&str]) -> Vec<Task> {
    let f = Facts {
        placed: vec![Placed { id: WindowId(1), monitor: A, ws: 0, col: 0 }, Placed { id: WindowId(2), monitor: A, ws: 2, col: 0 }],
        recent: vec![WindowId(2), WindowId(1)],
        current: vec![(A, 0)],
        ..Default::default()
    };
    let e = vec![el(1, "term.exe"), el(2, "term.exe"), el(9, "dlg.exe")];
    let s = Settings { group: Group::Program, scope: Scope::All, pinned: pinned.iter().map(|s| s.to_string()).collect(), ..Default::default() };
    fold(&f, &e, &s, A)
}
fn labels() -> Vec<String> {
    (1..=10).map(|n| n.to_string()).collect()
}

#[test]
fn a_program_with_two_windows_offers_close_and_close_all() {
    let t = tasks(&[]);
    let m = menu(&t[0], &labels(), Some(2));
    let got: Vec<_> = m.items.iter().map(|i| (i.label.as_str(), i.choice.clone())).collect();
    assert_eq!(got[0], ("Close window", Choice::Close(WindowId(2))));
    assert_eq!(got[1], ("Close all windows", Choice::CloseAll(vec![WindowId(2), WindowId(1)])));
    assert_eq!(got[2], ("Pin to Tasks", Choice::Pin("term.exe".into())));
}

#[test]
fn one_window_has_no_close_all_and_a_pinned_program_offers_unpin() {
    let t = tasks(&["dlg.exe", "term.exe"]);
    let m = menu(&t[1], &labels(), None);
    assert!(m.items.iter().all(|i| i.label != "Close all windows" || t[1].windows.len() > 1));
    assert!(m.items.iter().any(|i| i.choice == Choice::Unpin("term.exe".into()) && i.label == "Unpin from Tasks"));
}

#[test]
fn move_lists_the_workspaces_and_disables_the_windows_own() {
    let t = tasks(&[]);
    let m = menu(&t[0], &labels(), Some(2));
    assert_eq!(m.moves.len(), 10);
    assert_eq!(m.moves[4].choice, Choice::Move(WindowId(2), 4));
    assert!(m.moves.iter().all(|i| i.enabled == (i.choice != Choice::Move(WindowId(2), 2))));
}

#[test]
fn an_unmanaged_window_has_no_move_and_a_pin_not_running_offers_unpin_alone() {
    let t = tasks(&[]);
    assert!(menu(&t[1], &labels(), None).moves.is_empty());
    let t = tasks(&["gone.exe"]);
    let m = menu(&t[0], &labels(), None);
    assert_eq!(m.items.iter().map(|i| i.choice.clone()).collect::<Vec<_>>(), vec![Choice::Unpin("gone.exe".into())]);
    assert!(m.moves.is_empty());
}

#[test]
fn the_pin_edit_sets_the_widgets_pins_and_only_a_tasks_widgets() {
    use niriwin::model::bar_widgets::{Kind, Zone};
    use niriwin::model::config::Config;
    use niriwin::model::settings::{edit, Value};
    use niriwin::model::shell_config::{Side, WidgetEdit, WIDGETS};
    let mut cfg = Config::default();
    let door = |cfg: &mut Config, index| edit(cfg, WIDGETS, &Value::Widget(WidgetEdit::SetPins { index, pins: vec!["a.exe".into()] }));
    assert!(edit(&mut cfg, WIDGETS, &Value::Widget(WidgetEdit::Insert { kind: Kind::Tasks, edge: Side::Top, zone: Zone::Center, position: None })));
    let widgets = cfg.shell_settings().edge(Side::Top).widgets.clone();
    let (tasks, other) = (widgets.iter().position(|w| w.kind == Kind::Tasks).unwrap(), widgets.iter().position(|w| w.kind != Kind::Tasks).unwrap());
    assert!(!door(&mut cfg, other));
    assert!(door(&mut cfg, tasks));
    assert_eq!(cfg.shell_settings().edge(Side::Top).widgets[tasks].task_settings().pinned, vec!["a.exe".to_string()]);
}

#[test]
fn pins_are_edited_in_place_and_without_duplicates() {
    let pins = vec!["a.exe".to_string()];
    assert_eq!(with_pin(&pins, "b.exe", true), vec!["a.exe", "b.exe"]);
    assert_eq!(with_pin(&pins, "a.exe", true), vec!["a.exe"]);
    assert_eq!(with_pin(&pins, "a.exe", false), Vec::<String>::new());
}

#[test]
fn pins_compare_like_the_fold_does_case_insensitively() {
    let pins = vec!["C:/A.exe".to_string()];
    assert_eq!(with_pin(&pins, "c:/a.exe", true), pins);
    assert_eq!(with_pin(&pins, "c:/a.exe", false), Vec::<String>::new());
}

#[test]
fn a_task_is_found_by_its_ident_after_the_list_shifts() {
    use niriwin::model::tasks::find;
    let t = tasks(&["pin.exe"]);
    let mut shifted = t.clone();
    shifted.remove(0);
    assert_eq!(find(&shifted, t[2].ident()).map(|x| x.exe.clone()), Some(t[2].exe.clone()));
    assert_eq!(find(&shifted, t[0].ident()).map(|x| x.exe.clone()), None);
    assert_eq!(find(&t, t[0].ident()).map(|x| x.exe.clone()), Some(t[0].exe.clone()));
}
