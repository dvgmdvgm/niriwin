//! The Tasks widget's fold and its clicks, called directly (pure, no Win32).

use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::tasks::{click, fold, new_instance, Eligible, Facts, Group, Placed, Request, Scope, Settings};

const A: MonitorId = MonitorId(1);
const B: MonitorId = MonitorId(2);
const TERM: &str = "term.exe";
const EDIT: &str = "edit.exe";

fn w(id: u64, exe: Option<&str>, monitor: MonitorId) -> Eligible {
    Eligible { id: WindowId(id), exe: exe.map(String::from), title: format!("w{id}"), minimized: false, monitor }
}
fn at(id: u64, monitor: MonitorId, ws: usize, col: usize) -> Placed {
    Placed { id: WindowId(id), monitor, ws, col }
}
fn ids(t: &[niriwin::model::tasks::Task]) -> Vec<Vec<u64>> {
    t.iter().map(|t| t.windows.iter().map(|w| w.id.0).collect()).collect()
}
fn set(group: Group, scope: Scope) -> Settings {
    Settings { group, scope, ..Default::default() }
}

fn world() -> (Facts, Vec<Eligible>) {
    let facts = Facts {
        placed: vec![at(1, A, 0, 0), at(2, A, 0, 1), at(3, A, 2, 0), at(4, B, 0, 0)],
        focused: Some(WindowId(2)),
        recent: vec![WindowId(2), WindowId(3), WindowId(1), WindowId(4)],
        current: vec![(A, 0), (B, 0)],
    };
    let el = vec![
        w(1, Some(TERM), A),
        w(2, Some(EDIT), A),
        w(3, Some(TERM), A),
        w(4, Some(TERM), B),
        w(9, Some("dlg.exe"), A),
    ];
    (facts, el)
}

#[test]
fn programs_group_by_executable_in_spatial_order_unmanaged_last() {
    let (f, e) = world();
    let t = fold(&f, &e, &set(Group::Program, Scope::Monitor), A);
    // term (first window at ws0 col0, last-active first inside) then edit, then the unmanaged dialog
    assert_eq!(ids(&t), vec![vec![3, 1], vec![2], vec![9]]);
    assert!(t[0].current && t[1].focused && !t[0].focused);
    assert!(t[0].managed() && !t[2].managed());
}

#[test]
fn per_window_gives_one_task_each_in_spatial_order() {
    let (f, e) = world();
    let t = fold(&f, &e, &set(Group::Window, Scope::Monitor), A);
    assert_eq!(ids(&t), vec![vec![1], vec![2], vec![3], vec![9]]);
    assert!(!t[2].current, "workspace 3 is not the one on screen");
}

#[test]
fn scopes_narrow_and_widen() {
    let (f, e) = world();
    let n = |s| fold(&f, &e, &set(Group::Window, s), A).len();
    assert_eq!((n(Scope::Workspace), n(Scope::Monitor), n(Scope::All)), (3, 4, 5));
}

#[test]
fn unreadable_executables_are_one_program() {
    let f = Facts { placed: vec![at(1, A, 0, 0), at(2, A, 0, 1)], ..Default::default() };
    let e = vec![w(1, None, A), w(2, None, A)];
    assert_eq!(ids(&fold(&f, &e, &set(Group::Program, Scope::Monitor), A)), vec![vec![1, 2]]);
}

#[test]
fn a_window_that_is_not_eligible_is_not_listed() {
    let (f, mut e) = world();
    e.retain(|x| x.id != WindowId(1));
    assert_eq!(ids(&fold(&f, &e, &set(Group::Window, Scope::Monitor), A)), vec![vec![2], vec![3], vec![9]]);
}

#[test]
fn clicks_are_requests() {
    let (f, mut e) = world();
    let s = set(Group::Program, Scope::Monitor);
    let t = fold(&f, &e, &s, A);
    assert_eq!(click(&t[0]), Request::Land(WindowId(3)));
    assert_eq!(click(&t[1]), Request::Minimize(WindowId(2)), "the focused window's task minimizes");
    assert_eq!(click(&t[2]), Request::Front(WindowId(9)));
    e[2].minimized = true;
    let t = fold(&f, &e, &s, A);
    assert_eq!(click(&t[0]), Request::Restore(WindowId(3)));
    assert!(!t[0].minimized(), "one window still shows");
}

fn pins(list: &[&str]) -> Settings {
    Settings { pinned: list.iter().map(|s| s.to_string()).collect(), ..set(Group::Program, Scope::Monitor) }
}

