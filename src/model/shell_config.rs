//! **The shell's one settings shape** (ADR 0011, `.scratch/unified-shell/spec.md`, Model → Shell
//! settings): four edges (off / rim / band, an optional thickness, a widget list),
//! the drawers (a switch, an edge and a zone each). Pure.
//!
//! The file keeps its old spellings - `[bar]`, `[frame]` - and reads the retired `[shell] kind`,
//! `[shell] style` and `[shell.layouts.<kind>]` into the one form (never written back):
//!
//! ```toml
//! [shell]
//! dashboard = true          # a drawer's switch (launcher, session, osd, notifications, utilities)
//! dashboard-edge = "top"    # and its edge
//! [shell.left]              # top | left | right | bottom
//! state = "band"            # off | rim | band
//! thickness = 60            # logical pixels; absent: the style's own
//! auto-hide = true          # away until the pointer reaches the edge (ADR 0023); absent: false
//! widgets = [ { kind = "clock", zone = "right" } ]
//! ```
//!
//! **Precedence**, lowest first: the default shell, the old `[bar]` / `[frame]` keys, the
//! new keys. [`resolve`] folds them and the shell reads the result. What the file said is kept apart
//! ([`ShellFile`]) so a save writes only what the owner changed.

use toml_edit::{Item, TableLike};

use crate::model::bar_style::{self, BarStyle, Preset};
use crate::model::actions::Action;
use crate::model::bar_widgets::{self, Button, Widget};
use crate::model::config::Config;
use crate::model::skin::Skin;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    #[default]
    Top,
    Left,
    Right,
    Bottom,
}

pub const SIDES: [Side; 4] = [Side::Top, Side::Left, Side::Right, Side::Bottom];
pub const SIDE_WORDS: [&str; 4] = ["top", "left", "right", "bottom"];

impl Side {
    pub fn word(self) -> &'static str {
        SIDE_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Side> {
        SIDES.into_iter().find(|x| x.word().eq_ignore_ascii_case(s.trim()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeState {
    Off,
    /// A thin band of the frame, no widgets.
    Rim,
    Band,
}

pub const STATE_WORDS: [&str; 3] = ["off", "rim", "band"];

impl EdgeState {
    pub fn word(self) -> &'static str {
        STATE_WORDS[self as usize]
    }
    pub fn is_on(self) -> bool {
        self != EdgeState::Off
    }
    pub fn parse(s: &str) -> Option<EdgeState> {
        [EdgeState::Off, EdgeState::Rim, EdgeState::Band].into_iter().find(|x| x.word().eq_ignore_ascii_case(s.trim()))
    }
}

/// The drawers that have a switch in the file, in [`DRAWER_EDGES`] order. (The bar's panels and
/// the shelf become drawers in later tickets.)
pub const DRAWERS_KINDS: [crate::model::drawers::Kind; 6] = {
    use crate::model::drawers::Kind::*;
    [Dashboard, Launcher, Session, Osd, Notifications, Utilities]
};
/// Which drawers open by hovering their edge (the rest open by key or event, so a trigger means nothing to them).
pub const HOVERS: [bool; 6] = [true, false, false, true, false, true];
pub const DRAWERS: [&str; 6] = ["dashboard", "launcher", "session", "osd", "notifications", "utilities"];
/// Where each drawer comes out unless the file says.
pub const DRAWER_EDGES: [Side; 6] = [Side::Top, Side::Bottom, Side::Right, Side::Right, Side::Right, Side::Bottom];

/// Legal edge thickness, logical pixels.
pub const THICKNESS: (f32, f32) = (0.0, 120.0);
/// The left edge's band and a rim, logical px, where the file gives no thickness.
pub const BAR_WIDTH_DEFAULT: f64 = 60.0;
pub const RIM_DEFAULT: f64 = 10.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Edge {
    pub state: EdgeState,
    /// `None`: the style's own.
    pub thickness: Option<f64>,
    /// Away until the pointer reaches the edge (ADR 0023). Off, the edge has nothing to hide: [`Edge::hides`].
    pub auto_hide: bool,
    pub widgets: Vec<Widget>,
    /// Per zone ([`bar_widgets::ZONES`] order), per button ([`bar_widgets::BUTTONS`] order): what
    /// the zone does where no widget answers. The default is today's wheel ([`default_zones`]).
    pub zones: ZoneBindings,
}

impl Edge {
    /// Whether the edge is on and hides itself: it takes no space then.
    pub fn hides(&self) -> bool {
        self.auto_hide && self.state.is_on()
    }
}

/// An edge's zone bindings: zone, then button.
pub type ZoneBindings = [[Option<Action>; 5]; 3];

/// What the file said of one zone binding: absent (the default), or an action or none (`""`).
pub type ZoneSaid = [[Option<Option<Action>>; 5]; 3];

/// **The defaults reproduce today's wheel**: top and left edges' zones turn the volume, bottom
/// and right the brightness; no button has a default.
pub fn default_zones(side: Side) -> ZoneBindings {
    let (up, down) = match side {
        Side::Top | Side::Left => (Action::VolumeUp, Action::VolumeDown),
        Side::Bottom | Side::Right => (Action::BrightnessUp, Action::BrightnessDown),
    };
    let mut z = ZoneBindings::default();
    for zone in &mut z {
        zone[Button::WheelUp as usize] = Some(up);
        zone[Button::WheelDown as usize] = Some(down);
    }
    z
}

/// Where along its edge the pointer opens a hover drawer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trigger {
    /// The drawer's own extent along the edge at rest.
    #[default]
    Span,
    /// The drawer's zone of the edge.
    Zone,
    /// The whole edge.
    Edge,
    /// A pixel area (`<drawer>-trigger-area`).
    Area,
}

pub const TRIGGER_WORDS: [&str; 4] = ["span", "zone", "edge", "area"];

impl Trigger {
    pub fn word(self) -> &'static str {
        TRIGGER_WORDS[self as usize]
    }
    pub fn parse(s: &str) -> Option<Trigger> {
        [Trigger::Span, Trigger::Zone, Trigger::Edge, Trigger::Area].into_iter().find(|x| x.word().eq_ignore_ascii_case(s.trim()))
    }
}

/// The shell-wide hover delay, ms: the default and the legal range.
pub const HOVER_DELAY_DEFAULT: f64 = 150.0;
pub const HOVER_DELAY: (f32, f32) = (0.0, 5000.0);
/// ms what the pointer opened outlives the pointer's leaving it (`hover-grace`); the same range.
pub const HOVER_GRACE_DEFAULT: f64 = 300.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawer {
    pub on: bool,
    pub edge: Side,
    /// Where on its edge it stands; absent in the file: the centre.
    pub zone: bar_widgets::Zone,
    pub trigger: Trigger,
    /// Offset and length in logical px from the edge's start, for [`Trigger::Area`].
    pub trigger_area: (f64, f64),
    /// ms; `None`: the shell's.
    pub hover_delay: Option<f64>,
}

/// The whole shell's settings, resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct ShellSettings {
    /// [`SIDES`] order.
    pub edges: [Edge; 4],
    /// [`DRAWERS`] order.
    pub drawers: [Drawer; 6],
    /// ms a pointer rests before a hover drawer or hover panel opens.
    pub hover_delay: f64,
    pub hover_grace: f64,
    pub preset: Preset,
    pub tokens: BarStyle,
    /// Whether a workspace with no window is dressed (ADR 0021), where the skin has a dress for it.
    pub desk: bool,
}

