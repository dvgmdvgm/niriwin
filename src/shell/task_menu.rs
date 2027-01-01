//! **The menus of the shell itself**: a task's ([`crate::model::tasks::menu`]), the tasks that did not fit, and
//! the desk's, for a band and every widget with no menu of its own. Each is a [`Menu`] and what its choices do;
//! where it stands, how it looks and how it is worked is [`crate::shell::menu`]'s.

use windows::Win32::Foundation::RECT;

use crate::model::bar_widgets::Widget;
use crate::model::ids::MonitorId;
use crate::model::menu::{Face, Menu};
use crate::model::shell_config::Side;
use crate::model::skin::{Skin, SKINS};
use crate::model::tasks::{menu, with_pin, Choice, Ident, Program, Task};
use crate::shell::bar_data::{command, current, switch_to, Command, Group, Switch};
use crate::shell::menu::{open as show, Ask};
use crate::shell::{automation, frame};

/// The snapshot of `monitor` and the tasks of `w` there.
fn tasks_of(monitor: MonitorId, w: &Widget) -> Option<(crate::model::bar::BarSnapshot, Vec<Task>)> {
    let snap = frame::state().snaps.iter().find(|s| s.monitor == monitor).cloned()?;
    let tasks = crate::model::tasks::fold(&snap.tasks, &crate::shell::task_windows::eligible(), &w.task_settings(), monitor);
    Some((snap, tasks))
}

/// The menu of the task `ident` of the widget `w` (flat widget index `flat`) on `monitor`.
pub fn open(ask: Ask, monitor: MonitorId, w: &Widget, flat: usize, ident: Ident) {
    let (w, pins) = (w.clone(), w.pinned.clone());
    let build = move || {
        let (snap, tasks) = tasks_of(monitor, &w)?;
        let t = crate::model::tasks::find(&tasks, ident)?;
        let labels: Vec<String> = (0..10).map(|n| snap.pills.get(n).map_or_else(|| crate::model::settings::slot_label(n, None), |p| p.label.clone())).collect();
        let here = t.windows.first().and_then(|w| snap.tasks.placed.iter().find(|p| p.id == w.id)).map(|p| p.ws);
        Some(menu(t, &w.task_settings(), &program(t.exe.as_deref()), &labels, here))
    };
    let ask = Ask { readings: Group::Voices as u32 | Group::Audio as u32, ..ask };
    show(ask, build, move |c, value| choose(c, value, monitor, flat, &pins));
}

fn program(exe: Option<&str>) -> Program {
    let d = current();
    let voice = exe.and_then(|e| d.voices.iter().find(|v| v.is(e)));
    Program {
        rules: automation::rules(),
        output: voice.and_then(|v| v.sent.clone()),
        voice: voice.map(|v| (v.level, v.muted)),
        outputs: d.outputs.into_iter().map(|o| (o.id, o.name)).collect(),
    }
}

/// Where a switch was thrown to, else where the menu meant it to go.
fn to(value: Option<u32>, meant: bool) -> bool {
    value.map_or(meant, |v| v != 0)
}

fn choose(c: Choice, value: Option<u32>, monitor: MonitorId, flat: usize, pins: &[String]) {
    match c {
        Choice::Close(w) => {
            crate::shell::place::close(w);
        }
        Choice::CloseAll(ws) => ws.into_iter().for_each(|w| {
            crate::shell::place::close(w);
        }),
        Choice::Pin(exe) => set_pins(flat, with_pin(pins, &exe, true)),
        Choice::Unpin(exe) => set_pins(flat, with_pin(pins, &exe, false)),
        Choice::Move(w, ws) => frame::ask_move(monitor, w, ws),
        Choice::Ask(r) => frame::run_task(monitor, r),
        Choice::Elevated(exe) => crate::shell::task_windows::elevated(&exe),
        Choice::Folder(exe) => crate::shell::task_windows::folder(&exe),
        Choice::End(w) => crate::shell::task_windows::end(w),
        Choice::Power(exe, mode) => automation::set_rule(&exe, mode),
        Choice::Volume(exe) => command(Command::VoiceLevel(exe, value.unwrap_or(0))),
        Choice::Mute(exe, on) => command(Command::VoiceMute(exe, to(value, on))),
        Choice::Hold(exe, h, on) => automation::hold(&exe, h, to(value, on)),
        Choice::Output(exe, id) => command(Command::VoiceOutput(exe, id)),
        Choice::Notifications => {
            crate::shell::sources::open("ms-settings:notifications");
        }
    }
}

/// The pins of the Tasks widget at `flat` in the list of all edges' widgets, saved.
pub(crate) fn set_pins(flat: usize, pins: Vec<String>) {
    use crate::model::configurator::Intent;
    use crate::model::shell_config::{WidgetEdit, WIDGETS};
    let op = WidgetEdit::SetPins { index: flat, pins };
    crate::shell::config_ui::post(Intent::Edit(WIDGETS, crate::model::settings::Value::Widget(op)));
    crate::shell::config_ui::post(Intent::Apply);
}

