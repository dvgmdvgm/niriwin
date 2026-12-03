//! **The Tasks widget's fold** (spec shell-taskbar): the windows Explorer's taskbar would list, the
//! model's placement, focus and last-active order, and the widget's settings in; ordered tasks out.
//! Pure: the shell's enumeration is one input, never read here.

use crate::model::bar::Exe;
use crate::model::ids::{MonitorId, WindowId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    Program,
    Window,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    Workspace,
    #[default]
    Monitor,
    All,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Label {
    #[default]
    Icon,
    IconTitle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ProgressStyle {
    #[default]
    Bar,
    Ring,
}

impl ProgressStyle {
    pub const WORDS: [&'static str; 2] = ["bar", "ring"];
    pub fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<ProgressStyle> {
        [ProgressStyle::Bar, ProgressStyle::Ring].into_iter().find(|g| g.word().eq_ignore_ascii_case(s.trim()))
    }
}

impl Group {
    pub const WORDS: [&'static str; 2] = ["program", "window"];
    pub fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Group> {
        [Group::Program, Group::Window].into_iter().find(|g| g.word().eq_ignore_ascii_case(s.trim()))
    }
}
impl Scope {
    pub const WORDS: [&'static str; 3] = ["workspace", "monitor", "all"];
    pub fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Scope> {
        [Scope::Workspace, Scope::Monitor, Scope::All].into_iter().find(|g| g.word().eq_ignore_ascii_case(s.trim()))
    }
}
impl Label {
    pub const WORDS: [&'static str; 2] = ["icon", "icon-title"];
    pub fn word(self) -> &'static str {
        Self::WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Label> {
        [Label::Icon, Label::IconTitle].into_iter().find(|g| g.word().eq_ignore_ascii_case(s.trim()))
    }
}

/// A Tasks widget's settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub group: Group,
    pub scope: Scope,
    pub label: Label,
    /// A task's widest box in px (with a title); `None` is the canvas's 160.
    pub item_width: Option<u32>,
    pub count: bool,
    pub progress: ProgressStyle,
    /// Program identities (the executable's path), in pin order.
    pub pinned: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { group: Group::default(), scope: Scope::default(), label: Label::default(), item_width: None, count: true, progress: ProgressStyle::default(), pinned: Vec::new() }
    }
}

/// Where the model has a managed window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub id: WindowId,
    pub monitor: MonitorId,
    pub ws: usize,
    pub col: usize,
}

/// What the model knows, pushed on the bar snapshot: placement, focus, last-active order
/// (most recent first) and the workspace on screen per monitor.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Facts {
    pub placed: Vec<Placed>,
    pub focused: Option<WindowId>,
    pub recent: Vec<WindowId>,
    pub current: Vec<(MonitorId, usize)>,
}

/// A window Explorer's taskbar would show, as the shell enumerated it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eligible {
    pub id: WindowId,
    pub exe: Exe,
    pub title: String,
    pub minimized: bool,
    pub monitor: MonitorId,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskWindow {
    pub id: WindowId,
    pub title: String,
    pub minimized: bool,
    pub managed: bool,
}

/// One item of the widget; `windows` are in last-active order, empty only for a pin that is not running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub exe: Exe,
    pub windows: Vec<TaskWindow>,
    pub focused: bool,
    pub current: bool,
    pub pinned: bool,
}

impl Task {
    pub fn running(&self) -> bool {
        !self.windows.is_empty()
    }
    /// Every window of it is minimized.
    pub fn minimized(&self) -> bool {
        self.running() && self.windows.iter().all(|w| w.minimized)
    }
    /// Its last-active window is one NiriWin manages.
    pub fn managed(&self) -> bool {
        self.windows.first().is_some_and(|w| w.managed)
    }
    /// What names its panel (its last-active window), when it has several windows to show.
    pub fn panel_key(&self) -> Option<u64> {
        (self.windows.len() > 1).then(|| self.windows[0].id.0)
    }
}

/// Which task a press landed on, carried by the hit spot: a window of it, or for a pin that is not
/// running its program. Survives the list shifting before the menu opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ident {
    pub window: Option<WindowId>,
    pub exe: Option<&'static str>,
}

impl Task {
    pub fn ident(&self) -> Ident {
        Ident { window: self.windows.first().map(|w| w.id), exe: self.exe.as_deref().map(intern) }
    }
}

/// The task `i` names in a fresh fold, if it still stands.
pub fn find(tasks: &[Task], i: Ident) -> Option<&Task> {
    tasks.iter().find(|t| match i.window {
        Some(w) => t.windows.iter().any(|x| x.id == w),
        None => !t.running() && t.exe.as_deref() == i.exe,
    })
}

type Row<'a> = (&'a Eligible, (u64, bool, usize, usize, u64), bool);