impl ShellSettings {
    pub fn edge(&self, s: Side) -> &Edge {
        &self.edges[s as usize]
    }

    /// The top edge's thickness in whole logical pixels: what the bar is told it is high.
    /// **Zero is not how the bar is turned off**: a bar of zero height stays a registered
    /// application bar.
    pub fn top_thickness(&self) -> u32 {
        let top = self.edge(Side::Top);
        match top.state {
            EdgeState::Off => 0.0,
            EdgeState::Rim => top.thickness.unwrap_or(RIM_DEFAULT),
            EdgeState::Band => top.thickness.unwrap_or(bar_style::preset_height(self.preset)),
        }
        .max(0.0) as u32
    }

    /// Every edge's widgets in one list, the edges in [`SIDES`] order: what a widget index counts.
    pub fn flat(&self) -> Vec<Widget> {
        self.edges.iter().flat_map(|e| e.widgets.clone()).collect()
    }

    /// The flat index of the Tray widget the tray popout belongs to: the first one on an edge that
    /// is on (ADR 0012 decision 1: the popout's mode switch is that widget's mode, no other's).
    pub fn popout_tray(&self) -> Option<usize> {
        let mut before = 0;
        for e in &self.edges {
            let at = e.widgets.iter().position(|w| w.kind == bar_widgets::Kind::Tray).filter(|_| e.state.is_on());
            if let Some(i) = at {
                return Some(before + i);
            }
            before += e.widgets.len();
        }
        None
    }

    /// Whether an enabled widget of `kind` stands on an edge that is on.
    pub fn placed(&self, kind: bar_widgets::Kind) -> bool {
        self.edges.iter().any(|e| e.state.is_on() && e.widgets.iter().any(|w| w.enabled && w.kind == kind))
    }
}

/// Which `(edge, place in its list)` a flat widget `index` names, the edges in [`SIDES`] order.
pub fn locate(lists: &[Vec<Widget>; 4], index: usize) -> Option<(usize, usize)> {
    let mut left = index;
    lists.iter().enumerate().find_map(|(e, l)| match left < l.len() {
        true => Some((e, left)),
        false => {
            left -= l.len();
            None
        }
    })
}

/// What the new keys of the file said - only these are written back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShellFile {
    pub state: [Option<EdgeState>; 4],
    pub thickness: [Option<f64>; 4],
    pub auto_hide: [Option<bool>; 4],
    pub widgets: [Option<Vec<Widget>>; 4],
    pub zones: [ZoneSaid; 4],
    pub drawer_on: [Option<bool>; 6],
    pub drawer_edge: [Option<Side>; 6],
    pub drawer_zone: [Option<bar_widgets::Zone>; 6],
    pub drawer_trigger: [Option<Trigger>; 6],
    pub drawer_trigger_area: [Option<(f64, f64)>; 6],
    pub drawer_hover_delay: [Option<f64>; 6],
    pub hover_delay: Option<f64>,
    pub hover_grace: Option<f64>,
    pub desk: Option<bool>,
}

impl ShellFile {
    /// What this one leaves unsaid, said by `other`.
    fn fill(&mut self, other: &ShellFile) {
        fn each<T: Clone>(to: &mut [Option<T>], from: &[Option<T>]) {
            to.iter_mut().zip(from).filter(|(a, _)| a.is_none()).for_each(|(a, b)| *a = b.clone());
        }
        each(&mut self.state, &other.state);
        each(&mut self.thickness, &other.thickness);
        each(&mut self.auto_hide, &other.auto_hide);
        each(&mut self.widgets, &other.widgets);
        for (a, b) in self.zones.iter_mut().flatten().zip(other.zones.iter().flatten()) {
            each(a, b);
        }
        each(&mut self.drawer_on, &other.drawer_on);
        each(&mut self.drawer_edge, &other.drawer_edge);
        each(&mut self.drawer_zone, &other.drawer_zone);
        each(&mut self.drawer_trigger, &other.drawer_trigger);
        each(&mut self.drawer_trigger_area, &other.drawer_trigger_area);
        each(&mut self.drawer_hover_delay, &other.drawer_hover_delay);
        self.hover_delay = self.hover_delay.or(other.hover_delay);
        self.hover_grace = self.hover_grace.or(other.hover_grace);
        self.desk = self.desk.or(other.desk);
    }
}

/// A layout name an old file may still carry: read, never written (retired).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OldKind {
    #[default]
    Bar,
    Frame,
    Custom,
}

const OLD_KINDS: [(&str, OldKind); 3] = [("bar", OldKind::Bar), ("frame", OldKind::Frame), ("custom", OldKind::Custom)];

fn old_kind(word: &str) -> Option<OldKind> {
    OLD_KINDS.iter().find(|(w, _)| w.eq_ignore_ascii_case(word.trim())).map(|(_, k)| *k)
}

fn old_slot(kind: OldKind) -> usize {
    OLD_KINDS.iter().position(|(_, k)| *k == kind).unwrap_or(0)
}

/// What the retired keys said, held from the read to its end: `[shell] kind` and the stashes of
/// `[shell.layouts.<kind>]`, in [`OLD_KINDS`] order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Retired {
    kind: OldKind,
    stashes: [Option<ShellFile>; 3],
    /// The edges and drawers a skin kept for itself (ADR 0022, until 0024).
    skins: Vec<(Skin, ShellFile)>,
}

