//! The Tasks widget's right-click menu: what each item asks, called directly (pure, no Win32).

use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::automation::{read_habits, Habit, Rules};
use niriwin::model::bar_widgets::{Kind, Widget, Zone};
use niriwin::model::menu::{Menu, Row};
use niriwin::model::tasks::{fold, menu, with_pin, Choice, Eligible, Facts, Group, Placed, Program, Scope, Settings, Task, Tool};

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

/// Every choice of a menu, its pages too, with the words of its row.
fn all(m: &Menu<Choice>) -> Vec<(String, Choice)> {
    let mut out = Vec::new();
    for r in &m.rows {
        match r {
            Row::Act { label, act, enabled: true, .. } => out.push((label.clone(), act.clone())),
            Row::Level { label, act, mute, .. } => out.extend([Some(act.clone()), mute.clone()].into_iter().flatten().map(|a| (label.clone(), a))),
            Row::Pick { cells, .. } => out.extend(cells.iter().filter(|c| c.enabled).map(|c| (c.name.clone(), c.act.clone()))),
            Row::More { menu, .. } => out.extend(all(menu)),
            _ => {}
        }
    }
    out
}
fn asks(t: &Task, s: &Settings, p: &Program, here: Option<usize>) -> Vec<(String, Choice)> {
    all(&menu(t, s, p, &labels(), here))
}
fn plain(t: &Task, here: Option<usize>) -> Vec<(String, Choice)> {
    asks(t, &Settings::default(), &Program::default(), here)
}
fn has(m: &[(String, Choice)], label: &str, c: Choice) -> bool {
    m.contains(&(label.into(), c))
}

#[test]
fn a_program_with_two_windows_offers_close_and_close_all() {
    let m = plain(&tasks(&[])[0], Some(2));
    assert!(has(&m, "Close window", Choice::Close(WindowId(2))));
    assert!(has(&m, "Close all windows", Choice::CloseAll(vec![WindowId(2), WindowId(1)])));
    assert!(has(&m, "Pin to Tasks", Choice::Pin("term.exe".into())));
}

#[test]
fn one_window_has_no_close_all_and_a_pinned_program_offers_unpin() {
    let t = tasks(&["dlg.exe", "term.exe"]);
    assert!(!plain(&t[0], None).iter().any(|(l, _)| l == "Close all windows"));
    assert!(has(&plain(&t[1], None), "Unpin from Tasks", Choice::Unpin("term.exe".into())));
}

#[test]
fn move_lists_the_workspaces_and_disables_the_windows_own() {
    let m = plain(&tasks(&[])[0], Some(2));
    let moves: Vec<usize> = m.iter().filter_map(|(_, c)| if let Choice::Move(WindowId(2), n) = c { Some(*n) } else { None }).collect();
    assert_eq!(moves, [0, 1, 3, 4, 5, 6, 7, 8, 9]);
}

#[test]
fn an_unmanaged_window_has_no_move_and_a_pin_not_running_only_what_a_pin_can() {
    assert!(!plain(&tasks(&[])[1], None).iter().any(|(_, c)| matches!(c, Choice::Move(..))));
    let m = plain(&tasks(&["gone.exe"])[0], None);
    assert_eq!(m.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(), ["Open", "Open file location", "Unpin from Tasks"]);
}

#[test]
fn a_program_with_a_sound_has_its_slider_and_one_without_has_none() {
    let t = &tasks(&[])[0];
    let loud = Program { voice: Some((40, false)), outputs: vec![("a".into(), "Desk".into()), ("b".into(), "Head".into())], output: Some("b".into()), ..Default::default() };
    let m = asks(t, &Settings::default(), &loud, None);
    assert!(has(&m, "Volume", Choice::Volume("term.exe".into())) && has(&m, "Volume", Choice::Mute("term.exe".into(), true)));
    assert!(has(&m, "Desk", Choice::Output("term.exe".into(), Some("a".into()))) && has(&m, "Where everything goes", Choice::Output("term.exe".into(), None)));
    assert!(!plain(t, None).iter().any(|(_, c)| matches!(c, Choice::Volume(_) | Choice::Output(..))));
}

#[test]
fn a_tool_stands_where_the_widget_has_it() {
    let t = &tasks(&[])[0];
    let mut w = Widget::new(Kind::Tasks, Zone::Center);
    let quiet = |w: &Widget| asks(t, &w.task_settings(), &Program::default(), None).iter().any(|(_, c)| matches!(c, Choice::Hold(_, Habit::Quiet, _)));
    assert!(quiet(&w) && w.task_settings().tools(true).any(|t| t == Tool::Quiet), "both, unless said");
    assert!(w.set_option("tool-quiet", "hover"));
    assert!(!quiet(&w) && w.task_settings().tools(true).any(|t| t == Tool::Quiet));
    assert!(w.set_option("tool-quiet", "menu"));
    assert!(quiet(&w) && !w.task_settings().tools(true).any(|t| t == Tool::Quiet));
    for t in Tool::ALL {
        assert!(w.set_option(Tool::KEYS[t as usize].0, "none"), "{t:?}");
    }
    assert_eq!(w.task_settings().tools(true).chain(w.task_settings().tools(false)).count(), 0);
    let back = Widget::new(Kind::Tasks, Zone::Center);
    assert_eq!(back.task_settings(), Settings::default(), "the widget's defaults are the model's");
}

#[test]
fn a_habit_that_is_on_is_offered_to_be_dropped() {
    let rules = Rules { habits: read_habits(["term.exe=focus"]), programs: vec![("term.exe".into(), 2)], ..Default::default() };
    let m = asks(&tasks(&[])[0], &Settings::default(), &Program { rules, ..Default::default() }, None);
    assert!(has(&m, "Quiet the rest while in front", Choice::Hold("term.exe".into(), Habit::Focus, false)));
    assert!(has(&m, "Mute in the background", Choice::Hold("term.exe".into(), Habit::Hush, true)));
    assert!(has(&m, "As it is", Choice::Power("term.exe".into(), None)));
}

#[test]
fn the_pin_edit_sets_the_widgets_pins_and_only_a_tasks_widgets() {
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
