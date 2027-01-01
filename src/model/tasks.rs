//! **The Tasks widget's fold** (spec shell-taskbar): the windows Explorer's taskbar would list, the
//! model's placement, focus and last-active order, and the widget's settings in; ordered tasks out.
//! Pure: the shell's enumeration is one input, never read here.

use crate::model::bar::Exe;
use crate::model::automation::{Habit, Rules};
use crate::model::ids::{MonitorId, WindowId};
use crate::model::menu::{Cell, Face, Menu, Row};

/// A setting of a few words: what it can be, each as the file spells it; the first is the default.
macro_rules! words {
    ($(#[$doc:meta])* $name:ident { $first:ident = $fw:literal $(, $rest:ident = $rw:literal)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
        pub enum $name {
            #[default]
            $first,
            $($rest),*
        }
        impl $name {
            pub const WORDS: &'static [&'static str] = &[$fw $(, $rw)*];
            pub fn word(self) -> &'static str {
                Self::WORDS[self as usize]
            }
            pub fn parse(s: &str) -> Option<$name> {
                [$name::$first $(, $name::$rest)*].into_iter().find(|g| g.word().eq_ignore_ascii_case(s.trim()))
            }
        }
    };
}

words!(Group { Program = "program", Window = "window" });
words!(Scope { Monitor = "monitor", Workspace = "workspace", All = "all" });
words!(Label { Icon = "icon", IconTitle = "icon-title" });
words!(ProgressStyle { Bar = "bar", Ring = "ring" });
words!(
    /// What a task is drawn as: a tile, Windows 11's short pill under the icon, a dock's bare icons over dots,
    /// a line along the foot.
    Style { Tile = "tile", Windows = "windows", Dock = "dock", Line = "line" }
);
words!(
    /// How a program asks to be looked at.
    Attention { Glow = "glow", Bounce = "bounce", Still = "still" }
);
words!(
    /// What becomes of the task of a minimized window.
    Minimized { Veil = "veil", Small = "small", Hide = "hide" }
);
words!(
    /// Which tasks show their windows when the pointer rests on them; `tools`: every one its tools alone.
    Preview { All = "all", Groups = "groups", None = "none", Tools = "tools" }
);
words!(
    /// A right click; with Shift held it is always the menu.
    OnRight { Menu = "menu", Close = "close", Minimize = "minimize", Mute = "mute" }
);
words!(
    /// Where a tool of a program stands: under the pointer resting on its task, in its menu, in both.
    Where { Both = "both", Hover = "hover", Menu = "menu", Nowhere = "none" }
);

/// **What can be done with a program from its task**, beside its windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Volume,
    Quiet,
    Hush,
    Focus,
    Awake,
    Eco,
    Output,
    Power,
}

impl Tool {
    pub const ALL: [Tool; 8] = [Tool::Volume, Tool::Quiet, Tool::Hush, Tool::Focus, Tool::Awake, Tool::Eco, Tool::Output, Tool::Power];

    /// Its option of the widget ([`crate::model::bar_widgets::OPTIONS`]), and where it stands unless said.
    pub const KEYS: [(&'static str, Where); 8] = [
        ("tool-volume", Where::Both),
        ("tool-quiet", Where::Both),
        ("tool-hush", Where::Both),
        ("tool-focus", Where::Menu),
        ("tool-awake", Where::Menu),
        ("tool-eco", Where::Menu),
        ("tool-output", Where::Menu),
        ("tool-power", Where::Menu),
    ];

    /// The habit it switches.
    pub fn habit(self) -> Option<Habit> {
        match self {
            Tool::Quiet => Some(Habit::Quiet),
            Tool::Hush => Some(Habit::Hush),
            Tool::Focus => Some(Habit::Focus),
            Tool::Awake => Some(Habit::Awake),
            Tool::Eco => Some(Habit::Eco),
            _ => None,
        }
    }

    pub fn icon(self) -> &'static str {
        ["volume_up", "notifications_off", "hearing_disabled", "center_focus_strong", "coffee", "eco", "headphones", "bolt"][self as usize]
    }