/// The old keys and the new keys, folded onto the default shell: a top band with the default
/// widgets, the other edges off, no fixed drawers. The same under every skin (ADR 0024).
pub fn resolve(cfg: &Config) -> ShellSettings {
    let file = &cfg.shell_file;
    let all = cfg.widgets();
    let edges = SIDES.map(|s| {
        let i = s as usize;
        Edge {
            state: file.state[i].unwrap_or(if s == Side::Top { EdgeState::Band } else { EdgeState::Off }),
            thickness: file.thickness[i],
            auto_hide: file.auto_hide[i].unwrap_or(false),
            widgets: file.widgets[i].clone().unwrap_or_else(|| all.iter().filter(|w| w.edge == s).cloned().collect()),
            zones: {
                let mut z = default_zones(s);
                for (zone, said) in z.iter_mut().zip(&file.zones[i]) {
                    for (b, v) in zone.iter_mut().zip(said) {
                        *b = v.unwrap_or(*b);
                    }
                }
                z
            },
        }
    });
    let drawers = std::array::from_fn(|i| Drawer {
        on: file.drawer_on[i].unwrap_or(false),
        edge: file.drawer_edge[i].unwrap_or(DRAWER_EDGES[i]),
        zone: file.drawer_zone[i].unwrap_or(bar_widgets::Zone::Center),
        trigger: file.drawer_trigger[i].unwrap_or_default(),
        trigger_area: file.drawer_trigger_area[i].unwrap_or_default(),
        hover_delay: file.drawer_hover_delay[i],
    });
    ShellSettings {
        edges,
        drawers,
        hover_delay: file.hover_delay.unwrap_or(HOVER_DELAY_DEFAULT),
        hover_grace: file.hover_grace.unwrap_or(HOVER_GRACE_DEFAULT),
        preset: cfg.bar_preset,
        tokens: cfg.bar_style.clone(),
        desk: file.desk.unwrap_or(true),
    }
}

fn drawer_switch(f: &mut crate::model::frame_config::FrameConfig, i: usize) -> &mut bool {
    f.switch(DRAWERS[i]).expect("a drawer has a switch")
}

impl Config {
    /// **The windows' opacity, focused and not** (whole percent): `[window]`'s on Amber, on any other shell
    /// its table's, and what the shell is made for where that says nothing.
    pub fn opacity(&self) -> (u8, u8) {
        let skin = self.frame.skin;
        if skin == Skin::Amber {
            return (self.active_opacity, self.inactive_opacity);
        }
        let ((a, b), said) = (skin.opacity(), self.own_opacity[skin as usize]);
        (said[0].unwrap_or(a), said[1].unwrap_or(b))
    }

    /// The palette of what stands round the windows: the user's on Amber, the shell's own on any other.
    pub fn desk_palette(&self) -> crate::model::config::Palette {
        self.frame.skin.palette(&self.palette)
    }

    /// The other half of [`Config::opacity`]: which of the two (0 focused, 1 not), on the shell that is on.
    pub fn set_opacity(&mut self, which: usize, percent: u8) {
        let skin = self.frame.skin;
        if skin != Skin::Amber {
            self.own_opacity[skin as usize][which] = Some(percent);
        } else if which == 0 {
            self.active_opacity = percent;
        } else {
            self.inactive_opacity = percent;
        }
    }

    /// The shell's settings, resolved ([`resolve`]).
    pub fn shell_settings(&self) -> ShellSettings {
        resolve(self)
    }

    /// **The shell's settings as they are worn**: with what the skin fills in where the user has not said
    /// ([`crate::model::skin::Skin::wear`]). What runs reads this; what edits reads [`Config::shell_settings`].
    pub fn worn(&self) -> ShellSettings {
        let mut s = resolve(self);
        self.frame.skin.wear(&mut s);
        s
    }

    /// Whether a tray widget stands on an edge that is on.
    pub fn tray_placed(&self) -> bool {
        self.worn().placed(bar_widgets::Kind::Tray)
    }

    /// Sets the file's widget list for `side` from a resolved one.
    fn write_list(&mut self, side: Side, list: Vec<Widget>) {
        self.shell_file.widgets[side as usize] = Some(list.into_iter().map(|w| Widget { edge: side, ..w }).collect());
    }

    /// **One walk over every widget of `kind`**, resolved: `patch` returns whether it changed the
    /// widget; an edge is written to the file only when something on it changed.
    fn patch_kind(&mut self, kind: bar_widgets::Kind, mut patch: impl FnMut(&mut Widget) -> bool) {
        for (side, e) in SIDES.into_iter().zip(resolve(self).edges) {
            let mut list = e.widgets;
            let mut changed = false;
            for w in list.iter_mut().filter(|w| w.kind == kind) {
                changed |= patch(w);
            }
            if changed {
                self.shell_file.widgets[side as usize] = Some(list.into_iter().map(|w| Widget { edge: side, ..w }).collect());
            }
        }
    }

    /// **The taskbar rule over this config** for a taskbar on `taskbar` ([`hides_taskbar`]).
    pub fn taskbar_hidden(&self, taskbar: Side) -> bool {
        let s = resolve(self);
        let on = SIDES.map(|side| s.edge(side).state.is_on());
        let f = &self.frame;
        crate::model::shell_layout::hides_taskbar(f.hide_taskbar_set.then_some(f.hide_taskbar), self.tray_placed(), on, taskbar)
    }

    /// **An old file's `[frame]` seeds, put where they live now** (ADR 0012): `workspaces` onto every
    /// Workspaces widget without a count of its own (the dashboard keeps it as its own), `tray-mode`
    /// onto every Tray widget without a mode, and a drawer switched off there off in the file's new
    /// form. Called once, at the end of a read.
    pub(crate) fn settle_old_frame(&mut self) {
        use crate::model::bar_widgets::{Kind, DEFAULT_WORKSPACES};
        self.translate_retired();
        let count = Some(self.frame.workspaces).filter(|n| *n != DEFAULT_WORKSPACES);
        let mode = Some(self.frame.tray.mode).filter(|m| *m != Default::default());
        if count.is_none() && mode.is_none() {
            return;
        }
        if let Some(n) = count {
            self.patch_kind(Kind::Workspaces, |w| w.workspaces.is_none() && w.set_count(n));
        }
        if let Some(m) = mode {
            self.patch_kind(Kind::Tray, |w| w.tray_mode.is_none() && w.set_tray_mode(m));
        }
        self.frame.tray.mode = Default::default();
    }

    /// The mode of the Tray widget the tray popout belongs to ([`ShellSettings::popout_tray`]).
    pub fn tray_mode(&self) -> crate::model::tray_place::Mode {
        let s = resolve(self);
        s.popout_tray().and_then(|i| s.flat().get(i).and_then(|w| w.tray_mode)).unwrap_or_default()
    }