/// **The fold.** `monitor` is the one the widget stands on.
pub fn fold(facts: &Facts, eligible: &[Eligible], s: &Settings, monitor: MonitorId) -> Vec<Task> {
    let on_screen = |m: MonitorId| facts.current.iter().find(|c| c.0 == m).map_or(0, |c| c.1);
    // (window, spatial key, on the workspace on screen); by monitor, then managed by (workspace, column), unmanaged after.
    let mut rows: Vec<Row> = Vec::new();
    for e in eligible {
        let (m, key, cur, always) = match facts.placed.iter().find(|p| p.id == e.id) {
            Some(p) => (p.monitor, (p.monitor.0, false, p.ws, p.col, 0), p.ws == on_screen(p.monitor), false),
            // Not on any workspace: shown wherever its monitor is, but never "current".
            None => (e.monitor, (e.monitor.0, true, 0, 0, e.id.0), false, true),
        };
        let keep = match s.scope {
            Scope::All => true,
            Scope::Monitor => m == monitor,
            Scope::Workspace => m == monitor && (cur || always),
        };
        if keep {
            rows.push((e, key, cur));
        }
    }
    rows.sort_by_key(|r| r.1);
    let mut tasks: Vec<Task> = Vec::new();
    for (e, _, cur) in rows {
        let win = TaskWindow {
            id: e.id,
            title: e.title.clone(),
            minimized: e.minimized,
            managed: facts.placed.iter().any(|p| p.id == e.id),
        };
        match tasks.iter_mut().find(|t| s.group == Group::Program && t.exe == e.exe) {
            Some(t) => {
                t.windows.push(win);
                t.current |= cur;
            }
            None => tasks.push(Task { exe: e.exe.clone(), windows: vec![win], focused: false, current: cur, pinned: false }),
        }
    }
    // Pins first, in pin order: a running program stands in its pin's place (all its tasks, per-window
    // grouping too), one that is not running (or not in this scope) stays as a bare pin.
    let is = |t: &Task, p: &str| t.exe.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(p));
    let mut ordered: Vec<Task> = Vec::new();
    for p in &s.pinned {
        let before = ordered.len();
        ordered.extend(tasks.iter().filter(|t| is(t, p)).cloned().map(|t| Task { pinned: true, ..t }));
        if ordered.len() == before {
            ordered.push(Task { exe: Some(p.clone()), windows: Vec::new(), focused: false, current: false, pinned: true });
        }
    }
    ordered.extend(tasks.into_iter().filter(|t| !s.pinned.iter().any(|p| is(t, p))));
    let mut tasks = ordered;
    let rank = |id: WindowId| facts.recent.iter().position(|r| *r == id).unwrap_or(usize::MAX);
    for t in &mut tasks {
        t.windows.sort_by_key(|w| rank(w.id)); // stable: spatial order among the unranked
        t.focused = t.windows.first().is_some_and(|w| facts.focused == Some(w.id));
    }
    tasks
}

/// A window's `ITaskbarList3` progress state, least urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Prog {
    Indeterminate,
    Normal,
    Paused,
    Error,
}

/// What the shell's taskbar hook knows of one window (or, folded, of a group): its progress and
/// whether it flashes. Never pushed: the painter reads it live.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Live {
    pub progress: Option<(Prog, f32)>,
    pub flash: bool,
}

/// **A group's face**: its most urgent progress (error > paused > normal > indeterminate; the
/// earlier window among equals) and a flash if any window flashes.
pub fn urgent(windows: &[Live]) -> Live {
    let mut out = Live::default();
    for w in windows {
        out.flash |= w.flash;
        if let Some((p, _)) = w.progress {
            if out.progress.is_none_or(|(q, _)| p > q) {
                out.progress = w.progress;
            }
        }
    }
    out
}

/// What a click on a task asks. `Land`, `Restore` and `Minimize` go to the model (a managed window);
/// `Front` is the shell's own, for a window the model does not manage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Land(WindowId),
    Restore(WindowId),
    Minimize(WindowId),
    Front(WindowId),
    /// Start the program at this executable path (a pin that is not running).
    Launch(&'static str),
    /// Another instance of the program of this window, whose executable is the path (a packaged
    /// app is started by its app id, read off the window).
    New(WindowId, &'static str),
}

/// Landing on window `w` (a thumbnail's click): restored if minimized.
pub fn land_on(w: &TaskWindow) -> Request {
    match (w.managed, w.minimized) {
        (false, _) => Request::Front(w.id),
        (true, true) => Request::Restore(w.id),
        (true, false) => Request::Land(w.id),
    }
}

/// A path as a `'static` string, so a request stays `Copy` (the painter's hit spots are). One copy per
/// distinct program ever launched from a Tasks widget, never freed: a few dozen at most.
/// shortcut: leaks one string per program, upgrade when a request can carry an `Rc<str>` (the spots stop being `Copy`).
fn intern(s: &str) -> &'static str {
    static SEEN: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    match seen.iter().find(|x| **x == s) {
        Some(x) => x,
        None => {
            let leaked: &'static str = Box::leak(s.to_owned().into_boxed_str());
            seen.push(leaked);
            leaked
        }
    }
}

