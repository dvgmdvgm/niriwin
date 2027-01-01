//! **Which drawers of a monitor's frame are out, and why** (the Frame shell,
//! `.scratch/caelestia-shell/spec.md`; caelestia's `Interactions.qml`, `research.md` §1).
//!
//! A drawer is out because the pointer is over its edge (hover), a key or a click asked for
//! it, or an event showed it for a while (the OSD on a volume change, a notification). Each
//! drawer's reveal is an [`Anim`] on caelestia's default spatial motion; the painter reads
//! it every frame. Pure: rectangles, a pointer and a clock in, decisions out.

use crate::model::ease::{Anim, Motion, M_DEFAULT_SPATIAL, M_EMPHASIZED};
use crate::model::bar_widgets::Zone;
use crate::model::frame::Box2;
use crate::model::shell_config::{Side, Trigger, SIDES};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Dashboard,
    Launcher,
    Session,
    Osd,
    Utilities,
    /// The tray, network, Bluetooth, battery and active-window panels of their widgets (which one
    /// is out is [`Drawers::popout_item`]).
    Popout,
    Notifications,
    /// Every former bar panel, and the shelf: a widget's drawer, on the widget's edge.
    QuickSettings,
    Media,
    Calendar,
    Sysmon,
    Keyboard,
    Actions,
    Power,
    Shelf,
    /// A zone's "+N" slot: the widgets that did not fit, clickable (one-shell ticket 06).
    Overflow,
}

pub const KINDS: [Kind; 16] = [
    Kind::Dashboard,
    Kind::Launcher,
    Kind::Session,
    Kind::Osd,
    Kind::Utilities,
    Kind::Popout,
    Kind::Notifications,
    Kind::QuickSettings,
    Kind::Media,
    Kind::Calendar,
    Kind::Sysmon,
    Kind::Keyboard,
    Kind::Actions,
    Kind::Power,
    Kind::Shelf,
    Kind::Overflow,
];

/// Where each drawer comes out unless the shell says (a widget's drawer: the widget's edge).
pub const fn default_edge(k: Kind) -> Side {
    match k {
        Kind::Launcher | Kind::Utilities => Side::Bottom,
        Kind::Popout => Side::Left,
        Kind::Session | Kind::Osd | Kind::Notifications => Side::Right,
        _ => Side::Top,
    }
}

fn index(k: Kind) -> usize {
    KINDS.iter().position(|x| *x == k).unwrap_or(0)
}

/// Why a drawer is out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// The pointer is over it or its edge; it goes when the pointer leaves.
    Hover,
    /// A key or a click; it stays until asked again, Esc, or a click outside. When the
    /// pointer has been inside and leaves, a key-opened dashboard closes too (caelestia's
    /// "shortcut mode" converting to hover control).
    Asked { visited: bool },
    /// An event (the OSD on a volume change): it goes at `until_ms` unless hovered.
    Event { until_ms: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drawer {
    pub why: Option<Why>,
    /// 0 hidden .. 1 out (overshooting on the way).
    pub shown: Anim,
}

impl Drawer {
    fn new(scale: f64) -> Drawer {
        Drawer { why: None, shown: Anim::new(0.0, M_DEFAULT_SPATIAL).with_scale(scale) }
    }
    pub fn is_open(&self) -> bool {
        self.why.is_some()
    }
}

/// The OSD stays this long after the last change (caelestia's `osd.hideDelay`).
pub const OSD_HIDE_MS: f64 = 2000.0;

/// **A band that hides itself** (ADR 0023): how far out it is, and since when the pointer waits at its edge.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Band {
    hides: bool,
    shown: Anim,
    wait: Option<f64>,
}

/// How deep into the screen the pointer still is at its edge, and how much of each end of an edge is left
/// to the hot corner, logical px.
const EDGE_DEEP: f32 = 2.0;
const EDGE_ENDS: f32 = 8.0;

/// **The pointer has left something it had opened** ([`Drawers::left`]): since when it neither is on it nor
/// comes nearer, and how near it has come, px.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Leaving {
    since: f64,
    near: f32,
}

/// Which hover-opened thing a [`Leaving`] is of: a drawer of its edge, or the panel of a widget.
const PANEL: usize = 3;

/// How long the pointer rests on another part of a widget before its panel shows that one instead, ms: on the
/// way up to a thumbnail it brushes past its neighbours.
const SWITCH_MS: f64 = 130.0;

/// A hand that pressed something in there is at work: it may wander off this many times as long.
const AT_WORK: f64 = 4.0;

/// How far `p` is from `b`, 0 inside it.
fn distance(b: &Box2, (x, y): (f32, f32)) -> f32 {
    (b.l - x).max(x - b.r).max(0.0).hypot((b.t - y).max(y - b.b).max(0.0))
}

/// **A drawer's ground**: `b` with its `slack`, and the strip between it and its edge. A panel may stand off
/// its band; what the pointer crosses on the way there belongs to it.
fn ground(b: &Box2, hole: &Box2, side: Side, slack: f32) -> Box2 {
    let mut g = b.grow(slack);
    match side {
        Side::Top => g.t = g.t.min(hole.t),
        Side::Bottom => g.b = g.b.max(hole.b),
        Side::Left => g.l = g.l.min(hole.l),
        Side::Right => g.r = g.r.max(hole.r),
    }
    g
}