    /// **The retired layout keys, folded into the one form** (a frozen, one-time translation): the
    /// stash of the kind the file names fills what `[shell]` left unsaid, then that kind's old
    /// defaults do. A Bar file says nothing more: its defaults are the shell's.
    fn translate_retired(&mut self) {
        let Retired { kind, stashes, skins } = std::mem::take(&mut self.shell_retired);
        let f = &mut self.shell_file;
        if let Some((_, own)) = skins.iter().find(|(k, _)| *k == self.frame.skin) {
            f.fill(own);
        }
        if let Some(h) = &stashes[old_slot(kind)] {
            f.fill(h);
        }
        if kind == OldKind::Bar {
            return;
        }
        let frame = kind == OldKind::Frame;
        let mut all = match (frame, &self.bar_widgets) {
            (true, None) => bar_widgets::frame_default_widgets(self.shelf.button),
            _ => self.widgets(),
        };
        if frame && !all.iter().any(|w| w.edge == Side::Left) {
            all.extend(bar_widgets::frame_default_widgets(self.shelf.button).into_iter().filter(|w| w.edge == Side::Left));
        }
        let default = self.widgets();
        for s in SIDES {
            let i = s as usize;
            let own = match (frame, s) {
                (true, Side::Top | Side::Left) => EdgeState::Band,
                (true, _) => EdgeState::Rim,
                _ => EdgeState::Off,
            };
            self.shell_file.state[i].get_or_insert(own);
            let list = |v: &[Widget]| v.iter().filter(|w| w.edge == s).cloned().collect::<Vec<_>>();
            if list(&all) != list(&default) {
                self.shell_file.widgets[i].get_or_insert_with(|| list(&all));
            }
        }
        for i in 0..DRAWERS.len() {
            self.shell_file.drawer_on[i].get_or_insert(*drawer_switch(&mut self.frame, i));
        }
    }

    /// **"Reset"**: the shell back to its default - the top band with the default widgets, the
    /// other edges off, no fixed drawers.
    pub fn reset_shell(&mut self) {
        self.shell_file = ShellFile::default();
        self.bar_widgets = None;
        let mut shipped = crate::model::frame_config::FrameConfig::default();
        for i in 0..DRAWERS.len() {
            *drawer_switch(&mut self.frame, i) = *drawer_switch(&mut shipped, i);
        }
    }

    /// **Puts a placement back**: `list` (`None`: the layout's own) says where the widgets stand, and
    /// what the old widgets carried is put onto the new ones.
    pub fn place_widgets(&mut self, list: Option<Vec<Widget>>) {
        let old = resolve(self).flat();
        self.put_widgets(old, list);
    }

    fn put_widgets(&mut self, old: Vec<Widget>, list: Option<Vec<Widget>>) {
        self.bar_widgets = list;
        self.shell_file.widgets = Default::default();
        let mut taken = Vec::new();
        for (side, e) in SIDES.into_iter().zip(resolve(self).edges) {
            let mut list = e.widgets;
            let mut changed = false;
            for w in &mut list {
                let hit = old.iter().enumerate().find(|(i, o)| !taken.contains(i) && o.kind == w.kind);
                if let Some((i, o)) = hit {
                    taken.push(i);
                    (w.look, w.workspaces, w.tray_mode, w.group, w.scope, w.pinned, w.set) =
                        (o.look.clone(), o.workspaces, o.tray_mode, o.group, o.scope, o.pinned.clone(), o.set.clone());
                    changed |= !o.look.is_empty() || o.workspaces.is_some() || o.tray_mode.is_some() || o.group.is_some() || o.scope.is_some() || !o.pinned.is_empty() || !o.set.is_empty();
                }
            }
            if changed {
                self.shell_file.widgets[side as usize] = Some(list.into_iter().map(|w| Widget { edge: side, ..w }).collect());
            }
        }
    }

    /// The top edge's own thickness, or the preset's bar height: what a band there measures.
    pub fn top_height(&self) -> f64 {
        self.shell_file.thickness[Side::Top as usize].unwrap_or_else(|| bar_style::preset_height(self.bar_preset))
    }

    /// **The old `[frame]` keys that moved**: `thickness` sized the right and bottom edges,
    /// `bar-width` the left one, `anim-scale` is the program's one animation scale. `None`: not
    /// one of them; `Some(false)`: a value to refuse. A key of the new form wins.
    pub(crate) fn read_old_frame_key(&mut self, key: &str, value: &Item) -> Option<bool> {
        use crate::model::frame_config as fc;
        let n = value.as_float().or_else(|| value.as_integer().map(|n| n as f64));
        let ok = |range| n.filter(|n| fc::in_range(*n, range));
        let file = &mut self.shell_file;
        let mut sized = |n: f64, default: f64, sides: &[Side]| {
            if n != default {
                sides.iter().for_each(|s| {
                    file.thickness[*s as usize].get_or_insert(n);
                });
            }
        };
        Some(match key {
            "thickness" => ok(fc::THICKNESS).map(|n| sized(n, RIM_DEFAULT, &[Side::Right, Side::Bottom])).is_some(),
            "bar-width" => ok(fc::BAR_WIDTH).map(|n| sized(n, BAR_WIDTH_DEFAULT, &[Side::Left])).is_some(),
            "anim-scale" => ok(fc::ANIM_SCALE).map(|n| self.animations.scale = n).is_some(),
            _ => return None,
        })
    }
}

fn number_of(value: &Item) -> Option<f64> {
    value.as_float().or_else(|| value.as_integer().map(|n| n as f64))
}

fn thickness_of(value: &Item) -> Option<f64> {
    number_of(value).filter(|n| crate::model::frame_config::in_range(*n, THICKNESS))
}

fn delay_of(value: &Item) -> Option<f64> {
    number_of(value).filter(|n| crate::model::frame_config::in_range(*n, HOVER_DELAY))
}

/// `[offset, length]`, both non-negative.
fn area_of(value: &Item) -> Option<(f64, f64)> {
    let a = value.as_array().filter(|a| a.len() == 2)?;
    let n = |i: usize| a.get(i).and_then(|v| v.as_float().or_else(|| v.as_integer().map(|n| n as f64))).filter(|n| *n >= 0.0);
    Some((n(0)?, n(1)?))
}

fn spell_area((a, b): (f64, f64)) -> String {
    format!("[{a}, {b}]")
}