/// A middle click: a new instance. A program with no readable identity offers nothing.
pub fn new_instance(t: &Task) -> Option<Request> {
    let exe = intern(t.exe.as_deref()?);
    Some(match t.windows.first() {
        Some(w) => Request::New(w.id, exe),
        None => Request::Launch(exe),
    })
}

/// What a task-menu item asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Choice {
    Close(WindowId),
    CloseAll(Vec<WindowId>),
    Pin(String),
    Unpin(String),
    /// Move this window to the workspace (0-based) of the widget's monitor.
    Move(WindowId, usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub enabled: bool,
    pub choice: Choice,
}

/// **The right-click menu of a task**: `items`, then the «Move to workspace» submenu `moves` (empty for
/// an unmanaged window or a pin that is not running). `labels` are the workspaces' labels as the
/// Workspaces pills write them; `here` is the window's own workspace.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Menu {
    pub items: Vec<Item>,
    pub moves: Vec<Item>,
}

pub fn menu(t: &Task, labels: &[String], here: Option<usize>) -> Menu {
    let item = |label: &str, choice| Item { label: label.into(), enabled: true, choice };
    let mut m = Menu::default();
    if let Some(w) = t.windows.first() {
        m.items.push(item("Close window", Choice::Close(w.id)));
        if t.windows.len() > 1 {
            m.items.push(item("Close all windows", Choice::CloseAll(t.windows.iter().map(|w| w.id).collect())));
        }
        if w.managed {
            m.moves = labels.iter().enumerate().map(|(n, l)| Item { label: l.clone(), enabled: here != Some(n), choice: Choice::Move(w.id, n) }).collect();
        }
    }
    if let Some(exe) = &t.exe {
        m.items.push(match t.pinned {
            true => item("Unpin from Tasks", Choice::Unpin(exe.clone())),
            false => item("Pin to Tasks", Choice::Pin(exe.clone())),
        });
    }
    m
}

/// How far (px) a press travels before it is a drag and not a click.
pub const DRAG_PX: f32 = 4.0;

/// The window a press on a task's (or a thumbnail's) request may carry off: one the model manages.
pub fn draggable(r: Request) -> Option<WindowId> {
    match r {
        Request::Land(w) | Request::Restore(w) | Request::Minimize(w) => Some(w),
        _ => None,
    }
}

/// What letting go of a carried window means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Released {
    /// The press did not travel: the click it always was.
    Click,
    /// Over a pill: the window goes to that workspace (0-based) of that monitor.
    Move { window: WindowId, monitor: MonitorId, workspace: usize },
    /// Let go over nothing that takes it.
    Nothing,
}

/// A press of `window` at `from`, let go at `to` over the pill `over` (monitor, workspace), if any.
pub fn release(window: WindowId, from: (f32, f32), to: (f32, f32), over: Option<(MonitorId, usize)>) -> Released {
    if (to.0 - from.0).abs().max((to.1 - from.1).abs()) <= DRAG_PX {
        return Released::Click;
    }
    over.map_or(Released::Nothing, |(monitor, workspace)| Released::Move { window, monitor, workspace })
}

/// The pins with `exe` added (at the end, once) or removed.
pub fn with_pin(pins: &[String], exe: &str, on: bool) -> Vec<String> {
    let mut out = pins.to_vec();
    out.retain(|p| !(p.eq_ignore_ascii_case(exe) && !on));
    if on && !out.iter().any(|p| p.eq_ignore_ascii_case(exe)) {
        out.push(exe.into());
    }
    out
}

/// A left click on a task: on its last-active window, or a launch for a pin that is not running.
pub fn click(t: &Task) -> Request {
    let Some(w) = t.windows.first() else {
        return Request::Launch(intern(t.exe.as_deref().unwrap_or_default()));
    };
    if w.managed && !w.minimized && t.focused { Request::Minimize(w.id) } else { land_on(w) }
}

/// The wheel over a task: the next (`forward`) or previous window after the last-active one in a stable
/// order (by id, wrapping), so repeated turns visit every window; nothing for a task of one window.
pub fn wheel(t: &Task, forward: bool) -> Option<Request> {
    let n = t.windows.len();
    let mut ring: Vec<&TaskWindow> = t.windows.iter().collect();
    ring.sort_by_key(|w| w.id.0);
    let at = ring.iter().position(|w| w.id == t.windows[0].id)?;
    (n > 1).then(|| land_on(ring[(at + if forward { 1 } else { n - 1 }) % n]))
}