    pub fn title(self) -> &'static str {
        [
            "Volume",
            "Do not disturb",
            "Mute in the background",
            "Quiet the rest while in front",
            "Keep the screen on",
            "Save power in the background",
            "Sound goes to",
            "Power mode while it runs",
        ][self as usize]
    }
}
words!(
    /// A click on the task that is in front already.
    OnActive { Minimize = "minimize", Cycle = "cycle", Nothing = "nothing" }
);
words!(
    /// A click on a program with several windows.
    OnGroup { Last = "last", Cycle = "cycle", Panel = "panel" }
);
words!(OnMiddle { New = "new", Close = "close", Minimize = "minimize" });
words!(OnWheel { Cycle = "cycle", Volume = "volume", Nothing = "nothing" });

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
    pub style: Style,
    /// The icon's side, and what is added between two tasks, px.
    pub icon: u32,
    pub spacing: u32,
    /// How large the icon under the pointer grows, percent of itself.
    pub zoom: u32,
    /// Tasks come, go, grow and light up in motion.
    pub lively: bool,
    pub attention: Attention,
    pub minimized: Minimized,
    pub preview: Preview,
    pub on_active: OnActive,
    pub on_group: OnGroup,
    pub on_middle: OnMiddle,
    pub on_wheel: OnWheel,
    pub on_right: OnRight,
    /// A mark on a program that is making a sound.
    pub sound: bool,
    /// Where each of [`Tool::ALL`] stands.
    pub tools: [Where; 8],
}

impl Settings {
    /// The tools under a resting pointer (`hover`), or in the menu.
    pub fn tools(&self, hover: bool) -> impl Iterator<Item = Tool> + '_ {
        let there = move |w: Where| w == Where::Both || w == if hover { Where::Hover } else { Where::Menu };
        Tool::ALL.into_iter().filter(move |t| there(self.tools[*t as usize]))
    }
}

/// The canvas's icon, px.
pub const ICON: u32 = 17;