/// Where the pointer must be for each hover rule, in device pixels. The painter fills it
/// from the drawers' real sizes every frame they change.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Zones {
    /// The hole (the desktop inside the frame).
    pub hole: Box2,
    /// The dashboard's rectangle when out.
    pub dashboard: Box2,
    /// The OSD's rectangle when out.
    pub osd: Box2,
    /// The utilities drawer's rectangle when out.
    pub utilities: Box2,
    /// Where the drawer of a widget's panel rests; empty until it was painted once.
    pub widget: Box2,
    /// `border.rounding`: hover tests widen a drawer by this on each side.
    pub slack: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawers {
    pub dashboard: Drawer,
    pub launcher: Drawer,
    pub session: Drawer,
    pub osd: Drawer,
    pub utilities: Drawer,
    pub popout: Drawer,
    /// Which popout content the drawer shows (an opaque id the shell gives with the widget's panel),
    /// and the one it showed before (kept while it slides back in).
    pub popout_item: Option<u64>,
    /// Which of the first six drawers are switched on in the config (the rest always are).
    pub enabled: [bool; 6],
    /// The edge each drawer is out on, in [`KINDS`] order. One drawer is out per edge.
    pub edges: [Side; 16],
    /// The zone of its edge each drawer stands in, in [`KINDS`] order.
    pub zones: [Zone; 16],
    /// The side of the frame the pointer is over, if any (the shell sets it before `pointer`).
    pub over: Option<Side>,
    /// Hover opens a drawer by its edge alone (the Bar layout), never by the Frame's band rules.
    pub by_edge: bool,
    /// The pointer's place along that side (the shell sets it with `over`); `None`: unknown, so
    /// inside every trigger.
    pub along: Option<f32>,
    /// ms the pointer rests before a hover drawer or panel opens: the shell's, and each drawer's own.
    pub hover_delay: f64,
    delays: [Option<f64>; 16],
    triggers: [Trigger; 16],
    /// Logical px (offset, length) of each drawer's [`Trigger::Area`].
    areas: [(f32, f32); 16],
    /// Where along its edge each hover drawer opens, device px ([`Drawers::set_triggers`]);
    /// `None`: anywhere.
    ranges: [Option<(f32, f32)>; 16],
    /// ms a drawer the pointer opened outlives the pointer's leaving it ([`Drawers::left`]).
    pub grace: f64,
    /// Nothing the pointer opened goes: a slider is held, a menu of one of its things is up.
    pub held: bool,
    /// Something in what the pointer opened was pressed.
    at_work: bool,
    /// A drawer has come out since the shell last looked: its windows go over whatever else is always on top.
    pub came: bool,
    leaving: [Option<Leaving>; 4],
    /// The widget (and the part of it, 0: all) whose panel a press just sent away, the pointer still on it: it does not come again by itself.
    quiet: Option<(Side, usize, u64)>,
    wait: Option<Wait>,
    /// The drawers past the popout, in [`KINDS`] order.
    more: [Drawer; 10],
    /// The bands, in `SIDES` order.
    bands: [Band; 4],
    /// How drawers come out and go back, when the skin says so; `None`: the shell's curves.
    pub motions: Option<(Motion, Motion)>,
    scale: f64,
}

