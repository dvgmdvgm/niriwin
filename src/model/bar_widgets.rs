//! **The bar's widgets** (ADR 0008): what stands on a monitor's bar, in which zone, in what
//! order, on which monitors, and what each mouse button and the wheel do on it.
//!
//! `[bar] widgets = [ { kind = "workspaces", zone = "left" }, ... ]` is one key - one inline
//! array - so the surgical writer replaces it whole and the order of the list is the order
//! on the bar. A file without the key gets [`default_widgets`], which is the bar exactly as
//! it was before widgets existed.
//!
//! Every readout a widget shows is formatted here, pure, including the one shape a source
//! that failed or hung takes: dashes of the same width in the quiet ink ([`Reading`]).

use crate::model::actions::Action;
use std::collections::BTreeMap;

use crate::model::bar_style::{self, BarStyle, Colours, Preset, Tint, TokenVal};
use crate::model::config::ShelfButton;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Zone {
    Left,
    Center,
    Right,
}

pub const ZONES: [Zone; 3] = [Zone::Left, Zone::Center, Zone::Right];
pub const ZONE_WORDS: [&str; 3] = ["left", "center", "right"];

impl Zone {
    pub fn word(self) -> &'static str {
        ZONE_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Zone> {
        match s.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Zone::Left),
            "center" | "centre" => Some(Zone::Center),
            "right" => Some(Zone::Right),
            _ => None,
        }
    }
}

/// Every kind of widget there is. The first five are the bar as it was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The workspace pills, with their columns.
    Workspaces,
    /// The floating windows of the workspace on screen.
    Floats,
    /// The floating layer's indicator.
    Layer,
    /// The deafness glyph; present only while the program cannot hear the keyboard.
    Deaf,
    /// The shelf's button and count.
    Shelf,
    /// The clock; its panel is the calendar.
    Clock,
    /// The media session (SMTC): title, artist, play/pause; its panel has the controls.
    Media,
    /// CPU, RAM, network; its panel adds the battery.
    Sysmon,
    /// The keyboard layout of the foreground window; its panel lists the installed ones.
    Keyboard,
    /// Volume, network, Bluetooth and battery glyphs; its panel is the quick settings.
    QuickSettings,
    /// NiriWin's own actions: overview, animations, presets, configurator, reload.
    Actions,
    /// Lock, sleep, restart, sign out - each asks again before it acts.
    Power,
    /// A button that starts a program or a command from the config.
    Custom,
    /// The frame's logo.
    Logo,
    /// The focused window's title.
    FocusedTitle,
    /// The notification area's icons, hosted by us.
    Tray,
    /// The frame's status pill.
    Status,
    /// The programs running on the desktop, in the shell's look; a click lands on one.
    Tasks,
    /// The sky outside and its temperature; a click opens the dashboard.
    Weather,
    /// A button that opens the dashboard.
    Dashboard,
    /// The bell and how many messages wait; a click opens the dashboard.
    Notifications,
}

pub const KINDS: [Kind; 21] = [
    Kind::Workspaces,
    Kind::Floats,
    Kind::Layer,
    Kind::Deaf,
    Kind::Shelf,
    Kind::Clock,
    Kind::Media,
    Kind::Sysmon,
    Kind::Keyboard,
    Kind::QuickSettings,
    Kind::Actions,
    Kind::Power,
    Kind::Custom,
    Kind::Logo,
    Kind::FocusedTitle,
    Kind::Tray,
    Kind::Status,
    Kind::Tasks,
    Kind::Weather,
    Kind::Dashboard,
    Kind::Notifications,
];

pub const KIND_WORDS: [&str; 21] = [
    "workspaces", "floats", "layer", "deaf", "shelf", "clock", "media", "sysmon", "keyboard", "quick-settings", "actions",
    "power", "custom", "logo", "title", "tray", "status", "tasks", "weather", "dashboard", "notifications",
];

impl Kind {
    pub fn word(self) -> &'static str {
        KIND_WORDS[KINDS.iter().position(|k| *k == self).unwrap_or(0)]
    }
    pub fn parse(s: &str) -> Option<Kind> {
        let s = s.trim().to_ascii_lowercase();
        KIND_WORDS.iter().position(|w| *w == s).map(|i| KINDS[i])
    }
    /// The name a person reads in the configurator.
    pub fn title(self) -> &'static str {
        match self {
            Kind::Workspaces => "Workspaces",
            Kind::Floats => "Floating windows",
            Kind::Layer => "Floating layer",
            Kind::Deaf => "Deafness",
            Kind::Shelf => "Shelf",
            Kind::Clock => "Clock",
            Kind::Media => "Media",
            Kind::Sysmon => "System monitor",
            Kind::Keyboard => "Keyboard layout",
            Kind::QuickSettings => "Quick settings",
            Kind::Actions => "NiriWin actions",
            Kind::Power => "Power",
            Kind::Custom => "Custom button",
            Kind::Logo => "Logo",
            Kind::FocusedTitle => "Window title",
            Kind::Tray => "Tray",
            Kind::Status => "Status",
            Kind::Tasks => "Tasks",
            Kind::Weather => "Weather",
            Kind::Dashboard => "Dashboard button",
            Kind::Notifications => "Notifications",
        }
    }
    /// What it is, in a line for the builder's library.
    pub fn about(self) -> &'static str {
        match self {
            Kind::Workspaces => "The workspaces of this monitor and the programs on each.",
            Kind::Floats => "The floating windows of the workspace on screen.",
            Kind::Layer => "Whether floating windows stand over the strip or under it.",
            Kind::Deaf => "A warning that the program in front keeps the keyboard to itself.",
            Kind::Shelf => "The shelf's button and how much lies on it.",
            Kind::Clock => "The time; its panel is the calendar.",
            Kind::Media => "What is playing, with play and pause.",
            Kind::Sysmon => "Processor, memory and network.",
            Kind::Keyboard => "The keyboard layout in use.",
            Kind::QuickSettings => "Volume, network, Bluetooth and battery with their switches.",
            Kind::Actions => "NiriWin's own actions in a panel.",
            Kind::Power => "Lock, sleep, restart, sign out.",
            Kind::Custom => "A button that starts a program or a command.",
            Kind::Logo => "Opens the launcher.",
            Kind::FocusedTitle => "The title of the window in front.",
            Kind::Tray => "The notification area's icons.",
            Kind::Status => "Network, Bluetooth and battery, each with a panel of its own.",
            Kind::Tasks => "Running programs and pinned ones, as a taskbar or a dock.",
            Kind::Weather => "The sky outside and its temperature.",
            Kind::Dashboard => "Opens the dashboard.",
            Kind::Notifications => "The messages that wait.",
        }
    }
    /// When it shows nothing on the desktop though it is placed; empty: never. The builder says it on the
    /// widget's card, so what is not to be seen can still be found and taken away.
    pub fn hidden_when(self) -> &'static str {
        match self {
            Kind::Tasks => "Empty until a window opens or is pinned.",
            Kind::Floats => "Empty until a window floats.",
            Kind::Deaf => "Shows only while the keyboard is taken.",
            Kind::Shelf => "Shows only while the shelf is on.",
            Kind::Media => "Hides while nothing plays.",
            Kind::Tray => "As many icons as programs in the tray.",
            _ => "",
        }
    }
    /// The library's shelf it lies on, an index into [`SHELVES`].
    pub fn shelf(self) -> usize {
        match self {
            Kind::Workspaces | Kind::Tasks | Kind::Floats | Kind::Layer | Kind::FocusedTitle | Kind::Shelf => 0,
            Kind::Clock | Kind::Weather | Kind::Media | Kind::Sysmon | Kind::Notifications | Kind::Deaf => 1,
            Kind::Tray | Kind::Status | Kind::QuickSettings | Kind::Keyboard => 2,
            Kind::Logo | Kind::Dashboard | Kind::Actions | Kind::Power | Kind::Custom => 3,
        }
    }
    /// The panel a plain left click opens, if this kind has one.
    pub fn panel(self) -> Option<Panel> {
        match self {
            Kind::Clock => Some(Panel::Calendar),
            Kind::Media => Some(Panel::Media),
            Kind::Sysmon => Some(Panel::Sysmon),
            Kind::Keyboard => Some(Panel::Keyboard),
            Kind::QuickSettings => Some(Panel::QuickSettings),
            Kind::Actions => Some(Panel::Actions),
            Kind::Power => Some(Panel::Power),
            Kind::Tray => Some(Panel::Tray),
            Kind::Status => Some(Panel::Network),
            Kind::FocusedTitle => Some(Panel::ActiveWindow),
            // One per group of several windows; the painter's task spot names which.
            Kind::Tasks => Some(Panel::Group(0)),
            _ => None,
        }
    }
}