impl Default for Settings {
    fn default() -> Self {
        Settings {
            group: Group::default(),
            scope: Scope::default(),
            label: Label::default(),
            item_width: None,
            count: true,
            progress: ProgressStyle::default(),
            pinned: Vec::new(),
            style: Style::default(),
            icon: ICON,
            spacing: 0,
            zoom: 100,
            lively: true,
            attention: Attention::default(),
            minimized: Minimized::default(),
            preview: Preview::default(),
            on_active: OnActive::default(),
            on_group: OnGroup::default(),
            on_middle: OnMiddle::default(),
            on_wheel: OnWheel::default(),
            on_right: OnRight::default(),
            sound: true,
            tools: Tool::KEYS.map(|(_, w)| w),
        }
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
    /// What names its panel (its last-active window), when it has windows `p` shows.
    pub fn panel_key(&self, p: Preview) -> Option<u64> {
        let from = match p {
            Preview::All | Preview::Tools => 1,
            Preview::Groups => 2,
            Preview::None => usize::MAX,
        };
        (self.windows.len() >= from).then(|| self.windows[0].id.0)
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

type Standing<'a> = (&'a Eligible, (u64, bool, usize, usize, u64), bool);

/// **The fold.** `monitor` is the one the widget stands on.
pub fn fold(facts: &Facts, eligible: &[Eligible], s: &Settings, monitor: MonitorId) -> Vec<Task> {
    let on_screen = |m: MonitorId| facts.current.iter().find(|c| c.0 == m).map_or(0, |c| c.1);
    // (window, spatial key, on the workspace on screen); by monitor, then managed by (workspace, column), unmanaged after.
    let mut rows: Vec<Standing> = Vec::new();
    for e in eligible.iter().filter(|e| !(e.minimized && s.minimized == Minimized::Hide)) {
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
    Close(WindowId),
    /// The program at this path a step louder (+1) or quieter (-1).
    Louder(&'static str, i8),
    /// The program at this path muted, or heard again.
    Hushed(&'static str),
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
    /// As a click elsewhere would ask it.
    Ask(Request),
    /// The program started once more with an administrator's rights.
    Elevated(String),
    /// Its folder, the file chosen in it.
    Folder(String),
    /// The program of this window is ended, whatever it has not saved.
    End(WindowId),
    /// While this program runs the machine is in this power mode ([`crate::model::automation`]).
    Power(String, Option<u8>),
    /// How loud it is (the slider says how much), and its mute turned over.
    Volume(String),
    Mute(String, bool),
    /// Held so from now on, or no more.
    Hold(String, Habit, bool),
    /// Its sound goes to this output, by its id; `None`: where everyone's does.
    Output(String, Option<String>),
    /// Windows' own page of notifications: what a program shows through Windows is switched there.
    Notifications,
}

/// What a task's menu has to know of its program beside its windows.
#[derive(Clone, Debug, Default)]
pub struct Program {
    /// How loud it is and whether it is muted, where it has a sound.
    pub voice: Option<(u32, bool)>,
    pub rules: Rules,
    /// The outputs there are: id and name; and the one it was sent to by itself.
    pub outputs: Vec<(String, String)>,
    pub output: Option<String>,
}

/// **The right-click menu of a task**: the tools `s` has there, where its window can go, what can be done with
/// the program, and its end. `labels` are the workspaces' labels as the Workspaces pills write them; `here` is
/// the window's own workspace.
pub fn menu(t: &Task, s: &Settings, p: &Program, labels: &[String], here: Option<usize>) -> Menu<Choice> {
    let exe = t.exe.clone().unwrap_or_default();
    let name = crate::model::procs::titled(&exe);
    let title = if name.is_empty() { t.windows.first().map_or(String::new(), |w| w.title.clone()) } else { name };
    let note = match &t.windows[..] {
        [] => "Not running".to_string(),
        [w] => w.title.clone(),
        many => format!("{} windows", many.len()),
    };
    let mut m = Menu::new(Face::Program(exe.clone()), title, note);
    let pin = |m: Menu<Choice>| match (&t.exe, t.pinned) {
        (None, _) => m,
        (Some(e), true) => m.act("keep", "Unpin from Tasks", Choice::Unpin(e.clone())),
        (Some(e), false) => m.act("keep", "Pin to Tasks", Choice::Pin(e.clone())),
    };
    let Some(w) = t.windows.first() else {
        if let Some(r) = new_instance(t) {
            m = m.act("play_arrow", "Open", Choice::Ask(r));
        }
        return pin(m.act("folder", "Open file location", Choice::Folder(exe)));
    };
    if t.exe.is_some() {
        m = tools(m, &exe, s, p).rule();
    }
    if w.managed && !labels.is_empty() {
        let cells = labels.iter().enumerate().map(|(n, l)| Cell {
            icon: "",
            text: (n + 1).to_string(),
            name: l.clone(),
            chosen: here == Some(n),
            enabled: here != Some(n),
            act: Choice::Move(w.id, n),
        });
        m = m.row(Row::Pick { icon: "workspaces", label: "Move to workspace".into(), stay: false, cells: cells.collect() }).rule();
    }
    m = match w.minimized {
        true => m.act("select_window", "Restore", Choice::Ask(land_on(w))),
        false => m.act("remove", "Minimize", Choice::Ask(Request::Minimize(w.id))),
    };
    if let Some(r) = new_instance(t) {
        m = m.act("add", "New window", Choice::Ask(r));
    }
    m = pin(m);
    if t.exe.is_some() {
        let mut more = Menu::new(Face::None, "Program", "")
            .act("shield", "New window as administrator", Choice::Elevated(exe.clone()))
            .act("folder", "Open file location", Choice::Folder(exe.clone()))
            .act("notifications", "Windows notifications", Choice::Notifications);
        if !crate::model::procs::vital(&crate::model::automation::name_of(&exe)) {
            more = more.rule().alarm("bolt", "End task", Choice::End(w.id));
        }
        m = m.more("apps", "Program", "", more);
    }
    m = m.rule().act("close", "Close window", Choice::Close(w.id));
    if t.windows.len() > 1 {
        m = m.act("close", "Close all windows", Choice::CloseAll(t.windows.iter().map(|w| w.id).collect()));
    }
    m
}

/// The tools of the program at `exe`: its sound and its peace in sight, the rest on a page of their own.
fn tools(mut m: Menu<Choice>, exe: &str, s: &Settings, p: &Program) -> Menu<Choice> {
    let mut held = Menu::new(Face::None, "While it runs", "");
    let mut on = 0;
    for tool in s.tools(false) {
        match (tool, tool.habit()) {
            (Tool::Volume, _) => {
                if let Some((level, muted)) = p.voice {
                    let icon = if muted { "volume_off" } else { tool.icon() };
                    m = m.level(icon, tool.title(), level, Some((muted, Choice::Mute(exe.into(), !muted))), Choice::Volume(exe.into()));
                }
            }
            (Tool::Output, _) if p.voice.is_some() && p.outputs.len() > 1 => {
                let own = p.outputs.iter().find(|o| p.output.as_ref() == Some(&o.0));
                let page = p.outputs.iter().fold(
                    Menu::new(Face::None, tool.title(), "").tick("public", "Where everything goes", own.is_none(), Choice::Output(exe.into(), None)).rule(),
                    |m, (id, name)| m.tick(tool.icon(), name.clone(), own.is_some_and(|o| o.0 == *id), Choice::Output(exe.into(), Some(id.clone()))),
                );
                m = m.more(tool.icon(), tool.title(), own.map_or(String::new(), |o| o.1.clone()), page);
            }
            (Tool::Power, _) => {
                let now = p.rules.rule_of(exe);
                let cell = |icon, name: &str, mode| Cell { icon, text: String::new(), name: name.into(), chosen: mode == now, enabled: true, act: Choice::Power(exe.into(), mode) };
                let cells = vec![cell("block", "As it is", None), cell("eco", "Best efficiency", Some(0)), cell("balance", "Balanced", Some(1)), cell("rocket_launch", "Best performance", Some(2))];
                on += now.is_some() as usize;
                held = held.row(Row::Pick { icon: tool.icon(), label: tool.title().into(), stay: true, cells });
            }
            (_, Some(h)) => {
                let is = p.rules.has(exe, h);
                let act = Choice::Hold(exe.into(), h, !is);
                if matches!(h, Habit::Quiet | Habit::Hush) {
                    m = m.switch(tool.icon(), tool.title(), is, act);
                } else {
                    on += is as usize;
                    held = held.switch(tool.icon(), tool.title(), is, act);
                }
            }
            _ => {}
        }
    }
    m.more("schedule", "While it runs", if on > 0 { format!("{on} on") } else { String::new() }, held)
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

/// A turn of the wheel over a task as `s` has it.
pub fn turned(t: &Task, s: &Settings, up: bool) -> Option<Request> {
    match s.on_wheel {
        OnWheel::Cycle => wheel(t, !up),
        OnWheel::Volume => t.exe.as_deref().filter(|_| t.running()).map(|e| Request::Louder(intern(e), if up { 1 } else { -1 })),
        OnWheel::Nothing => None,
    }
}

/// A left click as `s` has it; `None`: it opens the task's panel.
pub fn press(t: &Task, s: &Settings) -> Option<Request> {
    let front = t.focused && !t.windows.first().is_none_or(|w| w.minimized);
    match (t.windows.len() > 1, front) {
        (true, _) if s.on_group == OnGroup::Panel => None,
        (true, true) if s.on_group == OnGroup::Cycle || s.on_active == OnActive::Cycle => wheel(t, true),
        (_, true) if s.on_active == OnActive::Nothing => Some(land_on(&t.windows[0])),
        _ => Some(click(t)),
    }
}

/// A middle click as `s` has it.
pub fn middle(t: &Task, s: &Settings) -> Option<Request> {
    match (s.on_middle, t.windows.first()) {
        (OnMiddle::Close, Some(w)) => Some(Request::Close(w.id)),
        (OnMiddle::Minimize, Some(w)) => Some(Request::Minimize(w.id)),
        _ => new_instance(t),
    }
}

/// A right click as `s` has it; `None`: its menu (`shift`: always).
pub fn right(t: &Task, s: &Settings, shift: bool) -> Option<Request> {
    let w = t.windows.first().filter(|_| !shift)?;
    match s.on_right {
        OnRight::Menu => None,
        OnRight::Close => Some(Request::Close(w.id)),
        OnRight::Minimize => Some(if w.minimized { land_on(w) } else { Request::Minimize(w.id) }),
        OnRight::Mute => t.exe.as_deref().map(|e| Request::Hushed(intern(e))),
    }
}

/// The pins with `exe` standing where `before` does (`None`: last), pinned if it was not.
pub fn pin_before(pins: &[String], exe: &str, before: Option<&str>) -> Vec<String> {
    let mut out = with_pin(pins, exe, false);
    let at = before.and_then(|b| out.iter().position(|p| p.eq_ignore_ascii_case(b))).unwrap_or(out.len());
    out.insert(at, exe.into());
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    fn task(n: u64, focused: bool) -> Task {
        let windows = (1..=n).map(|i| TaskWindow { id: WindowId(i), title: format!("w{i}"), minimized: false, managed: true }).collect();
        Task { exe: Some("a.exe".into()), windows, focused, current: true, pinned: false }
    }

    #[test]
    fn a_click_does_what_the_settings_say() {
        let s = Settings::default();
        assert_eq!(press(&task(1, true), &s), Some(Request::Minimize(WindowId(1))));
        assert_eq!(press(&task(2, true), &s), Some(Request::Minimize(WindowId(1))));
        let still = Settings { on_active: OnActive::Nothing, ..s.clone() };
        assert_eq!(press(&task(1, true), &still), Some(Request::Land(WindowId(1))));
        let round = Settings { on_active: OnActive::Cycle, ..s.clone() };
        assert_eq!(press(&task(2, true), &round), Some(Request::Land(WindowId(2))));
        assert_eq!(press(&task(1, true), &round), Some(Request::Minimize(WindowId(1))), "one window has no next one");
        let panel = Settings { on_group: OnGroup::Panel, ..s.clone() };
        assert_eq!((press(&task(2, false), &panel), press(&task(1, false), &panel)), (None, Some(Request::Land(WindowId(1)))));
        // A minimized one in front is brought back whatever a click on the active one does.
        let mut away = task(1, true);
        away.windows[0].minimized = true;
        assert_eq!(press(&away, &still), Some(Request::Restore(WindowId(1))));
    }

    #[test]
    fn the_middle_button_and_the_wheel_do_what_the_settings_say() {
        let s = Settings { on_middle: OnMiddle::Close, on_wheel: OnWheel::Volume, ..Default::default() };
        assert_eq!(middle(&task(1, false), &s), Some(Request::Close(WindowId(1))));
        assert_eq!(turned(&task(1, false), &s, false), Some(Request::Louder("a.exe", -1)));
        let pin = Task { windows: Vec::new(), ..task(1, false) };
        assert_eq!(middle(&pin, &s), Some(Request::Launch("a.exe")), "a pin that does not run starts");
        assert_eq!(turned(&pin, &s, true), None);
    }

    #[test]
    fn a_right_click_does_what_the_settings_say_and_shift_is_always_the_menu() {
        let s = Settings { on_right: OnRight::Close, ..Default::default() };
        assert_eq!((right(&task(1, false), &s, false), right(&task(1, false), &s, true)), (Some(Request::Close(WindowId(1))), None));
        assert_eq!(right(&task(1, false), &Settings::default(), false), None);
        assert_eq!(right(&task(1, false), &Settings { on_right: OnRight::Mute, ..s.clone() }, false), Some(Request::Hushed("a.exe")));
        assert_eq!(right(&Task { windows: Vec::new(), ..task(1, false) }, &s, false), None, "a pin has nothing to close");
    }

    #[test]
    fn the_shell_of_windows_is_not_offered_to_be_ended() {
        let offers = |exe: &str| format!("{:?}", menu(&Task { exe: Some(exe.into()), ..task(1, false) }, &Settings::default(), &Program::default(), &[], None)).contains("End(");
        assert!(offers("C:\\x\\a.exe"));
        assert!(!offers("C:\\Windows\\Explorer.EXE") && !offers("C:\\Windows\\System32\\ApplicationFrameHost.exe"));
    }

    #[test]
    fn a_task_dropped_on_another_stands_before_it_pinned() {
        let pins = ["a.exe".to_string(), "b.exe".into(), "c.exe".into()];
        assert_eq!(pin_before(&pins, "c.exe", Some("A.exe")), ["c.exe", "a.exe", "b.exe"]);
        assert_eq!(pin_before(&pins, "d.exe", Some("b.exe")), ["a.exe", "d.exe", "b.exe", "c.exe"]);
        assert_eq!(pin_before(&pins, "a.exe", None), ["b.exe", "c.exe", "a.exe"]);
    }
}