impl Config {
    /// `[shell]`: `kind`, `style`, the drawers' switches and edges, and one table per edge.
    pub(crate) fn read_shell(&mut self, at: &str, item: &Item) {
        use crate::model::frame_config as fc;
        let Some(t) = item.as_table_like() else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            let text = value.as_str();
            let drawer = |name: &str| DRAWERS.iter().position(|d| *d == name);
            let ok = if key == "kind" {
                text.and_then(old_kind).map(|k| self.shell_retired.kind = k).is_some()
            } else if key == "style" {
                // Retired with the scheme look: read, never kept or written.
                text.is_some()
            } else if let Some(i) = drawer(key) {
                // The table's row for the drawer reads the frame's switch: both say the same.
                value.as_bool().map(|b| (self.shell_file.drawer_on[i], *drawer_switch(&mut self.frame, i)) = (Some(b), b)).is_some()
            } else if key == "tokens" {
                self.read_bar(&format!("{at}.{key}"), value, false);
                true
            } else if key == "layouts" {
                self.read_layouts(&format!("{at}.{key}"), value)
            } else if fc::SHELL_WIDE.contains(&key) || fc::RETIRED.contains(&key) {
                self.frame.read(key, value)
            } else if let Some(k) = key.strip_prefix("dashboard-").filter(|k| fc::DASHBOARD.contains(k)) {
                self.frame.read(k, value)
            } else if let Some(skin) = Skin::parse(key).filter(|k| *k != Skin::Amber && key == k.word()) {
                self.read_own(&format!("{at}.{key}"), skin, value)
            } else {
                self.read_placed(at, key, value)
            };
            if !ok {
                self.ignore(format!("{at}.{key}"));
            }
        }
    }

    /// `[shell.layouts.<kind>]`: a layout not on screen, in the shape of `[shell]`'s drawer and
    /// edge keys (ADR 0013). Read through `shell_file`, put back after.
    fn read_layouts(&mut self, at: &str, item: &Item) -> bool {
        let Some(t) = item.as_table_like() else { return false };
        for (name, value) in t.iter() {
            let at = format!("{at}.{name}");
            let (Some(kind), Some(t)) = (old_kind(name).filter(|_| name == name.to_ascii_lowercase()), value.as_table_like()) else {
                self.ignore(at);
                continue;
            };
            let keep = std::mem::take(&mut self.shell_file);
            self.read_table(&at, t);
            self.shell_retired.stashes[old_slot(kind)] = Some(std::mem::replace(&mut self.shell_file, keep));
        }
        true
    }

    /// `[shell.<skin>]`: the skin's window opacity. What an old file has there of edges and drawers is read
    /// through `shell_file`, put back after, and used once ([`Config::settle_old_frame`]).
    fn read_own(&mut self, at: &str, skin: Skin, item: &Item) -> bool {
        let Some(t) = item.as_table_like() else { return false };
        let keep = std::mem::take(&mut self.shell_file);
        for (key, value) in t.iter() {
            if let Some(which) = OPACITY_KEYS.iter().position(|k| *k == key) {
                self.own_opacity[skin as usize][which] = self.read_opacity(at, key, value);
            } else if !(skin.own() && self.read_placed(at, key, value)) {
                self.ignore(format!("{at}.{key}"));
            }
        }
        let said = std::mem::replace(&mut self.shell_file, keep);
        if said != ShellFile::default() {
            self.shell_retired.skins.push((skin, said));
        }
        true
    }

    fn read_table(&mut self, at: &str, t: &dyn TableLike) {
        for (key, value) in t.iter() {
            if !self.read_placed(at, key, value) {
                self.ignore(format!("{at}.{key}"));
            }
        }
    }

    /// One key of a table that says where things stand: a drawer's, the hover delay, an edge's table.
    fn read_placed(&mut self, at: &str, key: &str, value: &Item) -> bool {
        let text = value.as_str();
        let drawer = |name: &str| DRAWERS.iter().position(|d| *d == name);
        let f = &mut self.shell_file;
        if let Some(i) = drawer(key) {
            value.as_bool().map(|b| f.drawer_on[i] = Some(b)).is_some()
        } else if let Some(i) = key.strip_suffix("-edge").and_then(drawer) {
            text.and_then(Side::parse).map(|s| f.drawer_edge[i] = Some(s)).is_some()
        } else if let Some(i) = key.strip_suffix("-zone").and_then(drawer) {
            text.and_then(bar_widgets::Zone::parse).map(|z| f.drawer_zone[i] = Some(z)).is_some()
        } else if let Some(i) = key.strip_suffix("-trigger-area").and_then(drawer).filter(|i| HOVERS[*i]) {
            area_of(value).map(|a| f.drawer_trigger_area[i] = Some(a)).is_some()
        } else if let Some(i) = key.strip_suffix("-trigger").and_then(drawer).filter(|i| HOVERS[*i]) {
            text.and_then(Trigger::parse).map(|t| f.drawer_trigger[i] = Some(t)).is_some()
        } else if let Some(i) = key.strip_suffix("-hover-delay").and_then(drawer).filter(|i| HOVERS[*i]) {
            delay_of(value).map(|n| f.drawer_hover_delay[i] = Some(n)).is_some()
        } else if key == "hover-delay" {
            delay_of(value).map(|n| f.hover_delay = Some(n)).is_some()
        } else if key == "hover-grace" {
            delay_of(value).map(|n| f.hover_grace = Some(n)).is_some()
        } else if key == "desk" {
            value.as_bool().map(|b| f.desk = Some(b)).is_some()
        } else if let (Some(side), Some(e)) = (Side::parse(key).filter(|_| key == key.to_ascii_lowercase()), value.as_table_like()) {
            self.read_edge_table(&format!("{at}.{key}"), side, e);
            true
        } else {
            false
        }
    }

    fn read_edge_table(&mut self, at: &str, side: Side, t: &dyn TableLike) {
        let i = side as usize;
        for (key, value) in t.iter() {
            let ok = match key {
                "state" => value.as_str().and_then(EdgeState::parse).map(|s| self.shell_file.state[i] = Some(s)).is_some(),
                "thickness" => thickness_of(value).map(|n| self.shell_file.thickness[i] = Some(n)).is_some(),
                "auto-hide" => value.as_bool().map(|b| self.shell_file.auto_hide[i] = Some(b)).is_some(),
                "widgets" => {
                    let mut bad = Vec::new();
                    let list = read_list(value, &mut bad);
                    for b in bad {
                        self.ignore(format!("{at}.widgets{b}"));
                    }
                    list.map(|l| self.shell_file.widgets[i] = Some(l.into_iter().map(|w| Widget { edge: side, ..w }).collect())).is_some()
                }
                _ => zone_key(key).and_then(|(z, b)| action_of(value).map(|a| self.shell_file.zones[i][z][b] = Some(a))).is_some(),
            };
            if !ok {
                self.ignore(format!("{at}.{key}"));
            }
        }
    }
}

/// A skin's table's two keys that are not about edges, focused and not.
pub const OPACITY_KEYS: [&str; 2] = ["active-opacity", "inactive-opacity"];

/// `left-wheel-up`: a zone binding's key, as (zone, button) places.
fn zone_key(key: &str) -> Option<(usize, usize)> {
    let (z, b) = key.split_once('-')?;
    let zone = bar_widgets::ZONE_WORDS.iter().position(|w| *w == z)?;
    Some((zone, bar_widgets::BUTTON_WORDS.iter().position(|w| *w == b)?))
}

/// Whether `id` is a zone binding (`shell.<side>.<zone>-<button>`).
pub fn zone_binding_key(id: &str) -> bool {
    matches!(slot(id), Some(Slot::Zone(..)))
}

/// A zone binding's value: an action's name, or `""` for none.
fn action_of(value: &Item) -> Option<Option<Action>> {
    let s = value.as_str()?.trim();
    if s.is_empty() { Some(None) } else { bar_widgets::parse_action(s).map(Some) }
}