/// The shelves of the builder's library, in the order they stand there.
pub const SHELVES: [&str; 4] = ["Windows", "Information", "System", "Buttons"];

/// The panels that grow out of the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    QuickSettings,
    Media,
    Calendar,
    Sysmon,
    Keyboard,
    Actions,
    Power,
    /// The tray's curtain: its mode and a row per icon.
    Tray,
    /// One tray icon's own menu, by the tray host's key.
    TrayMenu(u64),
    Network,
    Bluetooth,
    Battery,
    /// The focused window: its title, program and a live picture.
    ActiveWindow,
    /// A Tasks group's window thumbnails, by its last-active window.
    Group(u64),
}

/// The popout item of a Tasks group's panel: this bit, then the window's id.
pub const GROUP_ITEM: u64 = 1 << 62;

impl Panel {
    /// Which popout content a drawer shows for this panel (an opaque id [`crate::model::drawers`] keeps);
    /// the seven older panels are drawers of their own and have none.
    pub fn popout_item(self) -> Option<u64> {
        match self {
            Panel::ActiveWindow => Some(1),
            Panel::Network => Some(2),
            Panel::Bluetooth => Some(3),
            Panel::Battery => Some(4),
            Panel::Tray => Some(6),
            Panel::TrayMenu(key) => Some(0x1000_0000 ^ key),
            Panel::Group(key) => Some(GROUP_ITEM | key),
            _ => None,
        }
    }
}

/// Which input a binding answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
    WheelUp,
    WheelDown,
}

pub const BUTTONS: [Button; 5] = [Button::Left, Button::Right, Button::Middle, Button::WheelUp, Button::WheelDown];
pub const BUTTON_WORDS: [&str; 5] = ["left", "right", "middle", "wheel-up", "wheel-down"];

impl Button {
    pub fn word(self) -> &'static str {
        BUTTON_WORDS[self as usize]
    }
    pub fn title(self) -> &'static str {
        ["Left click", "Right click", "Middle click", "Wheel up", "Wheel down"][self as usize]
    }
}

/// Which monitors a widget stands on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Monitors {
    All,
    Primary,
    /// Monitor keys or device names, as `[[workspace]] open-on-output` takes them.
    Named(Vec<String>),
}

impl Monitors {
    pub fn spelled(&self) -> String {
        match self {
            Monitors::All => "all".into(),
            Monitors::Primary => "primary".into(),
            Monitors::Named(v) => v.join(", "),
        }
    }
    pub fn parse(s: &str) -> Monitors {
        match s.trim().to_ascii_lowercase().as_str() {
            "" | "all" => Monitors::All,
            "primary" => Monitors::Primary,
            _ => Monitors::Named(s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()),
        }
    }
    /// Whether a monitor - its key, its device name, whether it is the primary - is one of these.
    pub fn includes(&self, key: &str, device: &str, primary: bool) -> bool {
        match self {
            Monitors::All => true,
            Monitors::Primary => primary,
            Monitors::Named(v) => v.iter().any(|n| crate::model::config::same_key(n, key) || n.eq_ignore_ascii_case(device)),
        }
    }
}

/// One widget as the config holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    pub kind: Kind,
    /// The edge of the shell it stands on; the top one is the bar.
    pub edge: crate::model::shell_config::Side,
    pub zone: Zone,
    pub enabled: bool,
    pub monitors: Monitors,
    /// One Action per input, `None` for the widget's own behaviour (its panel, a landing).
    pub on: [Option<Action>; 5],
    /// A custom button's text; empty shows the icon alone.
    pub label: String,
    /// A custom button's glyph, as one character of the system icon font or any text.
    pub icon: String,
    /// What a custom button starts: a program and its arguments, as a command line.
    pub command: String,
    /// **This widget's own tokens** (ADR 0012): sparse, only names in [`OVERRIDABLE`]; everything
    /// else is the shell's. `look = { active = "fill" }` in the file.
    pub look: BTreeMap<&'static str, TokenVal>,
    /// Workspaces only: how many workspaces its pill shows; `None` is [`DEFAULT_WORKSPACES`].
    pub workspaces: Option<u32>,
    /// Tray only: which icons it shows; `None` is all of them.
    pub tray_mode: Option<crate::model::tray_place::Mode>,
    /// When its panel opens; `None` is the kind's own ([`Kind::default_open`]).
    pub open: Option<Open>,
    /// Tasks only: one task per program or per window, and which windows it lists; `None` is the default.
    pub group: Option<crate::model::tasks::Group>,
    pub scope: Option<crate::model::tasks::Scope>,
    pub item_width: Option<u32>,
    pub count: Option<bool>,
    pub progress: Option<crate::model::tasks::ProgressStyle>,
    /// Tasks only: the pinned programs (executable paths), in order.
    pub pinned: Vec<String>,
    /// The options of its kind ([`OPTIONS`]) that have no field above, where they differ from the kind's own.
    pub set: BTreeMap<&'static str, String>,
}

/// How an option of a widget is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Choice(&'static [&'static str]),
    Switch,
    /// From, to, the unit.
    Number(u32, u32, &'static str),
}

/// **One option of one kind of widget**: its key in the file, what the inspector says of it, how it is asked
/// for and what it is unless said. A new option of a kind is one row here (and what draws it).
#[derive(Clone, Copy, Debug)]
pub struct Opt {
    pub kind: Kind,
    pub key: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub ask: Ask,
    pub default: &'static str,
}

/// On which workspaces something shows.
pub const WHERE: [&str; 3] = ["all", "active", "none"];

const fn opt(kind: Kind, key: &'static str, label: &'static str, note: &'static str, ask: Ask, default: &'static str) -> Opt {
    Opt { kind, key, label, note, ask, default }
}

/// Where a tool of a task stands.
const TOOL: &[&str] = crate::model::tasks::Where::WORDS;