#[test]
fn pinned_come_first_in_pin_order_merge_when_running_and_stay_when_not() {
    let (f, e) = world();
    let t = fold(&f, &e, &pins(&[EDIT, "gone.exe", TERM]), A);
    let names: Vec<_> = t.iter().map(|t| t.exe.clone().unwrap()).collect();
    assert_eq!(names, vec![EDIT, "gone.exe", TERM, "dlg.exe"]);
    assert_eq!(t.iter().map(|t| t.pinned).collect::<Vec<_>>(), vec![true, true, true, false]);
    assert_eq!(ids(&t), vec![vec![2], vec![], vec![3, 1], vec![9]]);
    assert!(!t[1].running());
}

#[test]
fn a_pin_that_is_not_running_launches_and_a_middle_click_starts_another_instance() {
    let (f, e) = world();
    let t = fold(&f, &e, &pins(&["gone.exe"]), A);
    assert_eq!(click(&t[0]), Request::Launch("gone.exe"));
    assert_eq!(new_instance(&t[0]), Some(Request::Launch("gone.exe")));
    assert_eq!(new_instance(&t[1]), Some(Request::New(WindowId(3), TERM)));
    let unknown = fold(&Facts::default(), &[w(5, None, A)], &set(Group::Program, Scope::Monitor), A);
    assert_eq!(new_instance(&unknown[0]), None, "no identity, nothing to launch");
}

#[test]
fn pins_round_trip_and_each_widget_keeps_its_own() {
    use niriwin::model::config::Config;
    use niriwin::model::settings::save;
    use niriwin::model::shell_config::Side;
    let toml = "[shell.top]\nwidgets = [ { kind = \"tasks\", zone = \"left\", pinned = [\"C:\\\\a\\\\a.exe\", \"b.exe\"] }, { kind = \"tasks\", zone = \"right\", pinned = [\"c.exe\"] } ]\n";
    let cfg = Config::parse(toml);
    assert_eq!(cfg.diagnostics, Vec::new());
    let list = cfg.shell_settings().edge(Side::Top).widgets.clone();
    assert_eq!(list[0].task_settings().pinned, vec!["C:\\a\\a.exe".to_string(), "b.exe".into()]);
    assert_eq!(list[1].task_settings().pinned, vec!["c.exe".to_string()]);
    let back = Config::parse(&save(&cfg, "").unwrap());
    assert_eq!(back.diagnostics, Vec::new());
    assert_eq!(back.shell_settings().edge(Side::Top).widgets, list);
    assert!(!Config::parse("[shell.top]\nwidgets = [ { kind = \"clock\", pinned = [\"a.exe\"] } ]\n").diagnostics.is_empty());
}

#[test]
fn the_settings_round_trip_on_the_widget_entry_and_stay_sparse() {
    use niriwin::model::bar_widgets::{Kind, Zone};
    use niriwin::model::config::Config;
    use niriwin::model::settings::save;
    use niriwin::model::shell_config::Side;
    use niriwin::model::tasks::Label;
    let toml = "[shell.top]\nwidgets = [ { kind = \"tasks\", zone = \"center\", group = \"window\", scope = \"all\", label = \"icon-title\" }, { kind = \"tasks\", zone = \"right\" } ]\n";
    let cfg = Config::parse(toml);
    assert_eq!(cfg.diagnostics, Vec::new());
    let list = cfg.shell_settings().edge(Side::Top).widgets.clone();
    assert_eq!((list[0].kind, list[0].zone), (Kind::Tasks, Zone::Center));
    assert_eq!(list[0].task_settings(), Settings { group: Group::Window, scope: Scope::All, label: Label::IconTitle, ..Settings::default() });
    assert_eq!(list[1].task_settings(), Settings::default(), "absent means the defaults");
    assert_eq!(list[1].spelled(), "{ kind = \"tasks\", zone = \"right\" }");
    let back = Config::parse(&save(&cfg, "").unwrap());
    assert_eq!(back.diagnostics, Vec::new());
    assert_eq!(back.shell_settings().edge(Side::Top).widgets, list);
    // The remaining options: a maximum item width, the count on or off, a ring for progress.
    let toml = "[shell.top]\nwidgets = [ { kind = \"tasks\", zone = \"left\", item-width = 120, count = false, progress = \"ring\" } ]\n";
    let cfg = Config::parse(toml);
    assert_eq!(cfg.diagnostics, Vec::new());
    let list = cfg.shell_settings().edge(Side::Top).widgets.clone();
    let s = list[0].task_settings();
    assert_eq!((s.item_width, s.count, s.progress), (Some(120), false, niriwin::model::tasks::ProgressStyle::Ring));
    assert!(Settings::default().count, "the count is on unless turned off");
    let back = Config::parse(&save(&cfg, "").unwrap());
    assert_eq!(back.diagnostics, Vec::new());
    assert_eq!(back.shell_settings().edge(Side::Top).widgets, list);
    // A task setting on another kind, or a word the setting lacks, is a file error.
    for bad in ["{ kind = \"clock\", scope = \"all\" }", "{ kind = \"tasks\", group = \"column\" }", "{ kind = \"tasks\", label = \"title\" }", "{ kind = \"tasks\", progress = \"pie\" }", "{ kind = \"clock\", count = false }", "{ kind = \"tasks\", item-width = 0 }"] {
        assert!(!Config::parse(&format!("[shell.top]\nwidgets = [ {bad} ]\n")).diagnostics.is_empty(), "{bad}");
    }
}