/// A widget list as `[bar] widgets` takes it: inline tables or tables.
fn read_list(value: &Item, bad: &mut Vec<String>) -> Option<Vec<Widget>> {
    let tables: Vec<&dyn TableLike> = match value {
        Item::Value(toml_edit::Value::Array(a)) => a.iter().filter_map(|v| v.as_inline_table().map(|t| t as &dyn TableLike)).collect(),
        Item::ArrayOfTables(a) => a.iter().map(|t| t as &dyn TableLike).collect(),
        _ => return None,
    };
    let mut out = Vec::new();
    for (i, t) in tables.into_iter().enumerate() {
        let mut fields = Vec::new();
        out.extend(bar_widgets::read_widget(t, &mut fields));
        bad.extend(fields.into_iter().map(|f| format!("[{i}].{f}")));
    }
    Some(out)
}

// ---- the new keys as configurator ids -------------------------------------------------------

/// Every new-shape key the file takes, as ids: `shell.style`, `shell.<drawer>`,
/// `shell.<drawer>-edge`, `shell.<drawer>-zone`, `shell.<side>.state|thickness|auto-hide|widgets`.
pub fn keys() -> Vec<String> {
    let mut out = Vec::new();
    for d in DRAWERS {
        out.extend(["", "-edge", "-zone", "-trigger", "-trigger-area", "-hover-delay"].map(|k| format!("shell.{d}{k}")));
    }
    out.extend(["shell.hover-delay", "shell.hover-grace", "shell.desk"].map(String::from));
    for s in SIDES {
        out.extend(["state", "thickness", "auto-hide", "widgets"].map(|k| format!("shell.{}.{k}", s.word())));
        for z in bar_widgets::ZONE_WORDS {
            out.extend(bar_widgets::BUTTON_WORDS.map(|b| format!("shell.{}.{z}-{b}", s.word())));
        }
    }
    out
}

/// The table's own `'static` id for one of [`keys`] - what an edit names.
pub fn static_key(id: &str) -> Option<&'static str> {
    static KEYS: std::sync::OnceLock<Vec<&'static str>> = std::sync::OnceLock::new();
    KEYS.get_or_init(|| keys().into_iter().map(|k| &*Box::leak(k.into_boxed_str())).collect()).iter().copied().find(|k| *k == id)
}

/// The button id that puts the shell back to its default ([`Config::reset_shell`]).
pub const RESET_SHELL: &str = "shell.reset";

enum Slot {
    On(usize),
    DrawerEdge(usize),
    DrawerZone(usize),
    DrawerTrigger(usize),
    DrawerArea(usize),
    DrawerDelay(usize),
    HoverDelay,
    HoverGrace,
    Desk,
    State(Side),
    Thickness(Side),
    AutoHide(Side),
    Widgets(Side),
    Zone(Side, usize, usize),
}

fn slot(id: &str) -> Option<Slot> {
    let rest = id.strip_prefix("shell.")?;
    let drawer = |n: &str| DRAWERS.iter().position(|d| *d == n);
    if let Some((side, key)) = rest.split_once('.') {
        let side = Side::parse(side)?;
        return match key {
            "state" => Some(Slot::State(side)),
            "thickness" => Some(Slot::Thickness(side)),
            "auto-hide" => Some(Slot::AutoHide(side)),
            "widgets" => Some(Slot::Widgets(side)),
            _ => zone_key(key).map(|(z, b)| Slot::Zone(side, z, b)),
        };
    }
    if rest == "hover-delay" {
        return Some(Slot::HoverDelay);
    }
    if rest == "hover-grace" {
        return Some(Slot::HoverGrace);
    }
    if rest == "desk" {
        return Some(Slot::Desk);
    }
    drawer(rest)
        .map(Slot::On)
        .or_else(|| rest.strip_suffix("-trigger-area").and_then(drawer).map(Slot::DrawerArea))
        .or_else(|| rest.strip_suffix("-trigger").and_then(drawer).map(Slot::DrawerTrigger))
        .or_else(|| rest.strip_suffix("-hover-delay").and_then(drawer).map(Slot::DrawerDelay))
        .or_else(|| rest.strip_suffix("-edge").and_then(drawer).map(Slot::DrawerEdge))
        .or_else(|| rest.strip_suffix("-zone").and_then(drawer).map(Slot::DrawerZone))
}

pub(crate) fn spell_list(list: &[Widget], shell: &BarStyle) -> String {
    let lines: Vec<String> = list.iter().map(|w| format!("  {},", w.spelled_in(Some(shell)))).collect();
    format!("[\n{}\n]", lines.join("\n"))
}

fn spell_zone(a: Option<Action>) -> String {
    quoted(&a.map(bar_widgets::spell_action).unwrap_or_default())
}

fn quoted(s: &str) -> String {
    crate::model::config::spell_string(s)
}

/// What the file said for `id`, spelled for the file. `None`: it said nothing.
pub fn file_value(cfg: &Config, id: &str) -> Option<String> {
    let f = &cfg.shell_file;
    match slot(id)? {
        Slot::On(i) => f.drawer_on[i].map(|b| b.to_string()),
        Slot::DrawerEdge(i) => f.drawer_edge[i].map(|s| quoted(s.word())),
        Slot::DrawerZone(i) => f.drawer_zone[i].map(|z| quoted(z.word())),
        Slot::DrawerTrigger(i) => f.drawer_trigger[i].map(|t| quoted(t.word())),
        Slot::DrawerArea(i) => f.drawer_trigger_area[i].map(spell_area),
        Slot::DrawerDelay(i) => f.drawer_hover_delay[i].map(|n| n.to_string()),
        Slot::HoverDelay => f.hover_delay.map(|n| n.to_string()),
        Slot::HoverGrace => f.hover_grace.map(|n| n.to_string()),
        Slot::Desk => f.desk.map(|b| b.to_string()),
        Slot::State(s) => f.state[s as usize].map(|x| quoted(x.word())),
        Slot::Thickness(s) => f.thickness[s as usize].map(|n| n.to_string()),
        Slot::AutoHide(s) => f.auto_hide[s as usize].map(|b| b.to_string()),
        Slot::Widgets(s) => f.widgets[s as usize].as_deref().map(|l| spell_list(l, &cfg.bar_style)),
        Slot::Zone(s, z, b) => f.zones[s as usize][z][b].map(spell_zone),
    }
}