pub const OPTIONS: &[Opt] = &[
    opt(Kind::Workspaces, "names", "Names", "On which workspaces the name stands beside the number.", Ask::Choice(&WHERE), "all"),
    opt(Kind::Workspaces, "icons", "Program icons", "On which workspaces the icons of their programs stand.", Ask::Choice(&WHERE), "all"),
    opt(Kind::Workspaces, "workspaces", "Workspaces shown", "How many at once; the page with the active one is shown.", Ask::Number(1, 10, ""), "5"),
    opt(Kind::Clock, "date", "Date", "The day of the week and the date before the time.", Ask::Switch, "false"),
    opt(Kind::Media, "cover", "Cover", "The picture of what is playing.", Ask::Switch, "false"),
    opt(Kind::Media, "text", "Text", "The artist and the title, the title alone, or neither.", Ask::Choice(&["all", "title", "none"]), "all"),
    opt(Kind::Sysmon, "cpu", "Processor", "The processor's load.", Ask::Switch, "true"),
    opt(Kind::Sysmon, "ram", "Memory", "How full the memory is.", Ask::Switch, "true"),
    opt(Kind::Sysmon, "net", "Network", "How fast something comes in.", Ask::Switch, "true"),
    opt(Kind::Weather, "text", "Description", "The weather in words after the temperature.", Ask::Switch, "false"),
    opt(Kind::Logo, "text", "Name", "The word Programs beside the icon.", Ask::Switch, "false"),
    opt(Kind::Dashboard, "text", "Name", "The word Dashboard beside the icon.", Ask::Switch, "false"),
    opt(Kind::Tray, "tray-mode", "Tray icons", "Which icons this tray shows.", Ask::Choice(&crate::model::tray_place::MODES), "all"),
    opt(Kind::Tasks, "label", "Label", "The program's icon alone, or the window's title with it.", Ask::Choice(crate::model::tasks::Label::WORDS), "icon"),
    opt(Kind::Tasks, "group", "One task per", "The windows of a program together, or each by itself.", Ask::Choice(crate::model::tasks::Group::WORDS), "program"),
    opt(Kind::Tasks, "scope", "Windows of", "This workspace, this monitor, or all of them.", Ask::Choice(crate::model::tasks::Scope::WORDS), "monitor"),
    opt(Kind::Tasks, "count", "Count", "How many windows a task holds.", Ask::Switch, "true"),
    opt(Kind::Tasks, "progress", "Progress", "A bar at the foot or a ring round the icon.", Ask::Choice(crate::model::tasks::ProgressStyle::WORDS), "bar"),
    opt(Kind::Tasks, "item-width", "Task width", "How wide a task with a title is.", Ask::Number(60, 400, "px"), "160"),
    opt(Kind::Tasks, "style", "Style", "Tiles, Windows' pill under the icon, a dock's icons over dots, or a line along the foot.", Ask::Choice(crate::model::tasks::Style::WORDS), "tile"),
    opt(Kind::Tasks, "icon-size", "Icon size", "The side of an icon; no larger than the band holds.", Ask::Number(12, 48, "px"), "17"),
    opt(Kind::Tasks, "spacing", "Spacing", "What is added between two tasks.", Ask::Number(0, 24, "px"), "0"),
    opt(Kind::Tasks, "zoom", "Grow under the pointer", "How large the icon under the pointer grows, its neighbours a little.", Ask::Number(100, 200, "%"), "100"),
    opt(Kind::Tasks, "lively", "Motion", "Tasks come, go and light up in motion.", Ask::Switch, "true"),
    opt(Kind::Tasks, "attention", "Asks for you", "How a program that wants you says so.", Ask::Choice(crate::model::tasks::Attention::WORDS), "glow"),
    opt(Kind::Tasks, "minimized", "Minimized", "A minimized window's task: dimmed, small, or not there.", Ask::Choice(crate::model::tasks::Minimized::WORDS), "veil"),
    opt(Kind::Tasks, "sound", "Sound mark", "A mark on a program that is making a sound.", Ask::Switch, "true"),
    opt(Kind::Tasks, "preview", "Window previews", "What a resting pointer shows: the windows of every task live, of programs with several, nothing, or the program's tools alone.", Ask::Choice(crate::model::tasks::Preview::WORDS), "all"),
    opt(Kind::Tasks, "on-right", "Right click", "Its menu, or at once: close it, minimize it, mute the program. With Shift it is always the menu.", Ask::Choice(crate::model::tasks::OnRight::WORDS), "menu"),
    opt(Kind::Tasks, "on-active", "Click on the active one", "Minimize it, go to its next window, or leave it.", Ask::Choice(crate::model::tasks::OnActive::WORDS), "minimize"),
    opt(Kind::Tasks, "on-group", "Click on several windows", "The last one used, each in turn, or their previews to choose from.", Ask::Choice(crate::model::tasks::OnGroup::WORDS), "last"),
    opt(Kind::Tasks, "on-middle", "Middle click", "A new window, close it, or minimize it.", Ask::Choice(crate::model::tasks::OnMiddle::WORDS), "new"),
    opt(Kind::Tasks, "on-wheel", "Wheel", "Its windows in turn, how loud the program is, or nothing.", Ask::Choice(crate::model::tasks::OnWheel::WORDS), "cycle"),
    opt(Kind::Tasks, "tool-volume", "Volume", "The program's own slider: under a resting pointer, in the menu, in both.", Ask::Choice(TOOL), "both"),
    opt(Kind::Tasks, "tool-quiet", "Do not disturb", "No flashing on its task and no messages from its tray icon.", Ask::Choice(TOOL), "both"),
    opt(Kind::Tasks, "tool-hush", "Mute in the background", "The program is heard only while it is in front.", Ask::Choice(TOOL), "both"),
    opt(Kind::Tasks, "tool-focus", "Quiet the rest", "Windows' Do not disturb is on while the program is in front.", Ask::Choice(TOOL), "menu"),
    opt(Kind::Tasks, "tool-awake", "Keep the screen on", "The screen does not go dark while the program runs.", Ask::Choice(TOOL), "menu"),
    opt(Kind::Tasks, "tool-eco", "Save power", "The program keeps off the fast cores while it is not in front.", Ask::Choice(TOOL), "menu"),
    opt(Kind::Tasks, "tool-output", "Sound goes to", "An output of the program's own.", Ask::Choice(&["menu", "none"]), "menu"),
    opt(Kind::Tasks, "tool-power", "Power mode", "The mode the machine is in while the program runs.", Ask::Choice(&["menu", "none"]), "menu"),
];

/// The options `kind` has, in the inspector's order.
pub fn options(kind: Kind) -> impl Iterator<Item = &'static Opt> {
    OPTIONS.iter().filter(move |o| o.kind == kind)
}

/// **When a widget's panel opens**: while the pointer rests on the widget, or on a click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    Hover,
    Click,
}

pub const OPEN_WORDS: [&str; 2] = ["hover", "click"];

impl Open {
    pub fn word(self) -> &'static str {
        OPEN_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Open> {
        [Open::Hover, Open::Click].into_iter().find(|o| o.word().eq_ignore_ascii_case(s.trim()))
    }
}

impl Kind {
    /// How this kind's panel opens when the file does not say: the tray's popout on hover, the rest on a click.
    pub fn default_open(self) -> Open {
        if matches!(self, Kind::Tray | Kind::Tasks) { Open::Hover } else { Open::Click }
    }
}

/// How many workspaces a Workspaces widget without a count of its own shows.
pub const DEFAULT_WORKSPACES: u32 = 5;

/// The tokens a widget may override: what it draws, never its band's form or background.
pub const OVERRIDABLE: [&str; 10] =
    ["active", "inactive-fill", "pill-radius", "font", "font-size", "icons", "lowercase", "foreground", "accent", "muted"];