/// What the pointer is resting on while the hover delay runs.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Waiter {
    Drawer(Kind),
    /// A hover widget's panel: its edge and place in the edge's list.
    Panel(Side, usize),
    /// Another part of the widget whose panel is out.
    Part(u64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Wait {
    who: Waiter,
    since: f64,
    delay: f64,
}

impl Drawers {
    pub fn new(anim_scale: f64) -> Drawers {
        let d = Drawer::new(anim_scale);
        Drawers {
            dashboard: d,
            launcher: d,
            session: d,
            osd: d,
            utilities: d,
            popout: d,
            popout_item: None,
            enabled: [true; 6],
            edges: KINDS.map(default_edge),
            zones: [Zone::Center; 16],
            over: None,
            by_edge: false,
            along: None,
            // Zero until the shell's settings are applied: a bare model opens at once.
            hover_delay: 0.0,
            delays: [None; 16],
            triggers: [Trigger::Span; 16],
            areas: [(0.0, 0.0); 16],
            ranges: [None; 16],
            grace: 0.0,
            held: false,
            at_work: false,
            came: false,
            leaving: [None; 4],
            quiet: None,
            wait: None,
            more: [d; 10],
            bands: [Band { hides: false, shown: Anim::new(1.0, M_DEFAULT_SPATIAL).with_scale(anim_scale), wait: None }; 4],
            motions: None,
            scale: anim_scale,
        }
    }

    pub fn set_anim_scale(&mut self, s: f64) {
        self.scale = s;
        for k in KINDS {
            self.get_mut(k).shown.set_scale(s);
        }
        self.bands.iter_mut().for_each(|b| b.shown.set_scale(s));
    }

    /// Whether some band hides itself.
    pub fn hides(&self) -> bool {
        self.bands.iter().any(|b| b.hides)
    }

    /// Whether the band on `side` is out, or on its way.
    pub fn band_out(&self, side: Side) -> bool {
        self.bands[side as usize].shown.target() > 0.0
    }

    /// How far out each band is at `now`, 0 away to 1 whole (a curve that passes its mark would show the
    /// desktop between the band and its edge).
    pub fn bands(&self, now: f64) -> [f32; 4] {
        self.bands.map(|b| (b.shown.at(now) as f32).clamp(0.0, 1.0))
    }

    /// Whether the pointer must be looked at again though it says nothing: it waits at an edge, or a band
    /// that hides itself is out and has to see it leave.
    pub fn watching_bands(&self) -> bool {
        self.bands.iter().any(|b| b.hides && (b.wait.is_some() || b.shown.target() > 0.0))
    }

    /// **The pointer and the bands that hide themselves**: `at` on a monitor of `screen` (`None`: elsewhere,
    /// or something fullscreen is in front), `px` device pixels to a logical one, `thick` each band's
    /// thickness. One comes out when the pointer has rested at its edge for the hover delay, and goes when
    /// the pointer is off it, no drawer asked for hangs from it and nothing is `held`. Whether one started to move.
    pub fn hover_bands(&mut self, at: Option<(f32, f32)>, screen: (f32, f32), px: f32, thick: [f32; 4], held: bool, now: f64) -> bool {
        let mut moved = false;
        for side in SIDES {
            let i = side as usize;
            if !self.bands[i].hides {
                continue;
            }
            // How far in from the edge the pointer is, and how far from the nearer end of it.
            let from = at.map(|(x, y)| {
                let ends = |v: f32, len: f32| v.min(len - 1.0 - v);
                match side {
                    Side::Top => (y, ends(x, screen.0)),
                    Side::Bottom => (screen.1 - 1.0 - y, ends(x, screen.0)),
                    Side::Left => (x, ends(y, screen.1)),
                    Side::Right => (screen.0 - 1.0 - x, ends(y, screen.1)),
                }
            });
            let shown = self.bands[i].shown.at(now).clamp(0.0, 1.0) as f32;
            let on = from.is_some_and(|(deep, _)| deep < thick[i] * shown);
            let to = if self.bands[i].shown.target() > 0.0 {
                on || held || self.hangs(side)
            } else if on {
                true
            } else if from.is_some_and(|(deep, end)| deep < EDGE_DEEP * px && end >= EDGE_ENDS * px) {
                now - *self.bands[i].wait.get_or_insert(now) >= self.hover_delay
            } else {
                self.bands[i].wait = None;
                false
            };
            if to != (self.bands[i].shown.target() > 0.0) {
                self.move_band(i, to, now);
                moved = true;
            }
        }
        moved
    }

    fn move_band(&mut self, i: usize, out: bool, now: f64) {
        let motion = self.motions.map_or(M_DEFAULT_SPATIAL, |m| if out { m.0 } else { m.1 });
        self.bands[i].wait = None;
        self.bands[i].shown.go_with(out as u8 as f64, motion, now);
    }

    /// Whether a drawer someone opened comes out of the band on `side`. One that came by itself holds no band.
    fn hangs(&self, side: Side) -> bool {
        KINDS.into_iter().any(|k| self.edges[index(k)] == side && matches!(self.get(k).why, Some(Why::Hover | Why::Asked { .. })))
    }

    pub fn get(&self, k: Kind) -> &Drawer {
        match k {
            Kind::Dashboard => &self.dashboard,
            Kind::Launcher => &self.launcher,
            Kind::Session => &self.session,
            Kind::Osd => &self.osd,
            Kind::Utilities => &self.utilities,
            Kind::Popout => &self.popout,
            k => &self.more[index(k) - 6],
        }
    }

    pub fn get_mut(&mut self, k: Kind) -> &mut Drawer {
        match k {
            Kind::Dashboard => &mut self.dashboard,
            Kind::Launcher => &mut self.launcher,
            Kind::Session => &mut self.session,
            Kind::Osd => &mut self.osd,
            Kind::Utilities => &mut self.utilities,
            Kind::Popout => &mut self.popout,
            k => &mut self.more[index(k) - 6],
        }
    }

    /// The edge `k` comes out of (a widget's drawer: its widget's).
    pub fn set_edge(&mut self, k: Kind, side: Side) {
        self.edges[index(k)] = side;
    }

    fn enabled(&self, k: Kind) -> bool {
        self.enabled.get(index(k)).copied().unwrap_or(true)
    }

    /// Open a drawer for a reason; a drawer already out keeps its run.
    pub fn open(&mut self, k: Kind, why: Why, now: f64) {
        if !self.enabled(k) {
            return;
        }
        let edges = self.edges;
        let same_edge = |o: Kind| o != k && k != Kind::Osd && o != Kind::Osd && edges[index(o)] == edges[index(k)];
        // Hover never sends away a drawer asked for on its edge: the pointer crosses the band
        // on its way into a click-opened shelf.
        if why == Why::Hover && KINDS.into_iter().any(|o| same_edge(o) && matches!(self.get(o).why, Some(Why::Asked { .. }))) {
            return;
        }
        // One drawer per edge: the newer closes the older. The OSD is a transient notice, not a
        // drawer the owner opens: it neither closes nor is closed.
        for o in KINDS {
            if same_edge(o) && self.get(o).is_open() {
                self.close(o, now);
            }
        }
        let out = self.motions.map_or(M_DEFAULT_SPATIAL, |m| m.0);
        if k != Kind::Osd {
            self.at_work = false;
        }
        self.came |= !self.get(k).is_open();
        let d = self.get_mut(k);
        d.why = Some(why);
        d.shown.go_with(1.0, out, now);
    }

    /// **The pointer is over an edge** (`None`: over none), on a widget's slot or on its empty
    /// part. Only the empty part opens that edge's hover drawer; a widget's click wins there.
    pub fn hover_edge(&mut self, over: Option<Side>, on_widget: bool, now: f64) {
        self.hover_edge_if(over, on_widget, now, false);
    }

    /// [`hover_edge`](Self::hover_edge) for the drawers that hover by their edge: all of them in
    /// the Bar layout, otherwise those moved off the edge the Frame's band rules know.
    pub fn hover_edge_moved(&mut self, over: Option<Side>, on_widget: bool, now: f64) {
        self.hover_edge_if(over, on_widget, now, true);
    }

    fn hover_edge_if(&mut self, over: Option<Side>, on_widget: bool, now: f64, moved_only: bool) {
        let side = over.filter(|_| !on_widget);
        let hover = [Kind::Dashboard, Kind::Osd, Kind::Utilities].into_iter();
        let by = |k: &Kind| Some(self.edges[index(*k)]) == side && (!moved_only || self.hovers_by_edge(*k)) && self.in_trigger(*k);
        match hover.filter(by).find(|k| !self.get(*k).is_open()) {
            Some(k) => {
                if self.held(Waiter::Drawer(k), self.delays[index(k)].unwrap_or(self.hover_delay), now) {
                    self.open(k, Why::Hover, now);
                }
            }
            None => self.cancel(|w| matches!(w, Waiter::Drawer(_))),
        }
    }

    fn in_trigger(&self, k: Kind) -> bool {
        match (self.along, self.ranges[index(k)]) {
            (Some(a), Some((lo, hi))) => a >= lo && a < hi,
            _ => true,
        }
    }

    /// Whether the pointer has rested on `who` for `delay`; the first call starts the clock.
    fn held(&mut self, who: Waiter, delay: f64, now: f64) -> bool {
        let since = match self.wait {
            Some(w) if w.who == who => w.since,
            _ => {
                self.wait = Some(Wait { who, since: now, delay });
                now
            }
        };
        let done = now - since >= delay;
        if done {
            self.wait = None;
        }
        done
    }

    fn cancel(&mut self, which: impl Fn(Waiter) -> bool) {
        if self.wait.is_some_and(|w| which(w.who)) {
            self.wait = None;
        }
    }

    /// **A hover widget's panel may open**: the pointer has rested on widget `on` (its edge and
    /// place in the edge's list; `None`: on none) for the shell's hover delay.
    pub fn panel_ready(&mut self, on: Option<(Side, usize)>, now: f64) -> bool {
        match on {
            Some((s, i)) => self.held(Waiter::Panel(s, i), self.hover_delay, now),
            None => {
                self.cancel(|w| matches!(w, Waiter::Panel(..)));
                false
            }
        }
    }

    /// **The panel that is out may show another part** (`None`: the pointer is on none, or on its own).
    pub fn part_ready(&mut self, part: Option<u64>, now: f64) -> bool {
        match part {
            Some(p) => self.held(Waiter::Part(p), SWITCH_MS.min(self.grace), now),
            None => {
                self.cancel(|w| matches!(w, Waiter::Part(_)));
                false
            }
        }
    }

    /// The panel of what the pointer is `on` was sent away by a press on it.
    pub fn hush(&mut self, on: (Side, usize, u64)) {
        self.quiet = Some(on);
    }

    /// Whether the panel of what the pointer is `on` now was sent away by a press, the pointer not having left
    /// it since.
    pub fn hushed(&mut self, on: Option<(Side, usize, u64)>) -> bool {
        if self.quiet != on {
            self.quiet = None;
        }
        self.quiet.is_some()
    }

    /// Something the pointer opened was pressed in.
    pub fn pressed(&mut self) {
        self.at_work = true;
    }

    /// **Whether what the pointer opened goes**, the pointer at `at` and off it: not while it is `held`, not
    /// while the pointer comes nearer to `body`, and then not for [`Drawers::grace`] ms.
    fn left(&mut self, i: usize, on: bool, at: Option<(f32, f32)>, body: &Box2, now: f64) -> bool {
        if on {
            self.leaving[i] = None;
            return false;
        }
        let far = at.map_or(f32::INFINITY, |p| distance(body, p));
        if self.held {
            // Watched all the same: let go of with the pointer elsewhere, nothing else would say so.
            self.leaving[i] = Some(Leaving { since: now, near: far });
            return false;
        }
        let l = self.leaving[i].get_or_insert(Leaving { since: now, near: far });
        if far < l.near - 1.0 {
            *l = Leaving { since: now, near: far };
        }
        let gone = now - l.since >= self.grace * if self.at_work { AT_WORK } else { 1.0 };
        if gone {
            self.leaving[i] = None;
            self.at_work = false;
        }
        gone
    }

    /// **Whether a widget's panel the pointer opened goes**: the pointer at `at`, `on` its widget or its drawer or
    /// on neither. The drawer rests at `z.widget` on `side`, painted there yet or on its way.
    pub fn panel_left(&mut self, on: bool, side: Side, at: Option<(f32, f32)>, z: &Zones, now: f64) -> bool {
        let fresh = z.widget.is_empty() && self.grace > 0.0;
        let on = on || fresh || at.is_some_and(|(x, y)| ground(&z.widget, &z.hole, side, z.slack).contains(x, y));
        self.left(PANEL, on, at, &z.widget, now)
    }

    /// Whether a panel's wait has run out: the shell asks [`panel_ready`](Self::panel_ready) again.
    pub fn panel_due(&self, now: f64) -> bool {
        self.wait.is_some_and(|w| matches!(w.who, Waiter::Panel(..) | Waiter::Part(_)) && now >= w.since + w.delay)
    }

    /// **The trigger ranges, from where the drawers rest** (`z`), the monitor's size and the px
    /// per logical px: call when the zones or the settings change.
    pub fn set_triggers(&mut self, z: &Zones, screen: (f32, f32), px: f32) {
        for k in [Kind::Dashboard, Kind::Osd, Kind::Utilities] {
            let i = index(k);
            let horizontal = matches!(self.edges[i], Side::Top | Side::Bottom);
            let full = if horizontal { screen.0 } else { screen.1 };
            let rest = match k {
                Kind::Dashboard => z.dashboard,
                Kind::Osd => z.osd,
                _ => z.utilities,
            };
            self.ranges[i] = Some(match self.triggers[i] {
                Trigger::Span if horizontal => (rest.l, rest.r),
                Trigger::Span => (rest.t, rest.b),
                Trigger::Edge => (0.0, full),
                // shortcut: thirds of the edge, not the widgets' packed zones; upgrade if the owner wants them.
                Trigger::Zone => {
                    let third = full / 3.0;
                    let n = self.zones[i] as usize as f32;
                    (n * third, (n + 1.0) * third)
                }
                Trigger::Area => (self.areas[i].0 * px, (self.areas[i].0 + self.areas[i].1) * px),
            });
        }
    }

    /// Whether `k` hovers by its edge (the Bar layout, or moved off its default) rather than by
    /// the Frame's band rules.
    fn hovers_by_edge(&self, k: Kind) -> bool {
        self.by_edge || self.edges[index(k)] != default_edge(k)
    }

    /// **The shell's drawer settings, applied** (every config apply): each fixed drawer's switch
    /// and edge; in the Bar layout hover goes by edge alone.
    pub fn apply_shell(&mut self, s: &crate::model::shell_config::ShellSettings) {
        for (k, d) in crate::model::shell_config::DRAWERS_KINDS.iter().zip(&s.drawers) {
            self.set_edge(*k, d.edge);
            self.zones[index(*k)] = d.zone;
            self.triggers[index(*k)] = d.trigger;
            self.areas[index(*k)] = (d.trigger_area.0 as f32, d.trigger_area.1 as f32);
            self.delays[index(*k)] = d.hover_delay;
            if let Some(on) = self.enabled.get_mut(index(*k)) {
                *on = d.on;
            }
        }
        self.hover_delay = s.hover_delay;
        self.grace = s.hover_grace;
        self.by_edge = true;
        for (b, e) in self.bands.iter_mut().zip(&s.edges) {
            if b.hides != e.hides() {
                b.hides = e.hides();
                b.wait = None;
                // Live, the pointer is at the settings window: it is simply so.
                b.shown.snap(!b.hides as u8 as f64);
            }
        }
    }

    /// The zone of its edge `k` comes out of.
    pub fn zone(&self, k: Kind) -> Zone {
        self.zones[index(k)]
    }

    /// The edge `k` comes out of.
    pub fn edge(&self, k: Kind) -> Side {
        self.edges[index(k)]
    }

    /// Whether `k` hovers by its edge and the pointer is on it.
    fn on_edge(&self, k: Kind) -> bool {
        self.hovers_by_edge(k) && self.over == Some(self.edge(k))
    }

    /// Close a drawer. caelestia's bar hides on the emphasized curve; drawers slide back on
    /// the same spatial curve they came out on.
    pub fn close(&mut self, k: Kind, now: f64) {
        let own: Motion = if k == Kind::Popout { M_EMPHASIZED } else { M_DEFAULT_SPATIAL };
        let m = self.motions.map_or(own, |m| m.1);
        // The next one that opens is not left yet.
        match k {
            Kind::Dashboard => self.leaving[0] = None,
            Kind::Osd => self.leaving[1] = None,
            Kind::Utilities => self.leaving[2] = None,
            _ => self.leaving[PANEL] = None,
        }
        let d = self.get_mut(k);
        d.why = None;
        d.shown.go_with(0.0, m, now);
    }

    /// A key or click toggles: out by request if hidden, back if out.
    pub fn toggle(&mut self, k: Kind, now: f64) {
        if self.get(k).is_open() {
            self.close(k, now);
        } else {
            // The launcher and the session menu take the keyboard; only one of them at a time.
            if k == Kind::Launcher {
                self.close(Kind::Session, now);
            }
            if k == Kind::Session {
                self.close(Kind::Launcher, now);
            }
            self.open(k, Why::Asked { visited: false }, now);
        }
    }

    /// [`toggle`](Self::toggle) by a press on a button that is drawn: a switch that is off keeps a drawer
    /// from coming by itself or by a key, never from a hand that points at it.
    pub fn press(&mut self, k: Kind, now: f64) {
        let switches = std::mem::replace(&mut self.enabled, [true; 6]);
        self.toggle(k, now);
        self.enabled = switches;
    }

    /// Esc, or a click outside every drawer: everything asked for goes back.
    pub fn dismiss(&mut self, now: f64) {
        for k in KINDS {
            if matches!(self.get(k).why, Some(Why::Asked { .. })) {
                self.close(k, now);
            }
        }
    }

    /// The OSD on a volume or brightness change.
    pub fn event_osd(&mut self, now: f64) {
        match self.osd.why {
            Some(Why::Hover) | Some(Why::Asked { .. }) => {}
            _ => self.open(Kind::Osd, Why::Event { until_ms: now + OSD_HIDE_MS }, now),
        }
    }

    /// **The pointer moved** to (`x`, `y`), or left the monitor (`None`). Applies the hover
    /// rules: open on entering a drawer's edge zone, close a hovered drawer on leaving it.
    pub fn pointer(&mut self, at: Option<(f32, f32)>, z: &Zones, now: f64) {
        let edges = self.edges;
        let inside = |k: Kind, b: &Box2| at.is_some_and(|(x, y)| ground(b, &z.hole, edges[index(k)], z.slack).contains(x, y));
        // Dashboard: the top band above it (and the drawer itself once out).
        let over_dash_edge = !self.hovers_by_edge(Kind::Dashboard) && at.is_some_and(|(x, y)| {
            y < z.hole.t.max(2.0) && x >= z.dashboard.l - z.slack && x < z.dashboard.r + z.slack
        });
        let over_dash = over_dash_edge || (self.dashboard.shown.target() > 0.0 && inside(Kind::Dashboard, &z.dashboard)) || self.on_edge(Kind::Dashboard);
        self.hover_rule(Kind::Dashboard, over_dash_edge, over_dash, at, &z.dashboard, now);
        // OSD: the right band within its height.
        let over_osd_edge = !self.hovers_by_edge(Kind::Osd) && at.is_some_and(|(x, y)| x >= z.hole.r && y >= z.osd.t - z.slack && y < z.osd.b + z.slack);
        let over_osd = over_osd_edge || (self.osd.shown.target() > 0.0 && inside(Kind::Osd, &z.osd)) || self.on_edge(Kind::Osd);
        if !self.utilities.is_open() {
            self.hover_rule(Kind::Osd, over_osd_edge, over_osd, at, &z.osd, now);
        }
        // Utilities: the bottom band near the bottom-right corner.
        let over_util_edge = !self.hovers_by_edge(Kind::Utilities) && at.is_some_and(|(x, y)| y >= z.hole.b - z.slack && x >= z.utilities.l - z.slack && x >= z.hole.r - z.utilities.w() - z.slack);
        let over_util = over_util_edge || (self.utilities.shown.target() > 0.0 && inside(Kind::Utilities, &z.utilities)) || self.on_edge(Kind::Utilities);
        self.hover_rule(Kind::Utilities, over_util_edge, over_util, at, &z.utilities, now);
        // A key-opened drawer the pointer has visited closes when the pointer leaves it.
        if let Some(Why::Asked { visited }) = self.dashboard.why {
            if over_dash && !visited {
                self.dashboard.why = Some(Why::Asked { visited: true });
            } else if visited && self.left(0, over_dash, at, &z.dashboard, now) {
                self.close(Kind::Dashboard, now);
            }
        }
    }

    fn hover_rule(&mut self, k: Kind, edge: bool, over: bool, at: Option<(f32, f32)>, body: &Box2, now: f64) {
        let i = match k {
            Kind::Dashboard => 0,
            Kind::Osd => 1,
            _ => 2,
        };
        match self.get(k).why {
            None if edge => self.open(k, Why::Hover, now),
            Some(Why::Hover) => {
                if self.left(i, over, at, body, now) {
                    self.close(k, now);
                }
            }
            Some(Why::Event { .. }) if over => self.get_mut(k).why = Some(Why::Hover),
            _ => {}
        }
    }

    /// Time passes: event-shown drawers whose time is up go back.
    pub fn tick(&mut self, now: f64) {
        // A pointer at rest in a trigger opens its drawer when the delay is up.
        if let Some(Wait { who: Waiter::Drawer(k), since, delay }) = self.wait {
            if now >= since + delay {
                self.wait = None;
                self.open(k, Why::Hover, now);
            }
        }
        for k in KINDS {
            if let Some(Why::Event { until_ms }) = self.get(k).why {
                if now >= until_ms {
                    self.close(k, now);
                }
            }
        }
    }

    /// Whether any reveal still moves.
    pub fn moving(&self, now: f64) -> bool {
        KINDS.iter().any(|k| self.get(*k).shown.running(now)) || self.bands.iter().any(|b| b.shown.running(now))
    }

    /// The soonest moment something will change without input (an event timeout), if any.
    pub fn next_deadline(&self) -> Option<f64> {
        KINDS
            .iter()
            .filter_map(|k| match self.get(*k).why {
                Some(Why::Event { until_ms }) => Some(until_ms),
                _ => None,
            })
            .chain(self.wait.map(|w| w.since + w.delay))
            .reduce(f64::min)
    }

    /// Whether the pointer must be followed everywhere, not only over the frame: a drawer is
    /// out on hover (or a key-opened dashboard was visited), and leaving it across the desktop,
    /// or crossing the desktop into it while it still slides, must be seen.
    pub fn watching(&self) -> bool {
        KINDS.iter().any(|k| matches!(self.get(*k).why, Some(Why::Hover)))
            // A panel its widget's hover opened is only watched while the pointer is off it.
            || self.leaving[PANEL].is_some()
            || matches!(self.dashboard.why, Some(Why::Asked { visited: true }))
    }

    /// Whether the keyboard belongs to the frame (the launcher or the session menu is out).
    pub fn wants_keyboard(&self) -> bool {
        self.launcher.is_open() || self.session.is_open()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zones() -> Zones {
        let hole = Box2::new(60.0, 32.0, 1910.0, 1070.0);
        Zones {
            hole,
            dashboard: Box2::new(560.0, 32.0, 1410.0, 520.0),
            osd: Box2::new(1840.0, 400.0, 1910.0, 700.0),
            utilities: Box2::new(1480.0, 800.0, 1910.0, 1070.0),
            widget: Box2::default(),
            slack: 25.0,
        }
    }

    #[test]
    fn the_dashboard_opens_on_the_top_band_and_closes_when_left() {
        let mut d = Drawers::new(1.0);
        let z = zones();
        d.pointer(Some((900.0, 10.0)), &z, 0.0);
        assert_eq!(d.dashboard.why, Some(Why::Hover));
        d.pointer(Some((900.0, 300.0)), &z, 100.0);
        assert!(d.dashboard.is_open(), "inside the drawer it stays");
        d.pointer(Some((300.0, 700.0)), &z, 200.0);
        assert!(!d.dashboard.is_open());
        // The top band away from the dashboard opens nothing.
        d.pointer(Some((200.0, 10.0)), &z, 300.0);
        assert!(!d.dashboard.is_open());
    }

    #[test]
    fn a_hovered_drawer_keeps_a_rounding_of_slack_around_it() {
        let mut d = Drawers::new(1.0);
        let z = zones();
        d.pointer(Some((900.0, 10.0)), &z, 0.0);
        d.pointer(Some((900.0, 540.0)), &z, 100.0);
        d.pointer(Some((1425.0, 300.0)), &z, 150.0);
        assert!(d.dashboard.is_open(), "within border.rounding of it, it stays");
        d.pointer(Some((900.0, 560.0)), &z, 200.0);
        assert!(!d.dashboard.is_open());
        assert!(!d.watching());
    }

    #[test]
    fn a_key_opened_dashboard_stays_until_visited_and_left() {
        let mut d = Drawers::new(1.0);
        let z = zones();
        d.toggle(Kind::Dashboard, 0.0);
        d.pointer(Some((300.0, 700.0)), &z, 10.0);
        assert!(d.dashboard.is_open());
        d.pointer(Some((900.0, 300.0)), &z, 20.0);
        d.pointer(Some((300.0, 700.0)), &z, 30.0);
        assert!(!d.dashboard.is_open());
    }

    #[test]
    fn the_osd_shows_on_an_event_and_hides_after_two_seconds_unless_hovered() {
        let mut d = Drawers::new(1.0);
        d.event_osd(0.0);
        d.tick(1999.0);
        assert!(d.osd.is_open());
        d.tick(2000.0);
        assert!(!d.osd.is_open());
        d.event_osd(3000.0);
        d.pointer(Some((1915.0, 500.0)), &zones(), 3100.0);
        d.tick(6000.0);
        assert!(d.osd.is_open(), "hovered, it stays");
    }

    #[test]
    fn launcher_and_session_never_hold_the_keyboard_together() {
        let mut d = Drawers::new(1.0);
        d.toggle(Kind::Launcher, 0.0);
        d.toggle(Kind::Session, 1.0);
        assert!(!d.launcher.is_open() && d.session.is_open());
        assert!(d.wants_keyboard());
        d.dismiss(2.0);
        assert!(!d.wants_keyboard());
    }

    /// The panel of a skin that stands 18 px off its band, 20 px of slack round it: the gap between.
    fn standing_off() -> Zones {
        let mut z = zones();
        z.dashboard = Box2::new(560.0, 80.0, 1410.0, 520.0);
        z.widget = Box2::new(200.0, 100.0, 500.0, 300.0);
        z.slack = 4.0;
        z
    }

    #[test]
    fn the_strip_between_a_drawer_and_its_edge_is_the_drawers() {
        let mut d = Drawers::new(1.0);
        d.grace = 300.0;
        let z = standing_off();
        d.pointer(Some((900.0, 10.0)), &z, 0.0);
        d.pointer(Some((900.0, 60.0)), &z, 10.0);
        d.pointer(Some((900.0, 60.0)), &z, 9000.0);
        assert!(d.dashboard.is_open(), "resting in the gap, it stays");
    }

    #[test]
    fn a_drawer_outlives_the_pointer_by_the_grace_and_a_pointer_that_comes_back_keeps_it() {
        let mut d = Drawers::new(1.0);
        d.grace = 300.0;
        let z = zones();
        d.pointer(Some((900.0, 10.0)), &z, 0.0);
        d.pointer(Some((900.0, 700.0)), &z, 100.0);
        d.pointer(None, &z, 390.0);
        assert!(d.dashboard.is_open() && d.watching());
        d.pointer(Some((900.0, 300.0)), &z, 395.0);
        d.pointer(Some((900.0, 700.0)), &z, 1000.0);
        d.pointer(Some((900.0, 700.0)), &z, 1299.0);
        assert!(d.dashboard.is_open(), "the count began anew");
        d.pointer(Some((900.0, 700.0)), &z, 1300.0);
        assert!(!d.dashboard.is_open());
    }

    #[test]
    fn a_slow_hand_on_its_way_to_a_panel_never_loses_it() {
        let mut d = Drawers::new(1.0);
        d.grace = 300.0;
        let mut z = standing_off();
        // Far to the side of the panel, in the desktop: 4 px every 200 ms, nearer each time.
        z.widget = Box2::new(200.0, 600.0, 500.0, 800.0);
        for i in 0..60 {
            let at = Some((900.0 - 4.0 * i as f32, 400.0));
            assert!(!d.panel_left(false, Side::Top, at, &z, 200.0 * i as f64), "step {i}");
        }
        // It stops: the grace, and away.
        assert!(!d.panel_left(false, Side::Top, Some((664.0, 400.0)), &z, 12_000.0));
        assert!(d.watching(), "off its panel it is watched");
        assert!(d.panel_left(false, Side::Top, Some((664.0, 400.0)), &z, 12_200.0));
        assert!(!d.watching());
    }

    #[test]
    fn a_held_slider_a_menu_or_a_panel_not_painted_yet_lets_nothing_go() {
        let mut d = Drawers::new(1.0);
        d.grace = 1.0;
        let mut z = zones();
        d.pointer(Some((900.0, 10.0)), &z, 0.0);
        d.held = true;
        d.pointer(Some((900.0, 900.0)), &z, 5000.0);
        assert!(d.dashboard.is_open());
        d.held = false;
        d.pointer(Some((900.0, 900.0)), &z, 5001.0);
        d.pointer(Some((900.0, 900.0)), &z, 5002.0);
        assert!(!d.dashboard.is_open(), "let go of, it goes");
        z.widget = Box2::new(200.0, 100.0, 500.0, 300.0);
        d.held = true;
        assert!(!d.panel_left(false, Side::Top, Some((900.0, 900.0)), &z, 5500.0));
        assert!(d.watching(), "a menu closed far from its panel: the pointer is still looked for");
        d.held = false;
        assert!(d.panel_left(false, Side::Top, Some((900.0, 900.0)), &z, 5502.0));
        z.widget = Box2::default();
        assert!(!d.panel_left(false, Side::Top, Some((900.0, 900.0)), &z, 6000.0), "an empty rest: it has only just been asked for");
    }

    #[test]
    fn a_hand_that_pressed_something_may_wander_off_longer() {
        let mut d = Drawers::new(1.0);
        d.grace = 300.0;
        let z = zones();
        d.pointer(Some((900.0, 10.0)), &z, 0.0);
        d.pressed();
        d.pointer(Some((100.0, 900.0)), &z, 1000.0);
        d.pointer(Some((100.0, 900.0)), &z, 2100.0);
        assert!(d.dashboard.is_open());
        d.pointer(Some((100.0, 900.0)), &z, 2200.0);
        assert!(!d.dashboard.is_open());
    }

    #[test]
    fn a_panel_sent_away_by_a_press_waits_for_the_pointer_to_leave_its_widget() {
        let mut d = Drawers::new(1.0);
        d.hush((Side::Top, 2, 7));
        assert!(d.hushed(Some((Side::Top, 2, 7))) && d.hushed(Some((Side::Top, 2, 7))));
        assert!(!d.hushed(Some((Side::Top, 2, 8))), "another task of the same widget");
        assert!(!d.hushed(Some((Side::Top, 2, 7))), "it was left");
        d.hush((Side::Top, 2, 0));
        assert!(!d.hushed(None) && !d.hushed(Some((Side::Top, 2, 0))));
    }

    #[test]
    fn passing_over_a_neighbour_does_not_change_what_a_panel_shows() {
        let mut d = Drawers::new(1.0);
        d.grace = 300.0;
        assert!(!d.part_ready(Some(7), 0.0));
        assert!(!d.part_ready(Some(8), 100.0), "another neighbour: its own wait");
        assert!(!d.part_ready(None, 150.0));
        assert!(!d.part_ready(Some(8), 160.0) && !d.panel_due(280.0));
        assert!(d.panel_due(290.0) && d.part_ready(Some(8), 290.0));
    }

    #[test]
    fn a_disabled_drawer_never_opens() {
        let mut d = Drawers::new(1.0);
        d.enabled[0] = false;
        d.toggle(Kind::Dashboard, 0.0);
        assert!(!d.dashboard.is_open());
    }

    #[test]
    fn reveals_run_for_half_a_second_and_snap_with_animations_off() {
        let mut d = Drawers::new(1.0);
        d.toggle(Kind::Launcher, 0.0);
        assert!(d.moving(499.0) && !d.moving(500.0));
        let mut off = Drawers::new(0.0);
        off.toggle(Kind::Launcher, 0.0);
        assert!(!off.moving(0.0));
        assert_eq!(off.launcher.shown.at(0.0), 1.0);
    }
}