/// What the shell has for `id` after folding, spelled for the file.
pub fn resolved_value(cfg: &Config, id: &str) -> Option<String> {
    let r = resolve(cfg);
    match slot(id)? {
        Slot::On(i) => Some(r.drawers[i].on.to_string()),
        Slot::DrawerEdge(i) => Some(quoted(r.drawers[i].edge.word())),
        Slot::DrawerZone(i) => Some(quoted(r.drawers[i].zone.word())),
        Slot::DrawerTrigger(i) => Some(quoted(r.drawers[i].trigger.word())),
        Slot::DrawerArea(i) => Some(spell_area(r.drawers[i].trigger_area)),
        Slot::DrawerDelay(i) => r.drawers[i].hover_delay.map(|n| n.to_string()),
        Slot::HoverDelay => Some(r.hover_delay.to_string()),
        Slot::HoverGrace => Some(r.hover_grace.to_string()),
        Slot::Desk => Some(r.desk.to_string()),
        Slot::State(s) => Some(quoted(r.edge(s).state.word())),
        Slot::Thickness(s) => r.edge(s).thickness.map(|n| n.to_string()),
        Slot::AutoHide(s) => Some(r.edge(s).auto_hide.to_string()),
        Slot::Widgets(s) => Some(spell_list(&r.edge(s).widgets, &cfg.bar_style)),
        Slot::Zone(s, z, b) => Some(spell_zone(r.edge(s).zones[z][b])),
    }
}

/// An edit from the configurator: `text` is the word, the number or the widget list as the file
/// spells it. `false`: not a value this key takes - nothing changes.
pub fn edit(cfg: &mut Config, id: &str, text: &str) -> bool {
    let Some(slot) = slot(id) else { return false };
    // An empty thickness is "the style's own": the new key and the old one that sizes the edge go.
    if let (Slot::Thickness(side), true) = (&slot, text.trim().is_empty()) {
        clear_thickness(cfg, *side);
        return true;
    }
    // A blank drawer delay is "the shell's".
    if let (Slot::DrawerDelay(i), true) = (&slot, text.trim().is_empty()) {
        cfg.shell_file.drawer_hover_delay[*i] = None;
        return true;
    }
    if let Slot::On(i) = slot {
        return text.trim().parse().ok().map(|b| switch(cfg, i, b)).is_some();
    }
    let f = &mut cfg.shell_file;
    match slot {
        Slot::On(_) => false,
        Slot::Desk => text.trim().parse().ok().map(|b| f.desk = Some(b)).is_some(),
        Slot::DrawerEdge(i) => Side::parse(text).map(|s| f.drawer_edge[i] = Some(s)).is_some(),
        Slot::DrawerZone(i) => bar_widgets::Zone::parse(text).map(|z| f.drawer_zone[i] = Some(z)).is_some(),
        Slot::DrawerTrigger(i) | Slot::DrawerArea(i) | Slot::DrawerDelay(i) if !HOVERS[i] => false,
        Slot::DrawerTrigger(i) => Trigger::parse(text).map(|t| f.drawer_trigger[i] = Some(t)).is_some(),
        Slot::DrawerArea(i) => {
            let read = Config::parse(&format!("[shell]\n{}-trigger-area = {}\n", DRAWERS[i], text.trim()));
            read.shell_file.drawer_trigger_area[i].filter(|_| read.diagnostics.is_empty()).map(|a| f.drawer_trigger_area[i] = Some(a)).is_some()
        }
        Slot::DrawerDelay(i) => text.trim().parse::<f64>().ok().filter(|n| crate::model::frame_config::in_range(*n, HOVER_DELAY)).map(|n| f.drawer_hover_delay[i] = Some(n)).is_some(),
        Slot::HoverDelay => text.trim().parse::<f64>().ok().filter(|n| crate::model::frame_config::in_range(*n, HOVER_DELAY)).map(|n| f.hover_delay = Some(n)).is_some(),
        Slot::HoverGrace => text.trim().parse::<f64>().ok().filter(|n| crate::model::frame_config::in_range(*n, HOVER_DELAY)).map(|n| f.hover_grace = Some(n)).is_some(),
        Slot::State(s) => EdgeState::parse(text).map(|x| f.state[s as usize] = Some(x)).is_some(),
        Slot::Thickness(s) => {
            let n = text.trim().parse::<f64>().ok().filter(|n| crate::model::frame_config::in_range(*n, THICKNESS));
            n.map(|n| f.thickness[s as usize] = Some(n)).is_some()
        }
        Slot::AutoHide(s) => text.trim().parse().ok().map(|b| f.auto_hide[s as usize] = Some(b)).is_some(),
        Slot::Zone(s, z, b) => {
            let read = Config::parse(&format!("[shell.{}]\n{}-{} = {}\n", s.word(), bar_widgets::ZONE_WORDS[z], bar_widgets::BUTTON_WORDS[b], quoted(text.trim())));
            Some(read.shell_file.zones[s as usize][z][b]).flatten().filter(|_| read.diagnostics.is_empty()).map(|a| f.zones[s as usize][z][b] = Some(a)).is_some()
        }
        Slot::Widgets(s) => {
            let read = Config::parse(&format!("[shell.{}]\nwidgets = {text}\n", s.word()));
            match read.shell_file.widgets[s as usize].clone().filter(|_| read.diagnostics.is_empty()) {
                Some(l) => {
                    f.widgets[s as usize] = Some(l);
                    true
                }
                None => false,
            }
        }
    }
}

/// **An edit to an old key says the last word**: the new-shape alias of the same value would
/// shadow it on the next read (the new key wins), so the edit takes the alias out - and a drawer's
/// switch, which the file keeps only as `shell.<drawer>`, is set there.
pub fn drop_alias(cfg: &mut Config, id: &str) {
    if let Some(i) = id.strip_prefix("frame.").and_then(|d| DRAWERS.iter().position(|x| *x == d)) {
        cfg.shell_file.drawer_on[i] = Some(*drawer_switch(&mut cfg.frame, i));
    } else if id == "bar.preset" {
        cfg.shell_file.thickness[Side::Top as usize] = None;
    }
}

/// A drawer's switch, and the table's old row with it.
fn switch(cfg: &mut Config, i: usize, on: bool) {
    cfg.shell_file.drawer_on[i] = Some(on);
    *drawer_switch(&mut cfg.frame, i) = on;
}

fn clear_thickness(cfg: &mut Config, side: Side) {
    cfg.shell_file.thickness[side as usize] = None;
}

/// A whole widget list for one edge, replacing what the file said.
pub fn set_widgets(cfg: &mut Config, id: &str, list: &[Widget]) -> bool {
    let Some(Slot::Widgets(s)) = slot(id) else { return false };
    cfg.shell_file.widgets[s as usize] = Some(list.iter().cloned().map(|w| Widget { edge: s, ..w }).collect());
    true
}