/// Whether the token `name` says anything of a widget of `kind`: two of them are about workspaces alone.
pub fn takes(kind: Kind, name: &str) -> bool {
    kind == Kind::Workspaces || !matches!(name, "active" | "inactive-fill")
}

/// **A widget's resolved look**: the shell's tokens (preset already folded in) with the widget's
/// overrides on top. Every painter draws a widget from this and nothing else.
pub fn look_of(shell: &BarStyle, w: &Widget) -> BarStyle {
    let mut s = shell.clone();
    for (name, v) in &w.look {
        if let Some(t) = bar_style::token(name) {
            (t.set)(&mut s, v);
        }
    }
    s
}

/// The colours a widget paints with: `base` (the shell's, resolved against the palette) where it
/// takes the shell's ink, accent and quiet ink, and its own tint where it overrides them. `pal` is
/// the live palette and `wallpaper` the accent made from the desktop picture.
pub fn colours_of(base: Colours, shell: &BarStyle, look: &BarStyle, pal: &crate::model::config::Palette, wallpaper: Option<u32>) -> Colours {
    let pick = |own: Tint, theirs: Tint, now: u32, role: u32| if own == theirs { now } else { own.resolve(role, wallpaper) };
    let mut c = base;
    c.foreground = pick(look.foreground, shell.foreground, base.foreground, pal.foreground);
    c.accent = pick(look.accent, shell.accent, base.accent, pal.accent);
    c.muted = pick(look.muted, shell.muted, base.muted, pal.secondary());
    c.on_accent = bar_style::on(c.accent, c.background, c.foreground);
    c
}

impl Widget {
    pub fn new(kind: Kind, zone: Zone) -> Widget {
        Widget {
            kind,
            edge: Default::default(),
            zone,
            enabled: true,
            monitors: Monitors::All,
            on: [None; 5],
            label: String::new(),
            icon: String::new(),
            command: String::new(),
            look: BTreeMap::new(),
            workspaces: None,
            tray_mode: None,
            open: None,
            group: None,
            scope: None,
            item_width: None,
            count: None,
            progress: None,
            pinned: Vec::new(),
            set: BTreeMap::new(),
        }
    }

    /// What option `key` of this widget is now, as its control has it; empty: it has no such option.
    pub fn option(&self, key: &str) -> String {
        let Some(o) = options(self.kind).find(|o| o.key == key) else { return String::new() };
        let own = match key {
            "workspaces" => self.workspaces.map(|n| n.to_string()),
            "tray-mode" => self.tray_mode.map(|m| m.word().to_string()),
            "label" => Some(self.label.clone()).filter(|l| !l.is_empty()),
            "group" => self.group.map(|g| g.word().to_string()),
            "scope" => self.scope.map(|g| g.word().to_string()),
            "count" => self.count.map(|b| b.to_string()),
            "progress" => self.progress.map(|g| g.word().to_string()),
            "item-width" => self.item_width.map(|n| n.to_string()),
            k => self.set.get(k).cloned(),
        };
        own.unwrap_or_else(|| o.default.to_string())
    }

    /// Sets option `key` from what its control sent; `false`, and nothing changed: not an option of this kind,
    /// or not a value it takes.
    pub fn set_option(&mut self, key: &str, value: &str) -> bool {
        use crate::model::tasks as t;
        let Some(o) = options(self.kind).find(|o| o.key == key) else { return false };
        let v = value.trim();
        let v = match o.ask {
            Ask::Choice(words) => match words.iter().find(|w| w.eq_ignore_ascii_case(v)) {
                Some(w) => w.to_string(),
                None => return false,
            },
            Ask::Switch => match v.parse::<bool>() {
                Ok(b) => b.to_string(),
                Err(_) => return false,
            },
            Ask::Number(lo, hi, _) => match v.parse::<f64>() {
                Ok(n) if n >= f64::from(lo) && n <= f64::from(hi) => (n.round() as u32).to_string(),
                _ => return false,
            },
        };
        match key {
            "workspaces" => self.workspaces = v.parse().ok(),
            "tray-mode" => self.tray_mode = crate::model::tray_place::Mode::parse(&v),
            "label" => self.label = v,
            "group" => self.group = t::Group::parse(&v),
            "scope" => self.scope = t::Scope::parse(&v),
            "count" => self.count = v.parse().ok(),
            "progress" => self.progress = t::ProgressStyle::parse(&v),
            "item-width" => self.item_width = v.parse().ok(),
            _ if v == o.default => {
                self.set.remove(o.key);
            }
            _ => {
                self.set.insert(o.key, v);
            }
        }
        true
    }

    /// Whether the switch `key` is on.
    pub fn on_off(&self, key: &str) -> bool {
        self.option(key) == "true"
    }

    /// Whether what option `key` asks about ([`WHERE`]) shows on a workspace that is active or not.
    pub fn shows_on(&self, key: &str, active: bool) -> bool {
        match self.option(key).as_str() {
            "none" => false,
            "active" => active,
            _ => true,
        }
    }

    pub fn open_mode(&self) -> Open {
        self.open.unwrap_or_else(|| self.kind.default_open())
    }
    /// Overrides back to the shell's.
    pub fn reset_look(&mut self) {
        self.look.clear();
    }
    /// A Workspaces widget's shown count; `false` for another kind or a count out of range.
    pub fn set_count(&mut self, n: u32) -> bool {
        let ok = self.kind == Kind::Workspaces && crate::model::frame_config::in_range(f64::from(n), crate::model::frame_config::WORKSPACES);
        if ok {
            self.workspaces = Some(n);
        }
        ok
    }
    /// A Tray widget's mode; `false` for another kind.
    pub fn set_tray_mode(&mut self, m: crate::model::tray_place::Mode) -> bool {
        let ok = self.kind == Kind::Tray;
        if ok {
            self.tray_mode = Some(m);
        }
        ok
    }
    /// A Tasks widget's settings; its `label` is `icon` (empty) or `icon-title`.
    pub fn task_settings(&self) -> crate::model::tasks::Settings {
        use crate::model::tasks as t;
        let word = |k: &str| self.set.get(k).map_or("", String::as_str);
        let number = |k: &str, unset: u32| word(k).parse().unwrap_or(unset);
        t::Settings {
            style: t::Style::parse(word("style")).unwrap_or_default(),
            icon: number("icon-size", t::ICON),
            spacing: number("spacing", 0),
            zoom: number("zoom", 100),
            lively: word("lively") != "false",
            attention: t::Attention::parse(word("attention")).unwrap_or_default(),
            minimized: t::Minimized::parse(word("minimized")).unwrap_or_default(),
            preview: t::Preview::parse(word("preview")).unwrap_or_default(),
            on_active: t::OnActive::parse(word("on-active")).unwrap_or_default(),
            on_group: t::OnGroup::parse(word("on-group")).unwrap_or_default(),
            on_middle: t::OnMiddle::parse(word("on-middle")).unwrap_or_default(),
            on_wheel: t::OnWheel::parse(word("on-wheel")).unwrap_or_default(),
            on_right: t::OnRight::parse(word("on-right")).unwrap_or_default(),
            sound: word("sound") != "false",
            tools: t::Tool::KEYS.map(|(k, unset)| t::Where::parse(word(k)).unwrap_or(unset)),
            group: self.group.unwrap_or_default(),
            scope: self.scope.unwrap_or_default(),
            label: crate::model::tasks::Label::parse(&self.label).unwrap_or_default(),
            item_width: self.item_width,
            count: self.count.unwrap_or(true),
            progress: self.progress.unwrap_or_default(),
            pinned: self.pinned.clone(),
        }
    }
    pub fn action(&self, b: Button) -> Option<Action> {
        self.on[b as usize]
    }