/// The tasks of widget `w` past its first `shown` (the "+N" cell); the one chosen is clicked as if it had stood
/// in the row.
pub fn open_hidden(ask: Ask, monitor: MonitorId, w: &Widget, shown: usize) {
    let w = w.clone();
    let build = move || {
        let (_, tasks) = tasks_of(monitor, &w)?;
        let rest = tasks.get(shown..)?;
        let m = Menu::new(Face::Icon("apps"), "More tasks", format!("{} more", rest.len()));
        Some(rest.iter().fold(m, |m, t| {
            let name = t.exe.as_deref().map(crate::model::procs::titled);
            let title = t.windows.first().map(|w| w.title.clone()).or(name).unwrap_or_default();
            m.act(if t.running() { "select_window" } else { "keep" }, title, crate::model::tasks::click(t))
        }))
    };
    show(ask, build, move |r, _| frame::click_task(monitor, r));
}

// ------------------------------------------------------------------------------ the desk's menu

/// What the desk's menu asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desk {
    Volume,
    Mute(bool),
    Brightness,
    Quiet(bool),
    Night(bool),
    Awake(bool),
    Wear(Skin),
    Overview,
    Settings,
    Reload,
}

/// The skins, as a page of any menu: chosen there, the menu changes its own clothes where it stands.
pub fn skins<A>(wear: impl Fn(Skin) -> A) -> Menu<A> {
    let now = crate::shell::bar_panel::skin();
    SKINS.into_iter().fold(Menu::new(Face::None, "Skin", ""), |m, k| m.tick("palette", k.title(), k == now, wear(k)))
}

pub fn desk_menu(d: &crate::shell::bar_data::Data, awake: bool, on: Option<&'static str>) -> Menu<Desk> {
    let mut m = Menu::new(Face::Icon("dashboard"), "NiriWin", on.unwrap_or_default());
    if let Some((v, muted)) = d.volume {
        m = m.level(if muted { "volume_off" } else { "volume_up" }, "Volume", v, Some((muted, Desk::Mute(!muted))), Desk::Volume);
    }
    if let Some(Some(v)) = d.brightness {
        m = m.level("brightness_high", "Brightness", v, None, Desk::Brightness);
    }
    let (quiet, night) = (d.dnd.unwrap_or(false), d.night_light.unwrap_or(false));
    m.switch("notifications_off", "Do not disturb", quiet, Desk::Quiet(!quiet))
        .switch("bedtime", "Night light", night, Desk::Night(!night))
        .switch("coffee", "Keep the screen on", awake, Desk::Awake(!awake))
        .rule()
        .more("palette", "Skin", crate::shell::bar_panel::skin().title(), skins(Desk::Wear))
        .act("grid_view", "Overview", Desk::Overview)
        .rule()
        .act("settings", "Shell settings", Desk::Settings)
        .act("refresh", "Reload config", Desk::Reload)
}

/// The menu of a band, or of a widget on it (`on`: its name) that has none of its own.
pub fn open_desk(ask: Ask, monitor: MonitorId, on: Option<&'static str>) {
    let ask = Ask { readings: Group::Audio as u32 | Group::Power as u32 | Group::Brightness as u32, ..ask };
    let build = move || Some(desk_menu(&current(), frame::sys_link::keep_awake_since().is_some(), on));
    show(ask, build, move |c, value| match c {
        Desk::Volume => command(Command::Volume(value.unwrap_or(0))),
        Desk::Mute(on) => command(Command::Mute(to(value, on))),
        Desk::Brightness => command(Command::Brightness(value.unwrap_or(0))),
        Desk::Quiet(on) => switch_to(Switch::Dnd, to(value, on)),
        Desk::Night(on) => switch_to(Switch::NightLight, to(value, on)),
        Desk::Awake(on) => frame::sys_link::keep_awake(to(value, on)),
        Desk::Wear(k) => frame::choose_skin(k),
        Desk::Overview => crate::shell::bar::push_act(monitor, crate::model::actions::Action::ToggleOverview),
        Desk::Settings => {
            crate::shell::config_ui::open();
        }
        Desk::Reload => {
            crate::shell::config_io::request_reload();
            crate::shell::overlay::wake();
        }
    });
}

/// The band `side` of `monitor`, px of the screen, for a menu to stand off.
pub fn band(monitor: MonitorId, side: Side) -> Option<(Side, RECT)> {
    let st = frame::state();
    let m = st.mons.iter().find(|m| m.id == monitor)?;
    let e = m.edges[side as usize]?;
    let (x, y) = (m.bounds.left, m.bounds.top);
    Some((side, RECT { left: x + e.l as i32, top: y + e.t as i32, right: x + e.r as i32, bottom: y + e.b as i32 }))
}