// ---- the group's panel and the wheel (ticket 18) ----

#[test]
fn a_thumbnail_click_lands_on_its_window_and_restores_a_minimized_one() {
    use niriwin::model::tasks::land_on;
    let (f, mut e) = world();
    e[2].minimized = true;
    let t = fold(&f, &e, &set(Group::Program, Scope::Monitor), A);
    let [w3, w1] = [&t[0].windows[0], &t[0].windows[1]];
    assert_eq!(land_on(w3), Request::Restore(WindowId(3)));
    assert_eq!(land_on(w1), Request::Land(WindowId(1)));
    assert_eq!(land_on(&t[2].windows[0]), Request::Front(WindowId(9)), "an unmanaged window is the shell's");
}

#[test]
fn the_wheel_lands_on_the_next_or_previous_window_in_last_active_order() {
    use niriwin::model::tasks::wheel;
    let (mut f, mut e) = world();
    f.placed.push(at(5, A, 0, 3));
    e.push(w(5, Some(TERM), A));
    f.recent.push(WindowId(5));
    let t = fold(&f, &e, &set(Group::Program, Scope::Monitor), A);
    assert_eq!(ids(&t)[0], vec![3, 1, 5]);
    assert_eq!(wheel(&t[0], true), Some(Request::Land(WindowId(5))), "next: the one after the last-active, in a stable order");
    assert_eq!(wheel(&t[0], false), Some(Request::Land(WindowId(1))), "previous");
    assert_eq!(wheel(&t[1], true), None, "one window has nothing to cycle to");
}

#[test]
fn only_a_group_of_several_windows_has_a_panel_which_opens_on_hover_by_default() {
    use niriwin::model::bar_widgets::{Kind, Open, Panel};
    let (f, e) = world();
    let t = fold(&f, &e, &set(Group::Program, Scope::Monitor), A);
    assert_eq!(t[0].panel_key(niriwin::model::tasks::Preview::Groups), Some(3));
    assert_eq!(t[1].panel_key(niriwin::model::tasks::Preview::Groups), None);
    assert_eq!(Kind::Tasks.default_open(), Open::Hover);
    assert!(Kind::Tasks.panel().is_some());
    let a = Panel::Group(3).popout_item();
    assert_ne!(a, Panel::Group(4).popout_item());
    assert_ne!(a, Panel::TrayMenu(3).popout_item());
}

#[test]
fn repeated_wheel_turns_visit_every_window_of_the_group() {
    use niriwin::model::tasks::wheel;
    let (mut f, mut e) = world();
    f.placed.push(at(5, A, 0, 3));
    e.push(w(5, Some(TERM), A));
    f.recent.push(WindowId(5));
    let mut seen = vec![];
    for _ in 0..3 {
        let t = fold(&f, &e, &set(Group::Program, Scope::Monitor), A);
        let Some(Request::Land(id)) = wheel(&t[0], true) else { panic!() };
        seen.push(id.0);
        f.recent.retain(|r| *r != id);
        f.recent.insert(0, id);
        f.focused = Some(id);
    }
    seen.sort();
    assert_eq!(seen, vec![1, 3, 5], "three turns, three different windows");
}

#[test]
fn unmanaged_windows_are_never_current_and_sort_after_the_managed_of_their_monitor() {
    let (mut f, mut e) = world();
    let t = fold(&f, &e, &set(Group::Window, Scope::Monitor), A);
    assert!(!t[3].current, "an unmanaged window is not on a workspace");
    assert_eq!(ids(&fold(&f, &e, &set(Group::Window, Scope::Workspace), A)).len(), 3, "still listed in the workspace scope");
    e.push(w(8, Some("dlg.exe"), A));
    f.placed.retain(|p| p.id != WindowId(4));
    let all = fold(&f, &e, &set(Group::Window, Scope::All), A);
    let order: Vec<u64> = all.iter().map(|t| t.windows[0].id.0).collect();
    assert_eq!(order, vec![1, 2, 3, 8, 9, 4], "A's managed, A's unmanaged, then B's");
}