    /// The widget as one inline table, only the fields that differ from a fresh one.
    pub fn spelled(&self) -> String {
        self.spelled_in(None)
    }

    /// As [`Widget::spelled`], writing an override only where it differs from `shell`'s token.
    pub fn spelled_in(&self, shell: Option<&BarStyle>) -> String {
        let mut parts = vec![format!("kind = \"{}\"", self.kind.word()), format!("zone = \"{}\"", self.zone.word())];
        if self.edge != Default::default() {
            parts.push(format!("edge = \"{}\"", self.edge.word()));
        }
        if let Some(n) = self.workspaces {
            parts.push(format!("workspaces = {n}"));
        }
        if let Some(m) = self.tray_mode {
            parts.push(format!("tray-mode = \"{}\"", m.word()));
        }
        if let Some(g) = self.group {
            parts.push(format!("group = \"{}\"", g.word()));
        }
        if let Some(c) = self.scope {
            parts.push(format!("scope = \"{}\"", c.word()));
        }
        if let Some(n) = self.item_width {
            parts.push(format!("item-width = {n}"));
        }
        if let Some(c) = self.count {
            parts.push(format!("count = {c}"));
        }
        if let Some(p) = self.progress {
            parts.push(format!("progress = \"{}\"", p.word()));
        }
        if !self.pinned.is_empty() {
            let list: Vec<String> = self.pinned.iter().map(|p| crate::model::config::spell_string(p)).collect();
            parts.push(format!("pinned = [{}]", list.join(", ")));
        }
        if let Some(o) = self.open {
            parts.push(format!("open = \"{}\"", o.word()));
        }
        if !self.enabled {
            parts.push("enabled = false".into());
        }
        if self.monitors != Monitors::All {
            parts.push(format!("monitors = {}", crate::model::config::spell_string(&self.monitors.spelled())));
        }
        for b in BUTTONS {
            if let Some(a) = self.on[b as usize] {
                parts.push(format!("{} = {}", b.word(), crate::model::config::spell_string(&spell_action(a))));
            }
        }
        for (k, v) in &self.set {
            let words = options(self.kind).any(|o| o.key == *k && matches!(o.ask, Ask::Choice(_)));
            parts.push(format!("{k} = {}", if words { crate::model::config::spell_string(v) } else { v.clone() }));
        }
        for (k, v) in [("label", &self.label), ("icon", &self.icon), ("command", &self.command)] {
            if !v.is_empty() {
                parts.push(format!("{k} = {}", crate::model::config::spell_string(v)));
            }
        }
        let own: Vec<String> = self
            .look
            .iter()
            .filter(|(n, v)| shell.map_or(true, |s| bar_style::token(n).map_or(true, |t| (t.get)(s) != **v)))
            .map(|(n, v)| format!("{n} = {}", v.spelled()))
            .collect();
        if !own.is_empty() {
            parts.push(format!("look = {{ {} }}", own.join(", ")));
        }
        format!("{{ {} }}", parts.join(", "))
    }
}

/// An action as the widget's field spells it: the verb, and its 1-based index if it takes one.
pub fn spell_action(a: Action) -> String {
    use crate::model::actions::Action as A;
    let index = match a {
        A::FocusWorkspace(n) | A::FocusColumn(n) | A::FocusMonitor(n) | A::MoveWindowToWorkspace(n) | A::MoveColumnToWorkspace(n) => {
            Some(n + 1)
        }
        _ => None,
    };
    match index {
        Some(n) => format!("{} {n}", a.as_str()),
        None => a.as_str().to_string(),
    }
}

/// `"toggle-overview"`, or `"focus-workspace 3"`. `None` for anything the vocabulary lacks.
pub fn parse_action(s: &str) -> Option<Action> {
    let mut it = s.split_whitespace();
    let verb = it.next()?;
    let index = match it.next() {
        Some(n) => Some(n.parse::<u8>().ok()?),
        None => None,
    };
    if it.next().is_some() {
        return None;
    }
    Action::from_name(verb, index)
}

/// Every name an input may be bound to, in the configurator's order: the widget's own
/// behaviour first (spelled as an empty string), then the whole action vocabulary.
pub fn action_choices() -> Vec<String> {
    std::iter::once(String::new())
        .chain(crate::model::actions::vocabulary().map(|(name, arity)| if arity == 0 { name.to_string() } else { format!("{name} 1") }))
        .collect()
}

/// The field names one widget table takes, in the configurator's order - what the parity
/// test walks.
pub const FIELDS: [&str; 14] =
    ["kind", "zone", "edge", "open", "enabled", "monitors", "left", "right", "middle", "wheel-up", "wheel-down", "label", "icon", "command"];

/// One widget table read. Unknown fields and values of the wrong shape are named in
/// `bad` and stepped over, the file's policy everywhere; a table without a known `kind`
/// is no widget at all.
pub fn read_widget(t: &dyn toml_edit::TableLike, bad: &mut Vec<String>) -> Option<Widget> {
    let kind = t.get("kind").and_then(|v| v.as_str()).and_then(Kind::parse);
    let Some(kind) = kind else {
        bad.push("kind".into());
        return None;
    };
    let mut w = Widget::new(kind, Zone::Right);
    for (key, item) in t.iter() {
        let s = item.as_str();
        let ok = match key {
            "kind" => true,
            "zone" => s.and_then(Zone::parse).map(|z| w.zone = z).is_some(),
            "edge" => s.and_then(crate::model::shell_config::Side::parse).map(|e| w.edge = e).is_some(),
            "enabled" => item.as_bool().map(|b| w.enabled = b).is_some(),
            // Retired (the scheme look is gone, Amber draws every widget): read, never kept or written.
            "variant" => s.is_some(),
            // A kind's own setting on a widget of another kind is an error, never ignored silently.
            "workspaces" => item.as_integer().and_then(|n| u32::try_from(n).ok()).is_some_and(|n| w.set_count(n)),
            "tray-mode" => s.and_then(crate::model::tray_place::Mode::parse).is_some_and(|m| w.set_tray_mode(m)),
            // The Tasks kind's own settings; its `label` is read below, checked against its two words.
            "group" => w.kind == Kind::Tasks && s.and_then(crate::model::tasks::Group::parse).map(|g| w.group = Some(g)).is_some(),
            "scope" => w.kind == Kind::Tasks && s.and_then(crate::model::tasks::Scope::parse).map(|c| w.scope = Some(c)).is_some(),
            "item-width" => w.kind == Kind::Tasks && item.as_integer().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0).map(|n| w.item_width = Some(n)).is_some(),
            "count" => w.kind == Kind::Tasks && item.as_bool().map(|b| w.count = Some(b)).is_some(),
            "progress" => w.kind == Kind::Tasks && s.and_then(crate::model::tasks::ProgressStyle::parse).map(|p| w.progress = Some(p)).is_some(),
            "pinned" => {
                let list: Option<Vec<String>> = item.as_array().and_then(|a| a.iter().map(|v| v.as_str().map(String::from)).collect());
                w.kind == Kind::Tasks && list.map(|l| w.pinned = l).is_some()
            }
            "open" => s.and_then(Open::parse).map(|o| w.open = Some(o)).is_some(),
            "monitors" => s.map(|s| w.monitors = Monitors::parse(s)).is_some(),
            "label" => s.filter(|s| w.kind != Kind::Tasks || crate::model::tasks::Label::parse(s).is_some()).map(|s| w.label = s.to_string()).is_some(),
            "icon" => s.map(|s| w.icon = s.to_string()).is_some(),
            "command" => s.map(|s| w.command = s.to_string()).is_some(),
            "look" => match item.as_table_like() {
                Some(t) => {
                    for (name, v) in t.iter() {
                        let token = bar_style::token(name).filter(|t| OVERRIDABLE.contains(&t.name));
                        let val = token.zip(v.as_value()).and_then(|(t, v)| {
                            let mut scratch = BarStyle::default();
                            bar_style::read_token(t, &mut scratch, v).then(|| (t.name, (t.get)(&scratch)))
                        });
                        match val {
                            Some((n, v)) => {
                                w.look.insert(n, v);
                            }
                            None => bad.push(format!("look.{name}")),
                        }
                    }
                    true
                }
                None => false,
            },
            // An option with no field of its own, spelled as its kind of value is.
            other if options(kind).any(|o| o.key == other) => match (s, item.as_bool(), item.as_integer()) {
                (Some(s), ..) => w.set_option(other, s),
                (_, Some(b), _) => w.set_option(other, &b.to_string()),
                (_, _, Some(n)) => w.set_option(other, &n.to_string()),
                _ => false,
            },
            other => match BUTTON_WORDS.iter().position(|b| *b == other) {
                Some(i) => match s.map(str::trim) {
                    Some("") => {
                        w.on[i] = None;
                        true
                    }
                    Some(s) => parse_action(s).map(|a| w.on[i] = Some(a)).is_some(),
                    None => false,
                },
                None => false,
            },
        };
        if !ok {
            bad.push(key.to_string());
        }
    }
    Some(w)
}