/// **One widget-list edit** (ADR 0012, ticket 10), the value the configurator sends through the
/// edit door ([`WIDGETS`]). `index` counts the resolved widgets edge by edge, in [`SIDES`] order;
/// `position` is a place in the target edge's list (`None`: the end of the zone).
#[derive(Clone, Debug, PartialEq)]
pub enum WidgetEdit {
    Move { index: usize, edge: Side, zone: bar_widgets::Zone, position: Option<usize> },
    Insert { kind: bar_widgets::Kind, edge: Side, zone: bar_widgets::Zone, position: Option<usize> },
    Remove(usize),
    SetOverride { index: usize, token: &'static str, value: bar_style::TokenVal },
    ClearOverride { index: usize, token: &'static str },
    /// A Workspaces widget's shown count (1 to 10).
    SetCount { index: usize, count: u32 },
    /// A Tray widget's mode.
    SetTrayMode { index: usize, mode: crate::model::tray_place::Mode },
    /// When a widget's panel opens.
    SetOpen { index: usize, open: bar_widgets::Open },
    /// A Tasks widget's pins (executable paths, in order).
    SetPins { index: usize, pins: Vec<String> },
    /// One option of the widget's kind ([`bar_widgets::OPTIONS`]), as its control has it.
    SetOption { index: usize, key: &'static str, value: String },
    /// One widget's overrides, back to the shell's.
    Reset(usize),
    /// Every widget's overrides, back to the shell's.
    ResetAll,
    /// A fixed drawer onto an edge and a zone, switched on; an edge that is off becomes a rim.
    PlaceDrawer { drawer: crate::model::drawers::Kind, edge: Side, zone: bar_widgets::Zone },
    /// A fixed drawer switched off.
    RemoveDrawer(crate::model::drawers::Kind),
}

/// The id a [`WidgetEdit`] travels under.
pub const WIDGETS: &str = "shell.widgets";

/// Applies one [`WidgetEdit`]; `false` (and nothing changed) when it names no widget or a value
/// the widget does not take. Only the edges whose list changed are written to the file.
pub fn edit_widgets(cfg: &mut Config, op: &WidgetEdit) -> bool {
    use WidgetEdit::*;
    if *op == ResetAll {
        let clear = |l: &mut Vec<Widget>| l.iter_mut().for_each(Widget::reset_look);
        cfg.bar_widgets.as_mut().map(clear);
        cfg.shell_file.widgets.iter_mut().flatten().for_each(clear);
        return true;
    }
    if let PlaceDrawer { drawer: k, .. } | RemoveDrawer(k) = op {
        return edit_drawer(cfg, op, DRAWERS_KINDS.iter().position(|d| d == k));
    }
    let before = resolve(cfg).edges.map(|e| e.widgets);
    let mut lists = before.clone();
    let place = |lists: &mut [Vec<Widget>; 4], mut w: Widget, edge: Side, zone: bar_widgets::Zone, position: Option<usize>| {
        (w.edge, w.zone) = (edge, zone);
        let l = &mut lists[edge as usize];
        let at = position.map_or_else(|| l.iter().rposition(|x| x.zone <= zone).map_or(0, |i| i + 1), |p| p.min(l.len()));
        l.insert(at, w);
    };
    // The widget an op names, once: `None` for an op that names none (an insert).
    let named = match op {
        Move { index, .. } | Remove(index) | SetOverride { index, .. } | ClearOverride { index, .. } => Some(*index),
        SetCount { index, .. } | SetTrayMode { index, .. } | SetOpen { index, .. } | SetPins { index, .. } | SetOption { index, .. } | Reset(index) => Some(*index),
        Insert { .. } | ResetAll | PlaceDrawer { .. } | RemoveDrawer(_) => None,
    };
    let found = named.map(|n| locate(&lists, n));
    if found == Some(None) {
        return false;
    }
    let (e, i) = found.flatten().unwrap_or_default();
    match op {
        ResetAll | PlaceDrawer { .. } | RemoveDrawer(_) => {}
        Insert { kind, edge, zone, position } => place(&mut lists, Widget::new(*kind, *zone), *edge, *zone, *position),
        Move { edge, zone, position, .. } => {
            let w = lists[e].remove(i);
            place(&mut lists, w, *edge, *zone, *position);
        }
        Remove(_) => {
            lists[e].remove(i);
        }
        SetOverride { token, value, .. } => {
            let Some(name) = bar_widgets::OVERRIDABLE.iter().find(|n| *n == token) else { return false };
            if !bar_style::token(name).is_some_and(|t| (t.set)(&mut cfg.bar_style.clone(), value)) {
                return false;
            }
            lists[e][i].look.insert(name, value.clone());
        }
        ClearOverride { token, .. } => {
            lists[e][i].look.remove(token);
        }
        SetCount { count, .. } => {
            if !lists[e][i].set_count(*count) {
                return false;
            }
        }
        SetTrayMode { mode, .. } => {
            if !lists[e][i].set_tray_mode(*mode) {
                return false;
            }
        }
        SetOpen { open, .. } => lists[e][i].open = Some(*open),
        SetPins { pins, .. } => {
            if lists[e][i].kind != bar_widgets::Kind::Tasks {
                return false;
            }
            lists[e][i].pinned = pins.clone();
        }
        SetOption { key, value, .. } => {
            if !lists[e][i].set_option(key, value) {
                return false;
            }
        }
        Reset(_) => lists[e][i].reset_look(),
    }
    for (side, l) in SIDES.into_iter().zip(lists) {
        if l != before[side as usize] {
            cfg.write_list(side, l);
        }
    }
    true
}

/// [`WidgetEdit::PlaceDrawer`] and [`WidgetEdit::RemoveDrawer`] on drawer `i` (`None`: not a fixed drawer).
fn edit_drawer(cfg: &mut Config, op: &WidgetEdit, i: Option<usize>) -> bool {
    let Some(i) = i else { return false };
    switch(cfg, i, matches!(op, WidgetEdit::PlaceDrawer { .. }));
    if let WidgetEdit::PlaceDrawer { edge, zone, .. } = op {
        let on = resolve(cfg).edge(*edge).state.is_on();
        let f = &mut cfg.shell_file;
        f.drawer_edge[i] = Some(*edge);
        f.drawer_zone[i] = Some(*zone);
        if !on {
            f.state[*edge as usize] = Some(EdgeState::Rim);
        }
    }
    true
}

/// How a control takes the key: a chosen word, a switch, a number or a widget list.
pub fn kind_of(id: &str) -> Option<crate::model::settings::Kind> {
    use crate::model::settings::Kind;
    Some(match slot(id)? {
        Slot::On(_) | Slot::AutoHide(_) | Slot::Desk => Kind::Switch,
        Slot::DrawerEdge(_) => Kind::Choice(&SIDE_WORDS),
        Slot::DrawerZone(_) => Kind::Choice(&bar_widgets::ZONE_WORDS),
        Slot::DrawerTrigger(_) => Kind::Choice(&TRIGGER_WORDS),
        Slot::DrawerArea(_) => Kind::Line,
        Slot::DrawerDelay(_) | Slot::HoverDelay | Slot::HoverGrace => Kind::Number,
        Slot::State(_) => Kind::Choice(&STATE_WORDS),
        Slot::Thickness(_) => Kind::Pixels,
        Slot::Widgets(_) | Slot::Zone(..) => Kind::Line,
    })
}