/// **The bar as it was** before widgets existed, which is what a file without the key gets:
/// the pills on the left; the floats, the deafness glyph, the layer indicator and the clock
/// on the right; and the shelf where `[shelf] button` puts it.
pub fn default_widgets(shelf: ShelfButton) -> Vec<Widget> {
    let mut v = vec![Widget::new(Kind::Workspaces, Zone::Left)];
    if shelf == ShelfButton::Workspaces {
        v.push(Widget::new(Kind::Shelf, Zone::Left));
    }
    if shelf == ShelfButton::Centre {
        v.push(Widget::new(Kind::Shelf, Zone::Center));
    }
    v.extend([Widget::new(Kind::Floats, Zone::Right), Widget::new(Kind::Deaf, Zone::Right), Widget::new(Kind::Layer, Zone::Right)]);
    if shelf == ShelfButton::Right {
        v.push(Widget::new(Kind::Shelf, Zone::Right));
    }
    v.push(Widget::new(Kind::Clock, Zone::Right));
    v
}

/// **The Frame layout's starting widgets**: the top band as the bar was, less the workspace
/// indicator, which stands once, on the left band with the rest of the left bar.
pub fn frame_default_widgets(shelf: ShelfButton) -> Vec<Widget> {
    use crate::model::shell_config::Side;
    use Kind::*;
    use Zone::*;
    let mut v: Vec<Widget> = default_widgets(shelf).into_iter().filter(|w| w.kind != Workspaces).collect();
    v.extend([(Logo, Left), (Workspaces, Left), (FocusedTitle, Center), (Tray, Right), (Clock, Right), (Status, Right), (Power, Right)].map(|(k, z)| {
        let mut w = Widget::new(k, z);
        w.edge = Side::Left;
        w
    }));
    v
}

/// **A board's own arrangement** - every widget the canvas draws, where it draws it. The
/// configurator applies it with one button; a preset alone never moves a widget.
pub fn board_layout(p: Preset) -> Vec<Widget> {
    use Kind::*;
    use Zone::*;
    let w = |k, z| Widget::new(k, z);
    match p {
        Preset::Amber => vec![
            w(Actions, Left),
            w(Workspaces, Left),
            w(Floats, Left),
            w(Shelf, Left),
            w(Media, Center),
            w(Sysmon, Right),
            w(Keyboard, Right),
            w(QuickSettings, Right),
            w(Power, Right),
            w(Deaf, Right),
            w(Layer, Right),
            w(Clock, Right),
        ],
    }
}

/// The widgets one monitor shows, in zone order (left, centre, right) and list order
/// within a zone. A disabled widget and one meant for other monitors are not there.
pub fn on_monitor<'a>(widgets: &'a [Widget], key: &str, device: &str, primary: bool) -> Vec<&'a Widget> {
    let mut out: Vec<&Widget> =
        widgets.iter().filter(|w| w.enabled && w.monitors.includes(key, device, primary)).collect();
    out.sort_by_key(|w| w.zone); // stable: list order holds inside a zone
    out
}

/// One widget moved, as the configurator's drag or its arrow buttons ask: to `zone`,
/// before the widget now at `before` (an index into the whole list), or at the zone's end.
pub fn moved(widgets: &[Widget], from: usize, zone: Zone, before: Option<usize>) -> Vec<Widget> {
    let mut v = widgets.to_vec();
    if from >= v.len() {
        return v;
    }
    let mut w = v.remove(from);
    w.zone = zone;
    let at = match before {
        Some(b) if b != from => {
            let b = if b > from { b - 1 } else { b };
            b.min(v.len())
        }
        _ => v.iter().rposition(|x| x.zone <= zone).map_or(0, |i| i + 1),
    };
    v.insert(at, w);
    v
}

/// The label each widget field wears in the configurator, in [`FIELDS`] order - one control
/// per field, which is what the parity test looks for.
pub const FIELD_LABELS: [&str; 14] = [
    "Widget kind", "Zone", "Edge", "Panel opens on", "Enabled", "Monitors", "Left click", "Right click", "Middle click", "Wheel up", "Wheel down",
    "Label", "Icon", "Command",
];

/// **One field of one widget, set from the text a control holds** - the configurator's whole
/// widget editor goes through here. `None` when the value is not one the field takes, and the
/// list is then left as it was.
pub fn edit_field(list: &[Widget], index: usize, field: &str, value: &str) -> Option<Vec<Widget>> {
    let mut v = list.to_vec();
    let w = v.get_mut(index)?;
    match field {
        "kind" => {
            w.kind = Kind::parse(value)?;
            w.set.clear();
        }
        "zone" => w.zone = Zone::parse(value)?,
        "edge" => w.edge = crate::model::shell_config::Side::parse(value)?,
        "open" => w.open = Some(Open::parse(value)?),
        "enabled" => w.enabled = value.parse().ok()?,
        "monitors" => w.monitors = Monitors::parse(value),
        "label" => w.label = value.to_string(),
        "icon" => w.icon = value.to_string(),
        "command" => w.command = value.to_string(),
        b => {
            let i = BUTTON_WORDS.iter().position(|x| *x == b)?;
            w.on[i] = match value.trim() {
                "" => None,
                a => Some(parse_action(a)?),
            };
        }
    }
    Some(v)
}

/// A new widget of `kind` at the end of `zone`.
pub fn added(list: &[Widget], kind: Kind, zone: Zone) -> Vec<Widget> {
    let mut v = list.to_vec();
    let at = v.iter().rposition(|w| w.zone <= zone).map_or(0, |i| i + 1);
    v.insert(at, Widget::new(kind, zone));
    v
}

/// The list without the widget at `index`.
pub fn removed(list: &[Widget], index: usize) -> Vec<Widget> {
    let mut v = list.to_vec();
    if index < v.len() {
        v.remove(index);
    }
    v
}

// --------------------------------------------------------------------------- readouts

/// What one source said last: a value, or nothing - failed, timed out, not on this
/// machine. "Nothing" is drawn as dashes the width of a real value, in the quiet ink.
#[derive(Clone, Debug, PartialEq)]
pub enum Reading {
    Value(String),
    NoData,
}

/// The text a no-data readout shows in place of `template`: one em dash, or - on the
/// monospaced board, where every character is a column - the template with each digit
/// turned into a hyphen (`--%`). The shell keeps the template's width either way, so the
/// widget does not jump when data comes back.
pub fn dashes(template: &str, mono: bool) -> String {
    if mono {
        // The first word only - a unit after it would read as part of the dashes.
        let word = template.split_whitespace().next().unwrap_or(template);
        word.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { '-' } else { c }).collect()
    } else {
        "\u{2014}".into()
    }
}

/// A percentage, rounded, as the system monitor shows it.
pub fn percent(v: Option<f32>) -> Reading {
    match v {
        Some(p) if p.is_finite() => Reading::Value(format!("{}%", p.clamp(0.0, 100.0).round() as u32)),
        _ => Reading::NoData,
    }
}

/// Bytes a second as a person reads them: `840 B/s`, `84 KB/s`, `1.2 MB/s`.
pub fn rate(bytes_per_s: Option<f64>) -> Reading {
    let Some(b) = bytes_per_s.filter(|b| b.is_finite() && *b >= 0.0) else { return Reading::NoData };
    let (v, unit) = if b >= 1024.0 * 1024.0 {
        (b / 1024.0 / 1024.0, "MB/s")
    } else if b >= 1024.0 {
        (b / 1024.0, "KB/s")
    } else {
        (b, "B/s")
    };
    Reading::Value(if v < 10.0 && unit != "B/s" { format!("{v:.1} {unit}") } else { format!("{} {unit}", v.round() as u64) })
}

/// The quick settings header: `Battery 82% · 3 h 40 min`, or `Battery 82%` while charging
/// or when the system cannot say. `None` on a machine with no battery.
pub fn battery_line(percent: Option<u8>, minutes_left: Option<u32>) -> Option<String> {
    let p = percent?;
    Some(match minutes_left {
        Some(m) => format!("Battery {p}% \u{b7} {} h {} min", m / 60, m % 60),
        None => format!("Battery {p}%"),
    })
}

/// The days of one month as a calendar grid draws them: six rows of seven, Monday first,
/// each `(day, in_this_month)`. `first_weekday` is 0 for Monday ... 6 for Sunday.
pub fn month_grid(days_in_month: u32, first_weekday: u32, days_in_previous: u32) -> Vec<(u32, bool)> {
    let lead = first_weekday % 7;
    let mut out = Vec::with_capacity(42);
    for i in 0..lead {
        out.push((days_in_previous - lead + 1 + i, false));
    }
    for d in 1..=days_in_month {
        out.push((d, true));
    }
    let mut next = 1;
    while out.len() < 42 {
        out.push((next, false));
        next += 1;
    }
    out
}

/// Days in a month of the Gregorian calendar.
pub fn days_in(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// The weekday of a date, 0 for Monday (Sakamoto's method).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sunday0 = (y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + day as i32).rem_euclid(7) as u32;
    (sunday0 + 6) % 7
}

/// The two clicks a power verb takes: the first arms it and says so, a second within the
/// window acts. Anything else disarms. Pure, so the panel's confirmation is a test.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Confirm {
    armed: Option<(u8, u64)>,
}

/// How long an armed power verb waits for its second click.
pub const CONFIRM_MS: u64 = 4000;

impl Confirm {
    pub const fn new() -> Confirm {
        Confirm { armed: None }
    }

    /// A click on verb `which` at `now`: `true` means act.
    pub fn press(&mut self, which: u8, now: u64) -> bool {
        match self.armed {
            Some((w, at)) if w == which && now.saturating_sub(at) <= CONFIRM_MS => {
                self.armed = None;
                true
            }
            _ => {
                self.armed = Some((which, now));
                false
            }
        }
    }
    /// The verb waiting for its second click, if its window is still open.
    pub fn armed(&self, now: u64) -> Option<u8> {
        self.armed.filter(|(_, at)| now.saturating_sub(*at) <= CONFIRM_MS).map(|(w, _)| w)
    }
    pub fn disarm(&mut self) {
        self.armed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_list_is_the_bar_as_it_was_for_every_shelf_place() {
        let kinds = |v: &[Widget]| v.iter().map(|w| (w.kind, w.zone)).collect::<Vec<_>>();
        use Kind::*;
        use Zone::*;
        assert_eq!(
            kinds(&default_widgets(ShelfButton::Right)),
            vec![(Workspaces, Left), (Floats, Right), (Deaf, Right), (Layer, Right), (Shelf, Right), (Clock, Right)]
        );
        assert_eq!(kinds(&default_widgets(ShelfButton::Workspaces))[..2], [(Workspaces, Left), (Shelf, Left)]);
        assert!(kinds(&default_widgets(ShelfButton::Centre)).contains(&(Shelf, Center)));
    }

    #[test]
    fn a_widget_round_trips_through_its_inline_table() {
        let mut w = Widget::new(Kind::Custom, Zone::Center);
        w.enabled = false;
        w.monitors = Monitors::Named(vec!["SAM LC27 H4Z".into(), "\\\\.\\DISPLAY2".into()]);
        w.on[Button::Middle as usize] = Some(Action::ToggleOverview);
        w.on[Button::WheelUp as usize] = Some(Action::FocusWorkspace(2));
        w.label = "Term \"x\"".into();
        w.icon = "\u{E756}".into();
        w.command = "wt.exe -p \"PowerShell\"".into();
        let text = format!("widgets = [ {} ]", w.spelled());
        let doc: toml_edit::DocumentMut = text.parse().expect("valid toml");
        let arr = doc["widgets"].as_array().unwrap();
        let t = arr.get(0).unwrap().as_inline_table().unwrap();
        let mut bad = vec![];
        assert_eq!(read_widget(t, &mut bad), Some(w));
        assert!(bad.is_empty());
    }

    #[test]
    fn a_widget_names_what_it_cannot_read_and_keeps_the_rest() {
        let doc: toml_edit::DocumentMut =
            "w = { kind = \"clock\", zone = \"middle\", left = \"fly\", colour = 3, right = \"toggle-overview\" }".parse().unwrap();
        let mut bad = vec![];
        let w = read_widget(doc["w"].as_inline_table().unwrap(), &mut bad).unwrap();
        assert_eq!(w.kind, Kind::Clock);
        assert_eq!(w.action(Button::Right), Some(Action::ToggleOverview));
        assert_eq!(w.action(Button::Left), None);
        bad.sort();
        assert_eq!(bad, vec!["colour", "left", "zone"]);
        let doc: toml_edit::DocumentMut = "w = { zone = \"left\" }".parse().unwrap();
        assert_eq!(read_widget(doc["w"].as_inline_table().unwrap(), &mut vec![]), None);
    }

    #[test]
    fn a_monitor_list_picks_its_monitors_by_key_or_device() {
        let m = Monitors::parse("SAM LC27 H4Z, \\\\.\\DISPLAY2");
        assert!(m.includes("sam lc27 h4z", "\\\\.\\DISPLAY1", false));
        assert!(m.includes("other", "\\\\.\\display2", false));
        assert!(!m.includes("other", "\\\\.\\DISPLAY3", true));
        assert!(Monitors::Primary.includes("x", "y", true));
        assert!(!Monitors::Primary.includes("x", "y", false));
        assert_eq!(Monitors::parse(" "), Monitors::All);
    }

    #[test]
    fn a_monitor_shows_its_widgets_by_zone_then_list_order() {
        let mut v = vec![
            Widget::new(Kind::Clock, Zone::Right),
            Widget::new(Kind::Media, Zone::Center),
            Widget::new(Kind::Workspaces, Zone::Left),
            Widget::new(Kind::Power, Zone::Right),
        ];
        v[3].monitors = Monitors::Primary;
        let seen = |p| on_monitor(&v, "k", "d", p).iter().map(|w| w.kind).collect::<Vec<_>>();
        assert_eq!(seen(true), vec![Kind::Workspaces, Kind::Media, Kind::Clock, Kind::Power]);
        assert_eq!(seen(false), vec![Kind::Workspaces, Kind::Media, Kind::Clock]);
        let mut v2 = v.clone();
        v2[1].enabled = false;
        assert!(!on_monitor(&v2, "k", "d", true).iter().any(|w| w.kind == Kind::Media));
    }

    #[test]
    fn moving_a_widget_changes_its_zone_and_its_place() {
        let v = default_widgets(ShelfButton::Right);
        // The clock to the left zone, at its end.
        let m = moved(&v, 5, Zone::Left, None);
        assert_eq!(m[1].kind, Kind::Clock);
        assert_eq!(m[1].zone, Zone::Left);
        // The layer indicator before the floats.
        let m = moved(&v, 3, Zone::Right, Some(1));
        assert_eq!(m.iter().map(|w| w.kind).collect::<Vec<_>>()[1..3], [Kind::Layer, Kind::Floats]);
        assert_eq!(moved(&v, 99, Zone::Left, None), v);
    }

    #[test]
    fn every_board_layout_holds_every_widget_the_old_bar_had() {
        for p in crate::model::bar_style::PRESETS {
            let kinds: Vec<Kind> = board_layout(p).iter().map(|w| w.kind).collect();
            for k in [Kind::Workspaces, Kind::Floats, Kind::Layer, Kind::Deaf, Kind::Shelf, Kind::Clock] {
                assert!(kinds.contains(&k), "{p:?} lost {k:?}");
            }
        }
    }

    #[test]
    fn readouts_and_their_no_data_shape() {
        assert_eq!(percent(Some(12.4)), Reading::Value("12%".into()));
        assert_eq!(percent(None), Reading::NoData);
        assert_eq!(percent(Some(f32::NAN)), Reading::NoData);
        assert_eq!(rate(Some(1.2 * 1024.0 * 1024.0)), Reading::Value("1.2 MB/s".into()));
        assert_eq!(rate(Some(84.0 * 1024.0)), Reading::Value("84 KB/s".into()));
        assert_eq!(rate(Some(512.0)), Reading::Value("512 B/s".into()));
        assert_eq!(rate(None), Reading::NoData);
        assert_eq!(battery_line(Some(82), Some(220)).as_deref(), Some("Battery 82% \u{b7} 3 h 40 min"));
        assert_eq!(battery_line(Some(82), None).as_deref(), Some("Battery 82%"));
        assert_eq!(battery_line(None, Some(5)), None);
        assert_eq!(dashes("12%", false), "\u{2014}");
        assert_eq!(dashes("12%", true), "--%", "the mono board's own spelling");
        assert_eq!(dashes("999 KB/s", true), "---");
    }

    #[test]
    fn a_month_is_six_weeks_monday_first() {
        assert_eq!(weekday(2026, 11, 16), 0, "16 November 2026 is a Monday");
        assert_eq!(weekday(2024, 2, 29), 3, "a leap day, Thursday");
        assert_eq!(days_in(2024, 2), 29);
        assert_eq!(days_in(2100, 2), 28);
        let g = month_grid(30, weekday(2026, 11, 1), 31);
        assert_eq!(g.len(), 42);
        assert_eq!(g[6], (1, true), "1 November 2026 is a Sunday");
        assert_eq!(g[0], (26, false));
        assert_eq!(g.iter().filter(|(_, m)| *m).count(), 30);
    }

    #[test]
    fn a_power_verb_acts_only_on_its_second_click_in_time() {
        let mut c = Confirm::default();
        assert!(!c.press(2, 1000), "the first click arms");
        assert_eq!(c.armed(1500), Some(2));
        assert!(c.press(2, 2000), "the second acts");
        assert_eq!(c.armed(2000), None);
        assert!(!c.press(1, 0));
        assert!(!c.press(2, 100), "another verb re-arms instead of acting");
        assert!(!c.press(2, 100 + CONFIRM_MS + 1), "too late arms again");
        assert_eq!(c.armed(100 + 2 * CONFIRM_MS + 2), None);
    }

    #[test]
    fn the_editor_sets_every_field_and_refuses_what_a_field_does_not_take() {
        let v = default_widgets(ShelfButton::Right);
        assert_eq!(FIELDS.len(), FIELD_LABELS.len());
        let e = |f: &str, val: &str| edit_field(&v, 5, f, val);
        assert_eq!(e("zone", "center").unwrap()[5].zone, Zone::Center);
        assert!(!e("enabled", "false").unwrap()[5].enabled);
        assert_eq!(e("monitors", "primary").unwrap()[5].monitors, Monitors::Primary);
        assert_eq!(e("wheel-up", "focus-workspace 2").unwrap()[5].action(Button::WheelUp), Some(Action::FocusWorkspace(1)));
        assert_eq!(e("left", "").unwrap()[5].action(Button::Left), None);
        assert_eq!(e("kind", "power").unwrap()[5].kind, Kind::Power);
        assert_eq!(e("command", "wt.exe").unwrap()[5].command, "wt.exe");
        assert_eq!(e("zone", "up"), None);
        assert_eq!(e("left", "fly"), None);
        assert_eq!(e("colour", "x"), None);
        assert_eq!(edit_field(&v, 99, "zone", "left"), None);
        let a = added(&v, Kind::Media, Zone::Center);
        assert_eq!(a.len(), v.len() + 1);
        assert_eq!(a.iter().find(|w| w.kind == Kind::Media).unwrap().zone, Zone::Center);
        assert_eq!(on_monitor(&a, "", "", true).iter().position(|w| w.kind == Kind::Media), Some(1));
        assert_eq!(removed(&a, 0)[0].kind, Kind::Media);
    }

    #[test]
    fn an_action_is_spelled_with_its_index_from_one() {
        assert_eq!(spell_action(Action::FocusWorkspace(2)), "focus-workspace 3");
        assert_eq!(parse_action("focus-workspace 3"), Some(Action::FocusWorkspace(2)));
        assert_eq!(parse_action("toggle-overview"), Some(Action::ToggleOverview));
        assert_eq!(parse_action("toggle-overview 2"), None);
        assert_eq!(parse_action("nope"), None);
        assert_eq!(action_choices()[0], "");
        for c in action_choices().iter().skip(1) {
            assert!(parse_action(c).is_some(), "{c}");
        }
    }
}
