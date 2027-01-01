//! **The shell's window pair** (ADR 0009, 0011; one-shell): per monitor, the picture and the
//! catcher, and the state they share. There is one look - Amber, [`crate::shell::widgets::preset`] -
//! on every edge; the Frame's blob, hole, fillet, shadow and scrim are gone.
//!
//! Per monitor there are two windows of ours:
//!
//! * **the picture** - the whole monitor, composed (DirectComposition), click-through
//!   ([`overlay::EX_CLICK_THROUGH`]): the bands and every drawer that is out, drawn on the
//!   render thread through the Kit and [`gfx`];
//! * **the catcher** - the same rectangle, layered at alpha 1, its window region cut to the
//!   bands and the drawers that are out. It takes the mouse there and the keyboard while the
//!   launcher or the session menu is out; everywhere else the desktop and its windows get every
//!   click.
//!
//! The pair exists while any edge is on ([`hosting`]); the top band's application bar is
//! `shell::appbars`' and takes the bar's mouse (`bar::wnd_proc`).
//!
//! State lives behind one lock ([`STATE`]): the pump thread writes input and data, the
//! render thread reads it to paint and writes back what it laid out (hit boxes, the
//! catcher's region, the hover zones). Drawing never happens on the pump thread.

pub mod dash;
pub mod drawers_paint;
pub mod gfx;
pub mod glyphs;
pub mod launcher_ui;
pub mod look;
pub mod notifs;
pub mod paint;
pub mod panels;
pub mod shelf_ui;
pub mod sys_link;
pub mod thumb;
pub mod tray_link;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DELETE, VK_DOWN, VK_END,
    VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SWP_ASYNCWINDOWPOS,
    DefWindowProcW, DestroyWindow, GetCursorPos, SWP_NOMOVE, SWP_NOSIZE, GetForegroundWindow, GetWindowTextW, SetForegroundWindow,
    SetLayeredWindowAttributes, SetWindowPos, ShowWindow, LWA_ALPHA, MA_NOACTIVATE, SWP_NOACTIVATE,
    WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONUP,
    WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WS_EX_LAYERED,
    WS_EX_NOREDIRECTIONBITMAP, GetWindow, IsWindowVisible, WindowFromPoint, GW_HWNDNEXT, HWND_BOTTOM, SWP_NOZORDER,
    SWP_SHOWWINDOW, WINDOWPOS, WINDOW_EX_STYLE, WM_WINDOWPOSCHANGING, WS_EX_TOPMOST,
};

use crate::model::bar::BarSnapshot;
use crate::model::config::Config;
use crate::model::bar_widgets::{Panel, Zone};
use crate::model::drawers::{Drawers, Kind, Why, Zones};
use crate::model::ease::{Anim, M_DEFAULT_SPATIAL};
use crate::model::frame::{Box2, Measure};
use crate::model::shell_layout::{self, Layout, Monitor};
use crate::model::ids::MonitorId;
use crate::model::shell_config::Side;
use crate::model::material::{self, Scheme};
use crate::model::skin::{Life, Skin};
use crate::shell::monitors::MonitorInfo;
use crate::shell::{overlay, zorder};

// ------------------------------------------------------------------------------ settings

/// The frame's settings, resolved from `[frame]` (logical pixels).
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// What the shell is made of.
    pub skin: Skin,
    /// The resolved shell settings: edges (state, thickness, widgets), drawers, style.
    pub shell: crate::model::shell_config::ShellSettings,
    pub rounding: f32,
    pub smoothing: f32,
    pub anim_scale: f64,
    /// `[frame] scale`: every size times this, on top of the monitor's DPI.
    pub ui_scale: f32,
    /// dashboard, launcher, session, osd, utilities, popouts (in [`Kind`] order), notifications.
    pub enabled: [bool; 6],
    pub notifications: bool,
    pub win_opens_launcher: bool,
    pub dangerous: bool,
    pub workspaces: usize,
    /// Percent a volume or brightness verb moves by.
    pub step: u32,
    pub weather_location: String,
    pub avatar: String,
    pub tray: crate::model::tray_place::Tray,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            skin: Skin::Amber,
            shell: crate::model::shell_config::resolve(&Config::default()),
            rounding: 25.0,
            smoothing: 20.0,
            anim_scale: 1.0,
            ui_scale: 1.0,
            enabled: [true; 6],
            notifications: true,
            win_opens_launcher: true,
            dangerous: false,
            workspaces: 5,
            step: 10,
            weather_location: String::new(),
            avatar: String::new(),
            tray: Default::default(),
        }
    }
}

// ------------------------------------------------------------------------------ state

/// What a press or a hover landed on, recorded by the painter.
#[derive(Clone, Debug, PartialEq)]
pub enum Hit {
    Logo,
    /// A workspace of this monitor (its index on the strip).
    Workspace(usize),
    /// A window's icon in the workspace pill.
    Window { workspace: usize, window: crate::model::ids::WindowId },
    /// The workspace pill as a whole (the wheel).
    Pill,
    ActiveWindow,
    Tray(u64),
    /// The chevron at the tray's top: the curtain's popout.
    TrayCurtain,
    Clock,
    Power,
    // Dashboard
    Tab(usize),
    Tabs,
    MediaPrevious,
    MediaPlayPause,
    MediaNext,
    CalendarPrevious,
    CalendarNext,
    CalendarToday,
    Calendar,
    WorkspaceTile(usize),
    // Launcher
    LauncherItem(usize),
    LauncherClear,
    LauncherList,
    // Session
    SessionButton(usize),
    // OSD
    Slider(Slider, Box2),
    BrightnessSchedule,
    /// The schedule panel's "Automatic" switch.
    BrightnessAuto,
    // Popouts
    PowerMode(u8),
    WifiToggle,
    BluetoothToggle,
    /// The curtain: a mode by its place in `tray_place::MODES`, an icon (clicked and hovered
    /// as in the bar), a program's pin and hide toggles by its name.
    TrayMode(usize),
    CurtainIcon(u64),
    TrayPin(String),
    TrayHide(String),
    /// An entry of a tray icon's own menu, in its popout: the icon, the entry's place.
    TrayMenu(u64, usize),
    /// A Tasks group's panel: a window's thumbnail, by the group's key and its place in the group; the cross on
    /// it; the program's speaker, another window of it, its pin, all of it closed.
    Thumb(u64, usize),
    ThumbClose(u64, usize),
    GroupMute(u64),
    /// A habit of that program, taken up or dropped.
    GroupHold(u64, crate::model::automation::Habit),
    GroupNew(u64),
    GroupPin(u64),
    GroupClose(u64),
    /// A press on a managed task (or thumbnail) that may be carried to a workspace pill: the window and where it was pressed.
    Carry(crate::model::ids::WindowId, (f32, f32)),
    // Utilities
    KeepAwake,
    Toggle(usize),
    WifiNetwork(usize),
    /// A paired device of the Bluetooth popout.
    BtDevice(usize),
    OpenSettings(&'static str),
    // Notifications
    NotifClose(u64),
    NotifExpand(u64),
    NotifAction(u64, usize),
    Notif(u64),
    // The bar's panels
    Panel(panels::Ctl),
    /// A slider of a panel, with its track, for the drag.
    Level(panels::Level, Box2),
    // The shelf's drawer
    Shelf(shelf_ui::Ctl),
    /// A column's empty space in the shelf drawer: where its rest place is (device px) and the
    /// scale, for a marquee.
    Lasso(Box2, f32),
    /// Inside a drawer, on nothing that acts: swallowed, closes nothing.
    Inert,
    /// Beside what a skin of its own has open: a click sends it away.
    Away,
    /// The stickers' day or night.
    Night,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slider {
    Volume,
    Brightness,
}

/// The readings the shell's widgets and drawers show (`bar_data` groups): system, audio,
/// radios, power, media, brightness.
pub const DATA_GROUPS: u32 = 1 | 2 | 4 | 8 | 16 | 64;

/// The widget a bar panel's drawer hangs from: where it opened, so the painter can keep the
/// drawer there while it slides in and out.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetAt {
    /// The widget's place in the config's list.
    pub index: usize,
    pub kind: Kind,
    pub side: Side,
    /// Its zone on its edge, and its span along the edge (the monitor's pixels): what the drawer
    /// is aligned to.
    pub zone: crate::model::bar_widgets::Zone,
    pub anchor: (f32, f32),
    /// What it shows when it is icon-only on its edge: the drawer says it.
    pub text: String,
    /// Where the drawer was last painted (the monitor's pixels): what a press is "on it" by.
    pub at: Box2,
    /// Opened by the pointer resting on the widget: the pointer leaving closes it. Not a
    /// `Why::Hover`, so nothing polls the cursor while it is out.
    pub by_hover: bool,
    /// Which popout the drawer shows (the tray, network, Bluetooth, battery and active-window panels
    /// share one drawer); `None` for every other panel.
    pub item: Option<u64>,
}

/// One monitor's frame.
pub struct Mon {
    pub id: MonitorId,
    pub bounds: RECT,
    pub scale: f32,
    pub w: i32,
    pub h: i32,
    picture: isize,
    catcher: isize,
    pub drawers: Drawers,
    pub widget: Option<WidgetAt>,
    pub zones: Zones,
    /// What the painter laid out, last frame: where each thing that acts stands.
    pub hits: Vec<(Box2, Hit)>,
    /// The edges' boxes as last painted (band or rim): where a zone's bindings answer.
    pub edges: [Option<Box2>; 4],
    /// How far out each edge is, 0 away to 1 whole: what every painter of this frame goes by (ADR 0023).
    pub out: [f32; 4],
    /// The catcher's region as the painter wants it, and as it was last applied.
    pub region: Vec<Box2>,
    region_applied: Vec<Box2>,
    /// Where the two back buffers hold paint (clear and present only that).
    fp: crate::model::repaint::Footprints,
    /// The pointer over this monitor, in its device pixels, if it is over the frame.
    pub pointer: Option<(f32, f32)>,
    /// Where the pointer was when a hover panel started waiting out the delay.
    pub wait_at: Option<(f32, f32)>,
    /// The hovered hit, for state layers.
    pub hover: Option<Hit>,
    /// Dashboard: the tab, the indicator's and the page's position (in tabs).
    pub tab: usize,
    pub tab_anim: Anim,
    /// The workspace indicator's active marker: top and bottom edges (px) on the one motion
    /// model (leading and trailing curves), and when it was last stepped (ms).
    pub pill: Option<crate::model::ease::Span>,
    pub pill_at: f64,
    /// The month the calendar shows, as months from now.
    pub month_offset: i32,
    /// The OSD shows the brightness schedule beside its sliders.
    pub schedule_open: bool,
    /// Something it shows changed: paint at the next pass.
    pub dirty: bool,
    pub dragging: Option<Hit>,
    /// Where each tray icon was drawn (monitor pixels), and what was last told the host.
    pub tray_rects: Vec<(u64, Box2)>,
    tray_told: Vec<(u64, Box2)>,
    /// The band the Tray widget stands in (the monitor's pixels): where the host says the taskbar is.
    pub tray_bar: Option<Box2>,
    /// Hidden behind a fullscreen program.
    aside: bool,
    /// What of the skin still moves.
    pub life: Life,
    /// Only the skin moved: what is written on it stands as it was.
    fx_only: bool,
    /// A widget of its edges moved: the picture over the windows is drawn again, not the empty desk's.
    band: bool,
    /// Which picture stands as it was in the paint this very pass makes: the one over the windows, the
    /// one under them.
    pub still: (bool, bool),
    /// The drawers out, and the rectangles left to the shader, as the last writing had them.
    pub outs: Vec<crate::shell::skin::Out>,
    marks: Vec<Box2>,
    /// What a skin of its own keeps between frames.
    pub look: look::Look,
    /// The empty desk's shell, under every window ([`Skin::stage`]).
    pub low: Low,
    sight: Sight,
    /// Where a notification drag began (x).
    drag_from: f32,
}

/// What keeps a monitor's glass live ([`crate::shell::behind`]).
#[derive(Default)]
struct Sight {
    /// Something behind it changed since it was last made.
    moved: bool,
    /// That is all there is to the paint this very pass makes.
    alone: bool,
    /// When it was last made anew.
    at: f64,
    /// The buffer behind the one on show has all but what is behind the glass as it is now.
    even: bool,
    /// Where windows are watched under it, device px.
    glass: Vec<Box2>,
    /// A float was pulled under a band.
    float: bool,
}

/// **The layer under every window**: the wallpaper's own dress on an empty desk, with a catcher of its own
/// where it takes a click. Bottom-most, so whatever window there is stands over it and is held by its own
/// title bar: a dialog, a float, a sticky one, one NiriWin does not manage.
#[derive(Default)]
pub struct Low {
    picture: isize,
    catcher: isize,
    pub hits: Vec<(Box2, Hit)>,
    pub region: Vec<Box2>,
    region_applied: Vec<Box2>,
    fp: crate::model::repaint::Footprints,
    /// Something of it is on the picture.
    pub shown: bool,
    /// How far right and down Glass wrote on it, device px.
    far: Option<(f32, f32)>,
    /// Glass's at rest, as last written; `None` while anything of it moves.
    rest: Option<look::Stage>,
    /// Only its loads changed since.
    pub load: bool,
    /// The buffer behind the one on show has all but the loads as they are now.
    even: bool,
}

impl Mon {
    /// What stands at a point: the shell over the windows first, then the one under them.
    fn hit(&self, x: f32, y: f32) -> Option<Hit> {
        self.hits.iter().rev().chain(self.low.hits.iter().rev()).find(|(b, _)| b.contains(x, y)).map(|(_, h)| h.clone())
    }

    /// The picture window (DWM thumbnails are drawn on it).
    pub fn picture_hwnd(&self) -> isize {
        self.picture
    }

    /// A monitor with no windows, for drawing the shell offscreen (the golden tests).
    /// The widget whose drawer is out.
    pub fn open_widget(&self) -> Option<&WidgetAt> {
        self.widget.as_ref().filter(|w| self.drawers.get(w.kind).is_open())
    }

    /// Close the widget's drawer.
    fn close_widget(&mut self, now: f64) {
        if let Some(w) = &self.widget {
            self.drawers.close(w.kind, now);
        }
    }

    /// Open `kind` out of `side`; the widget's drawer that was out makes way.
    fn open_drawer(&mut self, kind: Kind, side: Side, now: f64) {
        self.close_widget(now);
        self.zones.widget = Box2::default();
        self.drawers.set_edge(kind, side);
        self.drawers.open(kind, Why::Asked { visited: false }, now);
    }

    pub fn offscreen(id: MonitorId, w: i32, h: i32, scale: f32) -> Mon {
        let a = Anim::new(0.0, M_DEFAULT_SPATIAL);
        Mon {
            id,
            bounds: RECT { left: 0, top: 0, right: w, bottom: h },
            scale,
            w,
            h,
            picture: 0,
            catcher: 0,
            drawers: Drawers::new(1.0),
            widget: None,
            zones: Zones::default(),
            hits: Vec::new(),
            edges: [None; 4],
            out: [1.0; 4],
            region: Vec::new(),
            region_applied: Vec::new(),
            fp: Default::default(),
            pointer: None,
            wait_at: None,
            hover: None,
            tab: 0,
            tab_anim: a,
            pill: None,
            pill_at: 0.0,
            month_offset: 0,
            schedule_open: false,
            dirty: true,
            dragging: None,
            tray_rects: Vec::new(),
            tray_told: Vec::new(),
            tray_bar: None,
            aside: false,
            life: Life::default(),
            fx_only: false,
            band: false,
            still: (false, false),
            outs: Vec::new(),
            marks: Vec::new(),
            look: Default::default(),
            low: Default::default(),
            sight: Default::default(),
            drag_from: 0.0,
        }
    }
}

/// Draw `monitor`'s frame through `kit` as the render thread would (offscreen shots).
pub fn paint_offscreen(kit: &crate::shell::paint::Kit, monitor: MonitorId, now: f64) {
    let mut st = state();
    if hosting() {
        paint_band(kit, &mut st, monitor, now, None, None);
    }
}

/// **The configurator's monitor mock**: the edges of `shell` drawn on a `w` x `h` picture at `scale`,
/// as the render thread would draw a monitor, on a monitor id no real one has. The live frame state
/// is put back afterwards. With `hover` (a point of the picture) the widget under it opens its panel's
/// drawer, `ms` into its opening; the drawer's rectangle comes back.
pub fn paint_draft(kit: &crate::shell::paint::Kit, skin: Skin, whole: bool, shell: crate::model::shell_config::ShellSettings, w: i32, h: i32, scale: f32, outline: Option<(f32, f32)>, show_open: Option<crate::shell::mock::ShowOpen>) -> (Option<Box2>, Vec<crate::shell::mock::MockHit>) {
    let monitor = crate::shell::mock::MOCK_MONITOR;
    crate::shell::widgets::preset::forget_motion(monitor);
    let mut st = state();
    let mut mon = Mon::offscreen(monitor, w, h, scale);
    // The picture is what is edited: an edge that hides itself stands out in it, under a mark.
    let hides = shell.edges.clone().map(|e| e.hides());
    let mut shell = shell;
    shell.edges.iter_mut().for_each(|e| e.auto_hide = false);
    mon.drawers.apply_shell(&shell);
    let snaps = crate::shell::bar::snapshot_of(monitor).into_iter().collect();
    let live = (std::mem::replace(&mut st.settings.shell, shell), std::mem::replace(&mut st.mons, vec![mon]), std::mem::replace(&mut st.snaps, snaps), std::mem::replace(&mut st.settings.skin, skin));
    // The preview is a picture: always at rest, never animated.
    crate::shell::dress::set_unit(scale);
    if skin.own() {
        paint_own(kit, &mut st, 0, f64::MAX, outline, show_open);
    } else if skin != Skin::Amber {
        // Glass without its shader: the same bodies, drawn.
        let colours = crate::shell::bar::style_now().1;
        crate::shell::skin::dressed(skin, colours, || paint_band(kit, &mut st, monitor, f64::MAX, outline, show_open));
    } else {
        paint_band(kit, &mut st, monitor, f64::MAX, outline, show_open);
    }
    for (e, _) in st.mons[0].edges.iter().zip(hides).filter(|(_, hides)| *hides && whole) {
        if let Some(b) = e {
            mark_hiding(kit, b, w as f32, scale);
        }
    }
    let drawer = st.mons[0].open_widget().map(|w| w.at);
    // The widgets as laid out (not the "+N" slots): where the configurator's hits are.
    let hits = verdict(&st.mons[0], None).0.into_iter().filter(|s| s.more.is_empty()).map(|s| crate::shell::mock::MockHit { side: s.side, index: s.index, at: s.at }).collect();
    crate::shell::widgets::preset::keep_edges(monitor, &[]);
    (st.settings.shell, st.mons, st.snaps, st.settings.skin) = live;
    (drawer, hits)
}

/// The mock's mark of an edge that hides itself: dashes along its side that faces the desktop.
fn mark_hiding(kit: &crate::shell::paint::Kit, b: &Box2, w: f32, scale: f32) {
    let (thick, dash) = ((2.0 * scale).max(1.5), 14.0 * scale.max(0.5));
    let accent = crate::shell::bar::style_now().1.accent;
    let flat = b.w() > b.h();
    let (len, at) = if flat { (b.w(), if b.t <= 0.0 { b.b - thick } else { b.t }) } else { (b.h(), if b.r < w { b.r - thick } else { b.l }) };
    for i in 0..(len / (dash * 2.0)).ceil() as usize {
        let from = i as f32 * dash * 2.0;
        let long = dash.min(len - from);
        if flat {
            kit.fill_rect(b.l + from, at, long, thick, accent, 1.0);
        } else {
            kit.fill_rect(at, b.t + from, thick, long, accent, 1.0);
        }
    }
}

/// **The Bar layout's picture of `monitor`**: the bar's band on the monitor's own, and the
/// catcher cut to it.
fn paint_band(kit: &crate::shell::paint::Kit, st: &mut State, monitor: MonitorId, now: f64, outline: Option<(f32, f32)>, show_open: Option<crate::shell::mock::ShowOpen>) {
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return };
    let m = &mut st.mons[idx];
    m.region.clear();
    m.hits.clear();
    m.dirty = false;
    m.out = m.drawers.bands(now);
    let (x, y, h) = paint_edges(kit, st, monitor, now);
    open_shown(st, idx, show_open);
    point_at(kit, st, idx, outline);
    let m = &mut st.mons[idx];
    if h > 0 {
        m.region.insert(0, Box2::new(x as f32, y as f32, (x + m.w) as f32, (y + h) as f32));
    }
    // A panel's drawer out of its edge, over the desktop.
    paint::hosted_drawer(kit, st, idx, (y + h) as f32, now);
}

/// The configurator's mock: the selected target is drawn open (opened at time 0, painted at rest).
fn open_shown(st: &mut State, idx: usize, show_open: Option<crate::shell::mock::ShowOpen>) {
    match show_open {
        Some(crate::shell::mock::ShowOpen::Widget(i)) => {
            let (slots, _) = verdict(&st.mons[idx], None);
            if let Some(sl) = slots.iter().find(|s| s.index == i) {
                // A selected Tasks widget shows the panel of a group the machine has now (its own windows are not the preview's).
                let tasks = (sl.kind == crate::model::bar_widgets::Kind::Tasks).then(crate::shell::task_windows::a_group).flatten().map(Panel::Group);
                if let Some(panel) = tasks.or_else(|| panel_at(&st.mons[idx], sl, None, (sl.at.l + sl.at.r) / 2.0, (sl.at.t + sl.at.b) / 2.0)) {
                    open_panel(&mut st.mons[idx], sl, panel, false, 0.0);
                }
            }
        }
        Some(crate::shell::mock::ShowOpen::Drawer(i)) => {
            if let Some(&kind) = crate::model::shell_config::DRAWERS_KINDS.get(i) {
                let side = st.mons[idx].drawers.edge(kind);
                st.mons[idx].open_drawer(kind, side, 0.0);
            }
        }
        None => {}
    }
}

/// The configurator's mock: hover only outlines the widget, or the empty zone, under the pointer.
fn point_at(kit: &crate::shell::paint::Kit, st: &State, idx: usize, outline: Option<(f32, f32)>) {
    if let Some((px, py)) = outline {
        // Hover only outlines the widget under the pointer.
        use crate::model::shell_pointer::Under;
        let (slots, under) = verdict(&st.mons[idx], Some((px, py)));
        if let Under::Slot(n) | Under::Part { slot: Some(n), .. } = under {
            let b = slots[n].at;
            let accent = crate::shell::bar::style_now().1.accent;
            kit.stroke_round_rect(b.l, b.t, b.r - b.l, b.b - b.t, 2.0, 1.5 * st.mons[idx].scale, accent, 1.0);
        } else if let Some((side, zone)) = crate::model::shell_pointer::zone_at(&st.mons[idx].edges, px, py) {
            // The empty strip or a rim: the zone a click would select.
            if let Some(e) = st.mons[idx].edges[side as usize] {
                let third = if matches!(side, crate::model::shell_config::Side::Top | crate::model::shell_config::Side::Bottom) { e.w() / 3.0 } else { e.h() / 3.0 };
                let (zx, zy, zw, zh) = if matches!(side, crate::model::shell_config::Side::Top | crate::model::shell_config::Side::Bottom) {
                    (e.l + third * zone as usize as f32, e.t, third, e.h())
                } else {
                    (e.l, e.t + third * zone as usize as f32, e.w(), third)
                };
                let accent = crate::shell::bar::style_now().1.accent;
                kit.stroke_round_rect(zx, zy, zw, zh, 2.0, 1.5 * st.mons[idx].scale, accent, 1.0);
            }
        }
    }
}

/// **The edges, on the one widget painter**: each edge that is on gets its rim or band filled and
/// its widgets drawn by the Amber look ([`crate::shell::widgets::preset`]); its rectangle joins the
/// catcher's region and its slots are the pointer resolution's. Returns the top band's corner and
/// height.
fn paint_edges(kit: &crate::shell::paint::Kit, st: &mut State, monitor: MonitorId, now: f64) -> (i32, i32, i32) {
    use crate::model::shell_config::{EdgeState, Side, SIDES};
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return (0, 0, 0) };
    let s = st.settings.shell.clone();
    let tray_side = SIDES.into_iter().find(|&sd| s.edge(sd).state.is_on() && s.edge(sd).widgets.iter().any(|w| w.enabled && w.kind == crate::model::bar_widgets::Kind::Tray));
    // The zones of a content drag stand on the edge the Shelf does, else on the top.
    let shelf_side = SIDES
        .into_iter()
        .find(|&sd| s.edge(sd).state.is_on() && s.edge(sd).widgets.iter().any(|w| w.enabled && w.kind == crate::model::bar_widgets::Kind::Shelf))
        .unwrap_or(Side::Top);
    let (w, h, scale) = (st.mons[idx].w as f32, st.mons[idx].h as f32, st.mons[idx].scale);
    let ui = st.settings.ui_scale;
    let mon = Monitor { ui_scale: ui, rounding: st.settings.rounding, smoothing: st.settings.smoothing, ..Monitor::new(w, h, scale / ui) };
    let out = st.mons[idx].out;
    let mut l = shell_layout::layout_out(&s, &mon, out);
    // The side edges start where the painted top band ends: it is `scale` pixels high, while
    // `scale / ui` would put them lower under `[shell] scale`, leaving a strip of desktop between.
    let top_full = (s.top_thickness() as f32 * scale).round();
    let top_px = shell_layout::seen(top_full, out[0]);
    for side in [Side::Left, Side::Right] {
        if let Some(r) = l.edges[side as usize].as_mut() {
            r.t = top_px;
        }
    }
    if let Some(r) = l.edges[0].as_mut().filter(|_| s.edge(Side::Top).hides()) {
        // No bar of the system's: it stands on the screen's own edge, as thick as it is painted.
        *r = Box2::new(0.0, top_px - top_full, w, top_px);
    }
    st.mons[idx].edges = l.edges;
    let skin = st.settings.skin;
    let own = skin.own();
    let (style, colours) = crate::shell::bar::style_now();
    let mut region = Vec::new();
    for side in SIDES {
        let Some(r) = l.edges[side as usize] else { continue };
        // Every edge that is on is drawn, a rim as well as a band; the top is the bar's own band.
        if own {
            if s.edge(side).state == EdgeState::Rim {
                crate::shell::dress::rim(kit, &crate::shell::dress::now(), side, r, scale);
            }
            region.push(r);
        } else if side != Side::Top && s.edge(side).state.is_on() {
            // (A skin makes them itself; its look has no hairline either.)
            if crate::shell::skin::drawing().is_none() {
                kit.fill_rect(r.l, r.t, r.w(), r.h(), colours.background, 1.0);
            }
            // The hairline on the side facing the desktop, as the top band has it: the opening's outline.
            if style.hairline {
                let (x, y, lw, lh) = match side {
                    Side::Left => (r.r.round() - 1.0, r.t, 1.0, r.h()),
                    Side::Right => (r.l.round(), r.t, 1.0, r.h()),
                    _ => (r.l, r.t.round(), r.w(), 1.0),
                };
                kit.fill_rect(x, y, lw, lh, colours.stroke, 1.0);
            }
            region.push(r);
        }
    }
    let open = |side| st.mons[idx].open_widget().filter(|w| w.side == side).map(|w| w.index);
    let mut preset = Vec::new();
    if !own && top_px > 0.0 {
        preset.push(crate::shell::widgets::preset::Preset {
            monitor,
            side: Side::Top,
            thickness: top_full as i32,
            width: st.mons[idx].w,
            open: open(Side::Top),
            at: s.edge(Side::Top).hides().then_some((0, (top_px - top_full) as i32)),
            widgets: Vec::new(),
            zones: shelf_side == Side::Top,
            band: Default::default(),
        });
    }
    for side in SIDES.into_iter().filter(|sd| own || *sd != Side::Top) {
        let e = s.edge(side);
        let (Some(r), true) = (l.edges[side as usize], e.state == crate::model::shell_config::EdgeState::Band && e.widgets.iter().any(|w| w.enabled)) else { continue };
        let vertical = matches!(side, Side::Left | Side::Right);
        // In a skin of its own the widgets stand in its lane of the band.
        let r = if own {
            let (off, high) = skin.lane(side, f64::from(if vertical { r.w() } else { r.h() } / scale));
            let (off, high) = (off as f32 * scale, high as f32 * scale);
            match side {
                Side::Top => Box2::new(r.l, r.t + off, r.r, r.t + off + high),
                Side::Bottom => Box2::new(r.l, r.b - off - high, r.r, r.b - off),
                Side::Left => Box2::new(r.l + off, r.t, r.l + off + high, r.b),
                Side::Right => Box2::new(r.r - off - high, r.t, r.r - off, r.b),
            }
        } else {
            r
        };
        preset.push(crate::shell::widgets::preset::Preset {
            monitor,
            side,
            thickness: (if vertical { r.w() } else { r.h() }).round() as i32,
            width: (if vertical { r.h() } else { r.w() }).round() as i32,
            open: open(side),
            at: Some((r.l.round() as i32, r.t.round() as i32)),
            widgets: e.widgets.clone(),
            zones: shelf_side == side,
            band: Default::default(),
        });
    }
    crate::shell::widgets::preset::keep_edges(monitor, &preset.iter().map(|p| p.side).collect::<Vec<_>>());
    crate::shell::widgets::preset::set_title(&st.focus_title);
    for p in &preset {
        crate::shell::widgets::preset::paint_band(kit, p, scale);
    }
    let band = preset.iter().find(|p| p.side == Side::Top).map_or((0, 0, 0), |p| p.band.get());
    let _ = now;
    let m = &mut st.mons[idx];
    m.region.extend(region);
    // Where the tray icons stand for the host.
    m.tray_rects.clear();
    m.tray_rects.extend(crate::shell::widgets::preset::tray_rects(monitor));
    m.tray_bar = tray_side.and_then(|sd| l.edges[sd as usize]);
    band
}

/// **A press on an edge widget** (any button or wheel step): the widget under the point, on
/// whichever edge, answers with the binding it was given - the same action the top bar's
/// widgets send. Unbound, it keeps its own behaviour (landing, layer, shelf, a custom
/// button's command). Whether the press was on a widget, so the frame's own handling skips it.
pub fn edge_input(id: MonitorId, x: f32, y: f32, button: crate::model::bar_widgets::Button) -> bool {
    use crate::model::bar_widgets::Button as B;
    use crate::shell::widgets::preset::Spot as P;
    let found = {
        let st = state();
        let Some(m) = st.mons.iter().find(|m| m.id == id) else { return false };
        let Found { slot: Some(at), part } = under_in(m, x, y) else {
            // The empty strip or a rim (nothing else of the frame stands there): the zone's binding.
            let zone = (!m.hits.iter().any(|(b, _)| b.contains(x, y))).then(|| crate::model::shell_pointer::zone_at(&m.edges, x, y)).flatten();
            let action = zone.and_then(|(side, zone)| crate::model::shell_pointer::binding(st.settings.shell.edge(side), zone, None, false, button));
            drop(st);
            return match (action, zone) {
                (Some(a), _) => {
                    run_action(id, a);
                    true
                }
                (None, Some((side, _))) if button == B::Right => {
                    desk_menu(id, side, None);
                    true
                }
                _ => false,
            };
        };
        // What was pressed inside the widget: the painter's spots.
        let (lands, window) = match part {
            Some(P::Workspace { ws, .. }) => (Some(ws), None),
            Some(P::Column { ws, window, .. } | P::Float { ws, window, .. }) => (Some(ws), Some(window)),
            Some(P::Tray { key, .. }) => (Some(key as usize), None),
            _ => (None, None),
        };
        let w = st.settings.shell.edge(at.side).widgets.get(at.index).cloned();
        let panel = panel_at(m, &at, part.as_ref(), x, y);
        let task = match part {
            Some(P::Task { request, new, up, down, key, many, ident, .. }) => Some((request, new, up, down, key.filter(|_| many), ident)),
            _ => None,
        };
        let hidden = match part {
            Some(P::TasksMore { shown, .. }) => Some(shown),
            _ => None,
        };
        let at = anchored(&at, part.as_ref());
        w.map(|w| (w, lands, at, window, panel, task, hidden))
    };
    let Some((w, lands, slot, window, panel, task, hidden)) = found else { return false };
    // A Tasks widget's own "+N": the tasks that did not fit, as a list.
    if let (B::Left, Some(shown), None) = (button, hidden, w.action(B::Left)) {
        crate::shell::task_menu::open_hidden(menu_at(id, slot.side), id, &w, shown);
        return true;
    }
    // A task's own behaviour (a binding on the widget's left button wins over it).
    if let (Some((request, _, up, down, key, _)), None) = (task, w.action(button)) {
        // A click-mode widget opens a group's panel on the left button instead (press_widget).
        let own = match button {
            B::Left if key.is_some() && w.open_mode() == crate::model::bar_widgets::Open::Click => None,
            B::Left => request,
            B::WheelUp => up,
            B::WheelDown => down,
            _ => None,
        };
        if let Some(r) = own {
            if button == B::Left {
                // What it asked for is done: the previews go, and stay away while the pointer rests there.
                hush_widget(id, &slot, panel);
                click_task(id, r);
                return true;
            }
            run_task(id, r);
            return true;
        }
    }
    // Middle: another instance (a program with no identity offers nothing, and the click is spent).
    if let (B::Middle, Some((_, new, ..)), None) = (button, task, w.action(B::Middle)) {
        if let Some(r) = new {
            run_task(id, r);
        }
        return true;
    }
    // Right: the task's menu, or what the widget has instead of it (a binding on its right button wins over both).
    if let (B::Right, Some((.., ident)), None) = (button, task, w.action(B::Right)) {
        // Its previews make way: the menu stands where they do.
        hush_widget(id, &slot, panel);
        match right_of(id, &w, ident) {
            Some(r) => run_task(id, r),
            None => crate::shell::task_menu::open(menu_at(id, slot.side), id, &w, widget_flat(slot.side, slot.index).0, ident),
        }
        return true;
    }
    // A zone's "+N" pill: a click opens the drawer with the widgets that did not fit; it has no
    // bindings of its own, and an unbound wheel stays the frame's.
    if !slot.more.is_empty() {
        match button {
            B::Left => open_overflow(id, &slot),
            B::WheelUp | B::WheelDown => return false,
            _ => {}
        }
        return true;
    }
    press_widget(id, &w, &slot, lands, window, button, panel)
}

/// What hangs from the widget at `slot` goes, and stays away while the pointer rests there.
fn hush_widget(id: MonitorId, slot: &crate::model::shell_slots::Slot, panel: Option<Panel>) {
    if let Some(m) = state().mons.iter_mut().find(|m| m.id == id) {
        m.close_widget(now_ms());
        m.drawers.hush((slot.side, slot.index, panel.and_then(|p| p.popout_item()).unwrap_or(0)));
        m.dirty = true;
    }
    crate::shell::bar_panel::changed();
}

/// Where a menu asked for on the band `side` stands: at the pointer, off the band.
fn menu_at(id: MonitorId, side: Side) -> crate::shell::menu::Ask {
    crate::shell::menu::Ask { clear: crate::shell::task_menu::band(id, side), ..crate::shell::menu::Ask::here(0) }
}

/// The desk's menu on the band `side`, or on a widget of it (`on`: its name).
fn desk_menu(id: MonitorId, side: Side, on: Option<&'static str>) {
    crate::shell::bar_panel::close();
    crate::shell::task_menu::open_desk(menu_at(id, side), id, on);
}

/// What a right click on the task `ident` of `w` does at once; `None`: its menu.
fn right_of(id: MonitorId, w: &crate::model::bar_widgets::Widget, ident: crate::model::tasks::Ident) -> Option<crate::model::tasks::Request> {
    let s = w.task_settings();
    let facts = state().snaps.iter().find(|s| s.monitor == id).map(|s| s.tasks.clone())?;
    let tasks = crate::model::tasks::fold(&facts, &crate::shell::task_windows::eligible(), &s, id);
    crate::model::tasks::right(crate::model::tasks::find(&tasks, ident)?, &s, shift_down())
}

/// **A click on a tray icon** goes to its program; the menu it answers with is in our clothes, with Shift its own.
pub(crate) fn tray_click(id: MonitorId, key: u64, side: Option<Side>, button: Button) {
    let ask = side.map_or(crate::shell::menu::Ask::here(0), |s| menu_at(id, s));
    match button {
        Button::Left => crate::shell::tray_menu::pop_left(key, ask, shift_down()),
        Button::Right => {
            crate::shell::bar_panel::close();
            crate::shell::tray_menu::pop(key, ask, shift_down());
        }
        Button::Middle => crate::shell::tray_host::click(key, crate::shell::tray_host::TrayButton::Middle, ask.at.0, ask.at.1),
    }
}

/// **The slot as the panel hangs from it**: a press on the tray's chevron or one of its icons
/// opens beside that part, not centred on the whole widget.
fn anchored(slot: &crate::model::shell_slots::Slot, part: Option<&crate::shell::widgets::preset::Spot>) -> crate::model::shell_slots::Slot {
    use crate::shell::widgets::preset::Spot;
    match part {
        Some(p @ (Spot::Curtain { .. } | Spot::Tray { .. })) => {
            let r = p.at();
            crate::model::shell_slots::Slot { at: Box2::new(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32), ..slot.clone() }
        }
        _ => slot.clone(),
    }
}

/// A task menu's «move to workspace»: the model moves that window on this monitor.
pub(crate) fn ask_move(monitor: MonitorId, window: crate::model::ids::WindowId, workspace: usize) {
    ask(monitor, crate::model::events::BarSpot::MoveWindow { window, workspace });
}

/// **A left click on a task**: the model's focus, while something it does not manage is in front, is brought
/// forward and not put away. What a menu or another button asks is what it says ([`run_task`]).
pub(crate) fn click_task(id: MonitorId, request: crate::model::tasks::Request) {
    match request {
        crate::model::tasks::Request::Minimize(w) if crate::shell::task_windows::foreground() != w => {
            crate::shell::place::focus(w);
        }
        r => run_task(id, r),
    }
}

/// **What is asked of a task**: a managed window is the model's to land on, minimizing and bringing an
/// unmanaged one forward are the shell's.
pub(crate) fn run_task(id: MonitorId, request: crate::model::tasks::Request) {
    use crate::model::tasks::Request as R;
    match request {
        R::Land(w) | R::Restore(w) => ask(id, crate::model::events::BarSpot::Window(w)),
        R::Close(w) => {
            crate::shell::place::close(w);
        }
        R::Louder(exe, by) => {
            use crate::shell::bar_data::{command, current, Command};
            let step = state().settings.step as i32;
            if let Some(v) = current().voices.into_iter().find(|v| v.is(exe)) {
                let to = (v.level as i32 + step * by as i32).clamp(0, 100) as u32;
                command(Command::VoiceLevel(exe.into(), to));
                let name = std::path::Path::new(exe).file_stem().and_then(|s| s.to_str()).unwrap_or(exe).to_string();
                osd_notice("volume_up", format!("{name}  {to}"));
            }
        }
        R::Hushed(exe) => {
            use crate::shell::bar_data::{command, current, Command};
            if let Some(v) = current().voices.into_iter().find(|v| v.is(exe)) {
                command(Command::VoiceMute(exe.into(), !v.muted));
            }
        }
        r => crate::shell::task_windows::run(r),
    }
}

/// **A widget pressed**: what its bindings or its own behaviour do. `slot` is where it stands (or,
/// for a widget in the overflow drawer, the "+N" pill it came out of).
#[allow(clippy::too_many_arguments)]
fn press_widget(id: MonitorId, w: &crate::model::bar_widgets::Widget, slot: &crate::model::shell_slots::Slot, lands: Option<usize>, window: Option<crate::model::ids::WindowId>, button: crate::model::bar_widgets::Button, panel: Option<Panel>) -> bool {
    use crate::model::bar_widgets::Button as B;
    use crate::model::bar_widgets::Kind as K;
    use crate::model::events::BarSpot;
    // A tray icon's press goes to its program as Explorer would send it, bound or not.
    if w.kind == K::Tray {
        if let (Some(key), Some(b)) = (lands, match button { B::Left => Some(Button::Left), B::Right => Some(Button::Right), B::Middle => Some(Button::Middle), _ => None }) {
            tray_click(id, key as u64, Some(slot.side), b);
            return true;
        }
    }
    if let Some(action) = w.action(button) {
        run_action(id, action);
        return true;
    }
    match (button, w.kind) {
        // The Logo opens the launcher, on any edge; what is a summary of it, the dashboard.
        (B::Left, K::Logo) => press_drawer(Kind::Launcher),
        (B::Left, K::Dashboard | K::Weather | K::Notifications) => press_drawer(Kind::Dashboard),
        // A widget with a panel: its drawer grows out of its edge, centred on it. An icon-only
        // widget on a vertical edge gives its text to the drawer.
        (B::Left, k) if k.panel().is_some() => {
            let side = slot.side;
            let vertical = matches!(side, Side::Left | Side::Right);
            let anchor = if vertical { (slot.at.t, slot.at.b) } else { (slot.at.l, slot.at.r) };
            let text = if vertical && crate::model::shell_slots::vertical_form(k) == crate::model::shell_slots::Form::IconOnly {
                crate::shell::widgets::icon_only_text(k, &crate::shell::bar_data::current())
            } else {
                String::new()
            };
            if let Some(panel) = panel {
                crate::shell::bar_panel::toggle(id, slot.index, panel, side, slot.zone, anchor, &text);
            }
        }
        (B::Left, K::Workspaces) => {
            if let Some(workspace) = lands {
                ask(id, BarSpot::Land { workspace, window });
            }
        }
        // A floating window's icon: land on it.
        (B::Left, K::Floats) => {
            if let (Some(workspace), Some(window)) = (lands, window) {
                ask(id, BarSpot::Land { workspace, window: Some(window) });
            }
        }
        (B::Left, K::Layer) => ask(id, BarSpot::Layer),
        (B::Left, K::Shelf) => ask(id, BarSpot::Shelf),
        (B::Left, K::Custom) => {
            if !crate::shell::sources::launch(&w.command) {
                crate::shell::bar::note(format!("bar: custom button could not start `{}`", w.command));
            }
        }
        (B::WheelUp | B::WheelDown, K::Workspaces) => {
            ask(id, BarSpot::Act(if button == B::WheelUp { crate::model::actions::Action::WorkspaceUp } else { crate::model::actions::Action::WorkspaceDown }));
        }
        // No behaviour of its own: the widget's zone answers; an unbound wheel stays the frame's.
        _ => {
            let action = crate::model::shell_pointer::binding(state().settings.shell.edge(slot.side), slot.zone, Some(w), false, button);
            match action {
                Some(a) => run_action(id, a),
                // Nothing of its own: the desk's.
                None if button == B::Right => desk_menu(id, slot.side, Some(w.kind.title())),
                None if matches!(button, B::WheelUp | B::WheelDown) => return false,
                None => {}
            }
        }
    }
    true
}

/// **A bound action done**: the system levels are the shell's, whole; the model hears the rest.
fn run_action(id: MonitorId, action: crate::model::actions::Action) {
    let step = state().settings.step;
    if !crate::shell::levels::run(action, step) {
        ask(id, crate::model::events::BarSpot::Act(action));
    }
}

pub struct LauncherState {
    pub query: String,
    pub selected: usize,
    pub sel_anim: Anim,
}

pub struct State {
    pub settings: Settings,
    /// The role table the drawers' painters read; the colours are set from the Amber tokens.
    pub scheme: Scheme,
    pub mons: Vec<Mon>,
    pub snaps: Vec<BarSnapshot>,
    pub focus_title: String,
    pub focus_hwnd: isize,
    pub launcher: LauncherState,
    pub session_selected: usize,
    pub keep_awake_since: Option<std::time::SystemTime>,
}

/// `usermsg.h`'s, not in the crate's `WindowsAndMessaging` (the bar keeps the same constant).
const WM_MOUSELEAVE: u32 = 0x02A3;

/// The Bar layout is the shell: the pair of windows is the bar's (see the module doc).
static HOSTING: AtomicBool = AtomicBool::new(false);
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static STARTED: OnceLock<Instant> = OnceLock::new();
/// Bumped when anything every monitor shows changed (data, scheme, snapshot).
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// A trace of the frame's decisions, when `NIRIWIN_FRAME_LOG` is set (`data\\frame.log`).
pub fn trace(line: &str) {
    if !tracing() {
        return;
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::shell::log::data_dir().join("frame.log")) {
        let _ = writeln!(f, "{:>10.1} {line}", now_ms());
    }
}

/// Whether [`trace`] writes; callers that build a line check it first.
pub fn tracing() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NIRIWIN_FRAME_LOG").is_some())
}

/// The colour the drawers' role table grows from; Amber's colours replace what the painters read.
const BASE_SOURCE: u32 = 0x8A4B3E;

pub fn now_ms() -> f64 {
    STARTED.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// [`state`] for a window procedure: `None` while the lock is held (`sync` holds it across the
/// window calls that send it messages, on this very thread), never a wait.
fn try_state() -> Option<MutexGuard<'static, State>> {
    match STATE.get()?.try_lock() {
        Ok(g) => Some(g),
        Err(std::sync::TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

pub fn state() -> MutexGuard<'static, State> {
    let m = STATE.get_or_init(|| {
        Mutex::new(State {
            scheme: material::scheme(BASE_SOURCE, material::Variant::TonalSpot, true),
            settings: Settings::default(),
            mons: Vec::new(),
            snaps: Vec::new(),
            focus_title: String::new(),
            focus_hwnd: 0,
            launcher: LauncherState { query: String::new(), selected: 0, sel_anim: Anim::new(0.0, M_DEFAULT_SPATIAL) },
            session_selected: 0,
            keep_awake_since: None,
        })
    });
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Whether the shell has something on this pair of windows: any edge that is on. Set by `bar::configure`.
pub fn hosting() -> bool {
    HOSTING.load(Ordering::Relaxed)
}

pub fn set_hosting(on: bool) {
    HOSTING.store(on, Ordering::Relaxed);
}

/// Whether some edge hides itself, and whether no margin stands round the strip. Set by `bar::configure`.
pub fn set_hiding(hides: bool, flush: bool) {
    HIDES.store(hides, Ordering::Relaxed);
    FLUSH.store(flush, Ordering::Relaxed);
}

/// The catcher of `monitor`, if it has one.
pub fn catcher_of(monitor: MonitorId) -> Option<isize> {
    state().mons.iter().find(|m| m.id == monitor).map(|m| m.catcher)
}

impl Settings {
    /// The bands at `scale`, the painter's scale: the monitor's DPI times `ui_scale`.
    pub fn measure(&self, scale: f32) -> Measure {
        self.layout(scale, 0.0, 0.0).measure()
    }

    /// The frame's layout on a monitor of `w` x `h` ([`crate::model::shell_layout`]).
    fn layout(&self, scale: f32, w: f32, h: f32) -> Layout {
        let m = Monitor { ui_scale: self.ui_scale, rounding: self.rounding, smoothing: self.smoothing, ..Monitor::new(w, h, scale / self.ui_scale) };
        shell_layout::layout(&self.shell, &m)
    }
}

impl State {
    pub fn measure(&self, scale: f32) -> Measure {
        self.settings.measure(scale)
    }

    /// Each edge's thickness on monitor `idx` when it is out, device px.
    fn thick(&self, idx: usize) -> [f32; 4] {
        let (m, set) = (&self.mons[idx], &self.settings);
        let mut t = set.layout(m.scale, m.w as f32, m.h as f32).reserve;
        // The top one is painted at the painter's scale (`paint_edges`).
        t[0] = (set.shell.top_thickness() as f32 * m.scale).round();
        t
    }
}

// ------------------------------------------------------------------------------ the door

/// Apply the configuration: start, restyle or stop the frame. Called by
/// `config_io::spread` with every configuration the program takes.
pub fn configure(cfg: &Config) {
    let settings = settings_of(cfg);
    tray_link::set_tray(settings.tray.clone());
    {
        let mut st = state();
        trace("configure: locked");
        // The edges are part of the settings: a new height or thickness is a new frame to
        // paint, even with every frame setting the same (audit F-SHELL-7).
        st.mons.iter_mut().for_each(|m| {
            m.drawers.apply_shell(&settings.shell);
            m.dirty = true;
        });
        if st.settings != settings {
            let chosen = st.settings.skin != settings.skin;
            st.settings = settings;
            let scale = st.settings.anim_scale;
            let enabled = st.settings.enabled;
            let skin = st.settings.skin;
            for m in st.mons.iter_mut() {
                m.drawers.set_anim_scale(scale);
                m.drawers.enabled = enabled;
                m.drawers.motions = skin.drawers();
                if chosen {
                    m.look = Default::default();
                }
                m.life.still = scale <= 0.0;
                if chosen {
                    m.life.birth(now_ms());
                }
                m.tab_anim.set_scale(scale);
                m.dirty = true;
            }
        }
    }
    sync_hooks(cfg);
    apply_services(crate::model::services::wanted(&cfg.worn(), cfg.frame.win_opens_launcher));
    crate::shell::bar_data::want_frame(frame_groups(cfg), edge_groups(cfg));
    // The pair comes and goes with the edges that are on.
    sync(&crate::shell::monitors::enumerate());
}

/// The readings on the screen beside the bands' own ([`edge_groups`]), of `bar_data` and of `sysinfo`: all of
/// them with a `drawer` out or on the empty desk of a skin of its own, what is written on Glass's empty `desk`
/// ([`look::paint_low`]: the loads and the song; its weather keeps a pace of its own), none otherwise.
pub fn readings_out(skin: Skin, drawer: bool, desk: bool) -> (u32, u32) {
    use crate::shell::bar_data::Group as G;
    match () {
        _ if drawer || (desk && skin.own()) => (u32::MAX, u32::MAX),
        _ if desk => (G::System as u32 | G::Media as u32, 0),
        _ => (0, 0),
    }
}

/// What the widgets on the edges that are on read: on the screen whatever drawers are in.
pub fn edge_groups(cfg: &Config) -> u32 {
    let s = cfg.worn();
    crate::model::shell_config::SIDES.into_iter().map(|d| s.edge(d)).filter(|e| e.state.is_on()).fold(0, |g, e| g | crate::shell::bar::data_groups(&e.widgets))
}

/// **What the Frame shell shows, as reading groups**: every widget on an edge that is on, and
/// the drawers that are on - read from the start, so nothing waits for a first click to fill.
pub fn frame_groups(cfg: &Config) -> u32 {
    use crate::model::shell_config::{DRAWERS_KINDS, SIDES};
    use crate::shell::bar_data::Group as G;
    let s = cfg.worn();
    let mut groups = edge_groups(cfg);
    if s.desk {
        groups |= G::Media as u32 | G::System as u32;
    }
    if groups == 0 && !SIDES.iter().any(|d| s.edge(*d).state.is_on()) {
        return 0;
    }
    // What the switches of a drawer say: the utilities', and those on the dashboard of a skin of its own.
    let switches = G::Audio as u32 | G::Radios as u32 | G::Power as u32;
    for (k, d) in DRAWERS_KINDS.iter().zip(s.drawers.iter()) {
        if d.on {
            groups |= match k {
                Kind::Osd => G::Audio as u32 | G::Brightness as u32,
                Kind::Dashboard => G::Media as u32 | G::System as u32 | if cfg.frame.skin.own() { switches | G::Brightness as u32 } else { 0 },
                Kind::Utilities => switches,
                _ => 0,
            };
        }
    }
    groups
}

static OSD_HOOK: AtomicBool = AtomicBool::new(false);


/// **Nothing hooks what is not placed**: the volume and brightness watch (with the system's own
/// flyout hidden) runs while a layout is on and its OSD drawer is; notifications are taken while
/// a layout is on and its notifications drawer is.
fn sync_hooks(cfg: &Config) {
    let s = cfg.worn();
    let layout_on = crate::model::shell_config::SIDES.iter().any(|d| s.edge(*d).state.is_on());
    let drawer_on = |k| s.drawers[crate::model::shell_config::DRAWERS_KINDS.iter().position(|d| *d == k).unwrap_or(0)].on;
    notifs::set_on(layout_on && drawer_on(Kind::Notifications));
    let osd = layout_on && drawer_on(Kind::Osd);
    if OSD_HOOK.swap(osd, Ordering::Relaxed) != osd {
        if osd {
            crate::shell::osd_hook::start(|e| {
                // The level the system just reported is the reading: no poll to wait for.
                crate::shell::bar_data::update(|d| match e {
                    crate::shell::osd_hook::OsdEvent::Volume { level, muted } => d.volume = Some(((level * 100.0).round() as u32, muted)),
                    crate::shell::osd_hook::OsdEvent::Brightness(p) => d.brightness = Some(Some(u32::from(p))),
                });
                osd_event();
            });
            crate::shell::osd_hook::suppress_system_osd(true);
        } else {
            crate::shell::osd_hook::suppress_system_osd(false);
            crate::shell::osd_hook::stop();
        }
    }
}

/// **A service runs when something placed needs it**, in any setup ([`crate::model::services`]):
/// started or stopped on every configuration; each call is a no-op when nothing changed.
fn apply_services(w: crate::model::services::Services) {
    if w.tray {
        tray_link::start();
    } else {
        tray_link::stop();
    }
    sys_link::want_with(w.sysdata, w.radios, w.radios);
    if RADIOS.swap(w.radios, Ordering::Relaxed) != w.radios && w.radios {
        crate::shell::sysinfo::wifi_scan();
    }
    // Started by the picture that shows it ([`sound_shown`]).
    if !w.visualiser {
        hear(false);
    }
    crate::shell::media_art::want(w.media_art);
    if w.apps && !APPS.swap(true, Ordering::Relaxed) {
        crate::shell::apps::set_wake(|| data_changed());
        crate::shell::apps::refresh();
    } else if !w.apps {
        APPS.store(false, Ordering::Relaxed);
    }
    FOLLOW_TITLE.store(w.focus_title, Ordering::Relaxed);
    crate::shell::keyboard::set_win_tap(w.win_tap);
}

/// **The sound is listened to only while bars of it stand on screen** (`on`): an open loopback stream
/// and its analysis were half of what the program cost at rest.
fn hear(on: bool) {
    // Held over the start and the stop: two threads ask, and the last answer is the one that runs.
    let mut hearing = HEARING.lock().unwrap_or_else(|e| e.into_inner());
    if std::mem::replace(&mut *hearing, on) != on {
        if on {
            crate::shell::visualiser::start(60, || data_changed());
        } else {
            crate::shell::visualiser::stop();
        }
    }
}

/// Whether some monitor shows the sound: the dashboard's media page (until it has slid away), or a
/// thing of a shell's own.
fn sound_shown(st: &State, now: f64) -> bool {
    let own = st.settings.skin.own();
    st.mons.iter().any(|m| own && m.look.hears || crate::shell::frame::dash::media_shown(m) || m.tab == 1 && m.drawers.dashboard.shown.running(now))
}

static APPS: AtomicBool = AtomicBool::new(false);
/// Whether a Focused title widget is placed: the pump follows the foreground window's title.
static FOLLOW_TITLE: AtomicBool = AtomicBool::new(false);

fn settings_of(cfg: &Config) -> Settings {
    let f = &cfg.frame;
    let shell = cfg.worn();
    let on = |i: usize| shell.drawers[i].on;
    Settings {
        skin: f.skin,
        rounding: f.rounding as f32,
        smoothing: f.smoothing as f32,
        // "Animations off" in the program's own settings switches the frame's off too.
        anim_scale: if crate::shell::motion::reduced() { 0.0 } else { cfg.animations.scale },
        ui_scale: f.scale as f32,
        // dashboard, launcher, session, osd, utilities, popouts; the file's order has notifications fifth.
        enabled: [on(0), on(1), on(2), on(3), on(5), true],
        notifications: on(4),
        win_opens_launcher: f.win_opens_launcher,
        dangerous: f.dangerous_actions,
        workspaces: f.workspaces.clamp(1, 10) as usize,
        step: f.step,
        weather_location: f.weather_location.clone(),
        avatar: f.avatar.clone(),
        // The popout's own mode; each Tray widget filters by its own (`tray_link::shown`).
        tray: crate::model::tray_place::Tray { mode: cfg.tray_mode(), ..f.tray.clone() },
        shell,
    }
}

/// The desktop has another picture: Glass is made of it.
pub fn wallpaper_changed() {
    if hosting() && state().settings.skin == Skin::Glass {
        repaint_all();
    }
}

/// Whether the device refused Glass's shaders.
pub fn glass_broken() -> bool {
    BROKEN.load(Ordering::Relaxed)
}

/// A reading changed (`bar_data`, `sysinfo`, the tray). **At rest only what the bar shows
/// repaints**: with every drawer in, a CPU percentage that moved is not on screen, and the
/// frame would otherwise present a full-screen frame every two seconds for nothing.
pub fn data_changed() {
    if !hosting() {
        return;
    }
    let (own, desk) = {
        let st = state();
        (st.settings.skin.own(), st.mons.iter().any(|m| m.low.shown))
    };
    let drawer_out = state().mons.iter().any(|m| {
        crate::model::drawers::KINDS.iter().any(|k| m.drawers.get(*k).shown.target() > 0.0)
    }) || !notifs::list().is_empty();
    if drawer_out {
        repaint_all();
        return;
    }
    // Glass's empty desk at rest: the loads are one drop of it, and are drawn alone.
    static SEEN: Mutex<u64> = Mutex::new(0);
    static LOADS: Mutex<[Option<i32>; 2]> = Mutex::new([None; 2]);
    let alone = desk && !own && {
        let st = state();
        st.settings.skin == Skin::Glass && !st.settings.shell.edges.iter().any(|e| e.state.is_on() && e.widgets.iter().any(|w| w.enabled && w.kind == crate::model::bar_widgets::Kind::Sysmon))
    };
    if alone {
        let loads = look::loads();
        if std::mem::replace(&mut *LOADS.lock().unwrap_or_else(|e| e.into_inner()), loads) != loads {
            let ids: Vec<MonitorId> = state().mons.iter_mut().filter(|m| m.low.shown).map(|m| { m.low.load = true; m.id }).collect();
            ids.into_iter().for_each(crate::shell::curtain::frame_paint);
        }
    }
    // The bands' own readings, and what an empty desk's shell adds to them.
    let sig = crate::shell::widgets::signature() ^ (if desk && !alone { look::signature() } else { 0 });
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if *seen != sig {
        *seen = sig;
        drop(seen);
        repaint_all();
    }
}


/// Whether two snapshots draw the same widgets: the pills, the floats, the Shelf count and the
/// layer's state. The model republishes its picture on every pass, with a motion in it.
pub fn same_picture(a: &BarSnapshot, b: &BarSnapshot) -> bool {
    a.pills == b.pills && a.floats == b.floats && a.shelf == b.shelf && a.sunken == b.sunken && a.tasks == b.tasks
}

/// One monitor's bar snapshot (the model's workspaces and columns), as the bar gets it.
pub fn show(snapshot: &BarSnapshot) {
    if !hosting() {
        return;
    }
    let monitor = snapshot.monitor;
    {
        let mut st = state();
        match st.snaps.iter_mut().find(|s| s.monitor == monitor) {
            // The model republishes its picture on every pass; the same one is no repaint.
            Some(s) if same_picture(s, snapshot) => return,
            Some(s) => *s = snapshot.clone(),
            None => st.snaps.push(snapshot.clone()),
        }
        trace("repaint: snapshot");
        if let Some(m) = st.mons.iter_mut().find(|m| m.id == monitor) {
            m.dirty = true;
        }
    }
    crate::shell::curtain::frame_paint(monitor);
}

pub fn repaint_all() {
    trace("repaint: all");
    GENERATION.fetch_add(1, Ordering::Relaxed);
    let ids: Vec<MonitorId> = {
        let mut st = state();
        st.mons.iter_mut().for_each(|m| m.dirty = true);
        st.mons.iter().map(|m| m.id).collect()
    };
    for id in ids {
        crate::shell::curtain::frame_paint(id);
    }
}

// ------------------------------------------------------------------------------ monitors

const PICTURE_CLASS: windows::core::PCWSTR = w!("NiriWinFrame");
const CATCHER_CLASS: windows::core::PCWSTR = w!("NiriWinFrameInput");
const LOW_CLASS: windows::core::PCWSTR = w!("NiriWinDesk");
const LOW_CATCHER_CLASS: windows::core::PCWSTR = w!("NiriWinDeskInput");

fn hwnd(h: isize) -> HWND {
    HWND(h as *mut core::ffi::c_void)
}

/// **One frame per monitor**, made, moved or dropped to match `monitors`. A no-op while
/// the frame is off.
pub fn sync(monitors: &[MonitorInfo]) {
    if !hosting() {
        // Neither layout wants a pair: the Bar layout's goes with its bar.
        let mons: Vec<Mon> = std::mem::take(&mut state().mons);
        mons.iter().for_each(close_mon);
        return;
    }
    let mut gone: Vec<Mon> = Vec::new();
    let mut made: Vec<(MonitorId, isize, i32, i32)> = Vec::new();
    {
        let mut st = state();
        let ids: Vec<MonitorId> = monitors.iter().map(|m| m.id).collect();
        let mut i = 0;
        while i < st.mons.len() {
            if ids.contains(&st.mons[i].id) {
                i += 1;
            } else {
                gone.push(st.mons.remove(i));
            }
        }
        let scale_anim = st.settings.anim_scale;
        // The bar's band is in device pixels of the monitor, whatever `[frame] scale` says.
        let ui_scale = st.settings.ui_scale;
        let enabled = st.settings.enabled;
        let skin = st.settings.skin;
        for info in monitors {
            let b = info.bounds;
            let (w, h) = (b.right - b.left, b.bottom - b.top);
            let scale = info.dpi as f32 / 96.0 * ui_scale;
            match st.mons.iter_mut().find(|m| m.id == info.id) {
                Some(m) => {
                    if m.bounds != b || (m.scale - scale).abs() > 1e-3 {
                        m.bounds = b;
                        m.scale = scale;
                        m.w = w;
                        m.h = h;
                        m.dirty = true;
                        for x in [m.picture, m.catcher] {
                            zorder::put(hwnd(x), zorder::Tier::Shell, Some((b.left, b.top, w, h)), Default::default());
                        }
                        made.push((m.id, m.picture, w, h));
                    }
                }
                None => {
                    let Some(picture) = overlay::open(
                        PICTURE_CLASS,
                        w!("NiriWin frame"),
                        Some(picture_proc),
                        overlay::Brush::None,
                        overlay::EX_CLICK_THROUGH | WS_EX_NOREDIRECTIONBITMAP,
                        (b.left, b.top, w, h),
                    ) else {
                        continue;
                    };
                    let Some(catcher) = overlay::open(
                        CATCHER_CLASS,
                        w!("NiriWin frame input"),
                        Some(catcher_proc),
                        overlay::Brush::None,
                        overlay::EX_CATCHING | WS_EX_LAYERED,
                        (b.left, b.top, w, h),
                    ) else {
                        unsafe {
                            let _ = DestroyWindow(picture);
                        }
                        continue;
                    };
                    unsafe {
                        let _ = SetLayeredWindowAttributes(picture, COLORREF(0), overlay::CLICK_THROUGH_ALPHA, LWA_ALPHA);
                        // Alpha 1: invisible, and still hit - a layered window passes the mouse
                        // only where its alpha is zero.
                        let _ = SetLayeredWindowAttributes(catcher, COLORREF(0), 1, LWA_ALPHA);
                        // An empty region until the first paint says where the bands are.
                        let rgn = CreateRectRgn(0, 0, 0, 0);
                        SetWindowRgn(catcher, Some(rgn), false);
                    }
                    for x in [picture, catcher] {
                        zorder::put(x, zorder::Tier::Shell, Some((b.left, b.top, w, h)), SWP_SHOWWINDOW);
                    }
                    let mut drawers = Drawers::new(scale_anim);
                    drawers.enabled = enabled;
                    drawers.motions = skin.drawers();
                    drawers.apply_shell(&st.settings.shell);
                    let mut life = Life::default();
                    life.still = scale_anim <= 0.0;
                    life.birth(now_ms());
                    st.mons.push(Mon {
                        id: info.id,
                        bounds: b,
                        scale,
                        w,
                        h,
                        picture: picture.0 as isize,
                        catcher: catcher.0 as isize,
                        widget: None,
                        zones: Zones::default(),
                        hits: Vec::new(),
                        edges: [None; 4],
                        out: drawers.bands(0.0),
                        region: Vec::new(),
                        region_applied: Vec::new(),
                        fp: Default::default(),
                        pointer: None,
                        wait_at: None,
                        hover: None,
                        tab: 0,
                        tab_anim: Anim::new(0.0, M_DEFAULT_SPATIAL).with_scale(scale_anim),
                        pill: None,
                        pill_at: 0.0,
                        month_offset: 0,
                        schedule_open: false,
                        dirty: true,
                        dragging: None,
                        tray_rects: Vec::new(),
                        tray_told: Vec::new(),
                        tray_bar: None,
                        aside: false,
                        life,
                        fx_only: false,
                        band: false,
                        still: (false, false),
                        outs: Vec::new(),
                        marks: Vec::new(),
                        look: Default::default(),
                        low: Default::default(),
                        sight: Default::default(),
                        drag_from: 0.0,
                        drawers,
                    });
                    made.push((info.id, picture.0 as isize, w, h));
                }
            }
        }
    }
    for m in gone {
        close_mon(&m);
    }
    for (id, picture, w, h) in made {
        crate::shell::curtain::frame_sync(id, false, picture, w, h);
    }
    sync_low();
}

/// The layer under the windows, opened, moved or closed with the monitors and the skin.
fn sync_low() {
    let mut made = Vec::new();
    let mut gone = Vec::new();
    {
        let mut st = state();
        let wanted = st.settings.skin.stage();
        for m in st.mons.iter_mut() {
            if !wanted {
                if m.low.picture != 0 {
                    gone.push((m.id, std::mem::take(&mut m.low)));
                }
                continue;
            }
            let (x, y, w, h) = (m.bounds.left, m.bounds.top, m.w, m.h);
            if m.low.picture == 0 {
                // The family's styles but the one that keeps it on top.
                let under = |ex: WINDOW_EX_STYLE| WINDOW_EX_STYLE(ex.0 & !WS_EX_TOPMOST.0);
                let Some(picture) = overlay::open(LOW_CLASS, w!("NiriWin desk"), Some(low_picture_proc), overlay::Brush::None, under(overlay::EX_CLICK_THROUGH) | WS_EX_NOREDIRECTIONBITMAP, (x, y, w, h)) else { continue };
                let Some(catcher) = overlay::open(LOW_CATCHER_CLASS, w!("NiriWin desk input"), Some(low_catcher_proc), overlay::Brush::None, under(overlay::EX_CATCHING) | WS_EX_LAYERED, (x, y, w, h)) else {
                    unsafe {
                        let _ = DestroyWindow(picture);
                    }
                    continue;
                };
                unsafe {
                    let _ = SetLayeredWindowAttributes(picture, COLORREF(0), overlay::CLICK_THROUGH_ALPHA, LWA_ALPHA);
                    let _ = SetLayeredWindowAttributes(catcher, COLORREF(0), 1, LWA_ALPHA);
                    SetWindowRgn(catcher, Some(CreateRectRgn(0, 0, 0, 0)), false);
                    for h in [catcher, picture] {
                        let _ = SetWindowPos(h, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW);
                    }
                }
                m.low = Low { picture: picture.0 as isize, catcher: catcher.0 as isize, ..Default::default() };
            } else {
                let mut r = RECT::default();
                let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd(m.low.picture), &mut r) };
                if r == m.bounds {
                    continue;
                }
                for x in [m.low.catcher, m.low.picture] {
                    unsafe {
                        let _ = SetWindowPos(hwnd(x), Some(HWND_BOTTOM), m.bounds.left, m.bounds.top, w, h, SWP_NOACTIVATE);
                    }
                }
            }
            made.push((m.id, m.low.picture, w, h));
        }
    }
    for (id, low) in gone {
        crate::shell::curtain::frame_close(id, true);
        close_low(&low);
    }
    for (id, picture, w, h) in made {
        crate::shell::curtain::frame_sync(id, true, picture, w, h);
    }
}

fn close_low(low: &Low) {
    for h in [low.catcher, low.picture].into_iter().filter(|h| *h != 0) {
        unsafe {
            let _ = DestroyWindow(hwnd(h));
        }
    }
}

/// `monitor`'s picture under the windows and its corner on the screen, for the desk that slides with a
/// workspace switch.
pub fn under(monitor: MonitorId) -> Option<(HWND, (i32, i32))> {
    if !hosting() {
        return None;
    }
    state().mons.iter().find(|m| m.id == monitor && m.low.picture != 0).map(|m| (hwnd(m.low.picture), (m.bounds.left, m.bounds.top)))
}

fn close_mon(m: &Mon) {
    crate::shell::curtain::frame_close(m.id, false);
    crate::shell::behind::forget(m.id);
    close_low(&m.low);
    unsafe {
        let _ = DestroyWindow(hwnd(m.catcher));
        let _ = DestroyWindow(hwnd(m.picture));
    }
}

/// `monitor`'s frame picture, for a surface that must open just beneath it.
pub fn picture(monitor: MonitorId) -> Option<HWND> {
    if !hosting() {
        return None;
    }
    state().mons.iter().find(|m| m.id == monitor && !m.aside).map(|m| hwnd(m.picture))
}

/// Put `monitor`'s frame over whatever else is always on top: a pinned window, another program's. What of ours
/// goes over the frame stays there ([`zorder::Tier`]).
pub fn raise(monitor: MonitorId) {
    if !hosting() {
        return;
    }
    let wins = state().mons.iter().find(|m| m.id == monitor && !m.aside).map(|m| [m.picture, m.catcher]);
    for h in wins.into_iter().flatten() {
        // Never waited for: the caller may be the render thread, and the windows are the pump's.
        zorder::put(hwnd(h), zorder::Tier::Shell, None, SWP_ASYNCWINDOWPOS);
    }
}

/// The picture window of `monitor` (for DWM thumbnails), 0 if none.
pub fn picture_of(monitor: MonitorId) -> isize {
    state().mons.iter().find(|m| m.id == monitor).map(|m| m.picture).unwrap_or(0)
}

/// Every drawer that was asked for goes back (a launch, a chosen action).
pub fn close_all() {
    let now = now_ms();
    let mut st = state();
    for m in st.mons.iter_mut() {
        m.drawers.dismiss(now);
        m.dirty = true;
    }
    drop(st);
    crate::shell::keyboard::set_ours_foreground(false);
    repaint_all();
}

/// Go to workspace `ws` of `monitor`.
pub fn land(monitor: MonitorId, ws: usize) {
    ask(monitor, crate::model::events::BarSpot::Land { workspace: ws, window: None });
}

/// The focused window's program, by its executable's name.
pub fn focus_program(h: isize) -> String {
    crate::shell::win::exe_of(HWND(h as *mut _))
        .map(|p| std::path::Path::new(&p).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string())
        .unwrap_or_default()
}

/// The local date and time.
#[derive(Clone, Copy, Debug)]
pub struct LocalTime {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    /// 0 = Sunday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
}

/// Test seam (golden frames): the time `local_time` answers instead of the machine's.
static FIXED_TIME: Mutex<Option<LocalTime>> = Mutex::new(None);

pub fn fix_time(t: Option<LocalTime>) {
    *FIXED_TIME.lock().unwrap_or_else(|e| e.into_inner()) = t;
}

pub fn local_time() -> LocalTime {
    if let Some(t) = *FIXED_TIME.lock().unwrap_or_else(|e| e.into_inner()) {
        return t;
    }
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    LocalTime {
        year: t.wYear as u32,
        month: t.wMonth as u32,
        day: t.wDay as u32,
        weekday: t.wDayOfWeek as u32,
        hour: t.wHour as u32,
        minute: t.wMinute as u32,
    }
}

/// The weekday (0 = Sunday) of a date, by days from the civil epoch.
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    let y = if month <= 2 { year - 1 } else { year } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    // 1970-01-01 was a Thursday.
    ((days + 4).rem_euclid(7)) as u32
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

// ------------------------------------------------------------------------------ the render thread

/// Whether anything of any frame still moves (the render loop stays awake for it).
pub fn animating() -> bool {
    if !hosting() {
        return false;
    }
    let now = now_ms();
    let st = state();
    st.mons.iter().any(|m| moving(m, now) || skin_moving(st.settings.skin, m, now)) || notifs::moving(now)
}

/// Whether the skin of `m` has not come to rest.
fn skin_moving(skin: Skin, m: &Mon, now: f64) -> bool {
    skin == Skin::Glass && m.life.moving(now)
}

fn moving(m: &Mon, now: f64) -> bool {
    m.look.moving || moving_over(m, now) || m.drawers.bands(now) != m.out
}

/// Something of the picture over the windows moves that is no shell's own.
fn moving_over(m: &Mon, now: f64) -> bool {
    m.drawers.moving(now)
        || m.tab_anim.running(now)
        || m.pill.as_ref().is_some_and(|s| !s.settled())
        || crate::shell::frame::dash::live(m)
        || shelf_ui::flashing(now)
}

/// Where every widget of `monitor`'s edges stands, as last painted (tests).
pub fn slots(monitor: MonitorId) -> Vec<crate::model::shell_slots::Slot> {
    crate::shell::widgets::preset::hits(monitor).0
}

/// Every monitor the shell stands on.
pub fn monitors() -> Vec<MonitorId> {
    state().mons.iter().map(|m| m.id).collect()
}

/// The widgets of these monitors moved: what is written there is drawn again this pass.
pub fn mark_dirty(which: &[MonitorId]) {
    if !which.is_empty() {
        state().mons.iter_mut().filter(|m| which.contains(&m.id)).for_each(|m| m.band = true);
    }
}

/// The least between two frames of what is live and not on its way anywhere: 60 a second.
const LIVE_MS: f64 = 15.0;

/// The monitors behind whose glass something moved, for the next pass. A lock of its own: what says so comes
/// on the system's threads, and must not wait for a paint.
static BEHIND: Mutex<Vec<MonitorId>> = Mutex::new(Vec::new());

/// **What is behind `monitor`'s glass changed** ([`crate::shell::behind`]).
pub fn behind_moved(monitor: MonitorId) {
    let mut b = BEHIND.lock().unwrap_or_else(|e| e.into_inner());
    if !b.contains(&monitor) {
        b.push(monitor);
        drop(b);
        crate::shell::curtain::nudge();
    }
}

/// One pass of the render loop: event timeouts, and which monitors to paint.
pub fn step(minute_crossed: bool) -> Vec<MonitorId> {
    if !hosting() {
        crate::shell::bar_data::watch(u32::MAX, u32::MAX);
        return Vec::new();
    }
    let now = now_ms();
    let mut st = state();
    let mut out = Vec::new();
    // The clock: a new minute marks every frame.
    if minute_crossed {
        st.mons.iter_mut().for_each(|m| m.dirty = true);
    }
    let hovered = st.mons.iter().find_map(|m| match m.hover {
        Some(Hit::Notif(id) | Hit::NotifExpand(id) | Hit::NotifClose(id) | Hit::NotifAction(id, _)) => Some(id),
        _ => None,
    });
    notifs::tick(now, hovered);
    let notes = notifs::moving(now);
    let mut panel = false;
    let skin = st.settings.skin;
    let behind = std::mem::take(&mut *BEHIND.lock().unwrap_or_else(|e| e.into_inner()));
    for m in st.mons.iter_mut() {
        m.sight.moved |= skin == Skin::Glass && behind.contains(&m.id);
        let alive = skin_moving(skin, m, now);
        m.drawers.tick(now);
        // Until the last of a slide is painted: a band stopped short of the edge is a line left on it.
        let bands = m.drawers.bands(now);
        m.dirty |= std::mem::replace(&mut m.out, bands) != bands;
        // A hover panel whose delay ran out under a pointer at rest opens now.
        if m.drawers.panel_due(now) {
            panel |= hover_panel(m, m.wait_at, now);
        }
        let over = moving_over(m, now) || m.dirty || std::mem::take(&mut m.band) || notes;
        // What is merely live - a wave, the sound's bars - takes every other frame of a fast panel.
        let look = m.look.moving && (m.look.springing || now - m.look.last >= LIVE_MS);
        // Only for the paint this very pass makes: one asked for by a command always writes, and both.
        (m.fx_only, m.still) = (false, (false, false));
        let load = std::mem::take(&mut m.low.load) && !(over || look || alive);
        let sight = skin == Skin::Glass && m.sight.moved && now - m.sight.at >= LIVE_MS;
        m.sight.alone = sight && !(over || alive);
        if sight {
            m.sight.at = now;
        }
        if load && m.low.rest.is_some() {
            // What moves behind the glass has the next pass.
            m.sight.alone = false;
            m.still = (true, false);
            m.low.load = true;
            out.push(m.id);
        } else if over || look || alive || load || sight {
            m.fx_only = alive && !over && !m.look.moving;
            // A skin of its own keeps one clock and one set of springs for its two pictures; Glass
            // writes with them on the empty desk alone.
            m.still = (skin == Skin::Glass && !(over || alive || sight), !m.dirty && !m.look.moving && !alive);
            out.push(m.id);
        }
    }
    let seen = sound_shown(&st, now);
    let drawer = st.mons.iter().any(|m| crate::model::drawers::KINDS.iter().any(|k| m.drawers.get(*k).shown.target() > 0.0));
    let (bars, sys) = readings_out(skin, drawer, st.mons.iter().any(|m| m.low.shown));
    drop(st);
    hear(seen);
    crate::shell::bar_data::watch(bars, sys);
    if panel {
        crate::shell::bar_panel::changed();
    }
    out
}

/// Paint one monitor's frame; the error is said on stderr too. Render thread only.
/// `under` is the surface of the layer below the windows, where the skin has one.
pub fn paint(gpu: &crate::shell::gpu::Gpu, surface: &crate::shell::gpu::Surface, under: Option<&crate::shell::gpu::Surface>, monitor: MonitorId) -> Result<(), String> {
    if !hosting() {
        return Ok(());
    }
    let mut st = state();
    let now = now_ms();
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return Ok(()) };
    let (over_still, under_still) = std::mem::take(&mut st.mons[idx].still);
    if let Some(under) = under.filter(|_| !under_still) {
        if let Err(e) = paint_low(gpu, under, &mut st, idx, now) {
            eprintln!("empty desk: {e}");
        }
    }
    let mut drawn = Ok(());
    let (w, h) = (st.mons[idx].w as u32, st.mons[idx].h as u32);
    if over_still && crate::shell::skin::has_content(monitor, w, h) {
        // The empty desk moved and the bands did not.
    } else if st.settings.skin == Skin::Glass && !BROKEN.load(Ordering::Relaxed) {
        if let Err(e) = paint_skinned(gpu, surface, &mut st, idx, now) {
            eprintln!("{e}");
            drop(st);
            // A card that will not take the shaders still gets a shell: the plain one, in these colours.
            if BROKEN.load(Ordering::Relaxed) {
                repaint_all();
            }
            return Err(e);
        }
    } else {
        if !std::mem::take(&mut st.mons[idx].sight).glass.is_empty() {
            crate::shell::behind::forget(monitor);
        }
        crate::shell::skin::release();
        drawn = paint_plain(gpu, surface, &mut st, idx, monitor, now);
    }
    let changed = st.mons.iter().find(|m| m.id == monitor).is_some_and(|m| m.region != m.region_applied || m.low.region != m.low.region_applied);
    // Asked again after the paint: it may be the last for a long while, and the first with bars in it.
    let seen = sound_shown(&st, now);
    let came = st.mons.iter_mut().find(|m| m.id == monitor).is_some_and(|m| std::mem::take(&mut m.drawers.came));
    drop(st);
    hear(seen);
    if came {
        // Over a pinned window too: what is asked for is not looked for under something.
        raise(monitor);
    }
    if changed {
        overlay::wake();
    }
    drawn
}

/// The device refused a skin's shaders or textures: the plain shell is drawn from then on. (A present
/// that failed is not this: the next one may not.)
static BROKEN: AtomicBool = AtomicBool::new(false);

/// The layer under the windows ([`look::paint_low`]), while there is an empty desk to dress.
fn paint_low(gpu: &crate::shell::gpu::Gpu, surface: &crate::shell::gpu::Surface, st: &mut State, idx: usize, now: f64) -> Result<(), String> {
    use crate::shell::skin::{self, Layer};
    if !look::stage_wanted(st, idx) {
        return Ok(());
    }
    // The mark is for the paint of this very pass.
    if std::mem::take(&mut st.mons[idx].low.load) && !st.mons[idx].dirty && paint_load(gpu, surface, st, idx, now)? {
        return Ok(());
    }
    let mut fp = std::mem::take(&mut st.mons[idx].low.fp);
    let drawn = if st.settings.skin != Skin::Glass {
        gpu.draw_partial(surface, 96, &mut fp, |kit| look::paint_low(kit, st, idx, now).0)
    } else if BROKEN.load(Ordering::Relaxed) {
        Ok(())
    } else {
        write_low(gpu, st, idx, now).and_then(|stage| {
            let m = &mut st.mons[idx];
            let id = m.id;
            (m.low.rest, m.low.even) = ((!m.look.moving && m.low.shown && !m.life.moving(now)).then(|| stage.clone()), false);
            let scene = low_scene(st, idx, now, stage);
            gpu.draw_shaded(surface, &mut fp, |back, stale| skin::compose(gpu, (id, Layer::Under), back, stale, &scene))
        })
    };
    let m = &mut st.mons[idx];
    m.low.fp = fp;
    if !m.low.shown {
        skin::forget_under(m.id);
    }
    drawn
}

/// **The loads alone**, on Glass's empty desk at rest: their drop is written again, and it alone is made and
/// presented once both buffers hold the rest. `false`: there is no such desk, or it is not at rest.
fn paint_load(gpu: &crate::shell::gpu::Gpu, surface: &crate::shell::gpu::Surface, st: &mut State, idx: usize, now: f64) -> Result<bool, String> {
    use crate::shell::skin::{self, Layer};
    let m = &st.mons[idx];
    let id = m.id;
    let Some((stage, at)) = m.low.rest.clone().and_then(|s| s.load.map(|at| (s, at))) else { return Ok(false) };
    let k = m.scale * at.1;
    let on = Box2::new((at.0.l * k).floor(), (at.0.t * k).floor(), (at.0.r * k).ceil(), (at.0.b * k).ceil());
    if BROKEN.load(Ordering::Relaxed) || surface.is_fresh() || !skin::write_again(gpu, (id, Layer::Under), on, |kit| look::paint_load(kit, st, idx, now, at))? {
        return Ok(false);
    }
    if st.mons[idx].low.even {
        let scene = low_scene(st, idx, now, stage);
        gpu.draw_shaded_in(surface, &[on], |back| skin::compose_in(gpu, (id, Layer::Under), back, Some(&[]), &scene, &[on]))?;
    } else {
        // The buffer behind may lack what the last whole paint changed.
        let mut fp = std::mem::take(&mut st.mons[idx].low.fp);
        let scene = low_scene(st, idx, now, stage);
        let drawn = gpu.draw_shaded(surface, &mut fp, |back, stale| skin::compose(gpu, (id, Layer::Under), back, stale, &scene));
        (st.mons[idx].low.fp, st.mons[idx].low.even) = (fp, drawn.is_ok());
        drawn?;
    }
    Ok(true)
}

/// What is written on Glass's empty desk, and the bodies it is written on.
fn write_low(gpu: &crate::shell::gpu::Gpu, st: &mut State, idx: usize, now: f64) -> Result<look::Stage, String> {
    use crate::shell::skin;
    let m = &st.mons[idx];
    let (id, of) = (m.id, (m.w as u32, m.h as u32));
    let mut far = m.low.far.unwrap_or((of.0 as f32, of.1 as f32));
    loop {
        let size = skin::sheet(far, of);
        let stage = skin::content(gpu, (id, skin::Layer::Under), size, of, |kit| look::paint_low(kit, st, idx, now).1)?;
        far = furthest(std::iter::once(stage.whole), st.mons[idx].scale);
        st.mons[idx].low.far = Some(far);
        // The first writing past the sheet is made again on one that holds it.
        let need = skin::sheet(far, of);
        if need.0 <= size.0 && need.1 <= size.1 {
            return Ok(stage);
        }
    }
}

/// How far right and down `bodies` reach, with the air an overshooting one takes.
fn furthest(bodies: impl Iterator<Item = Box2>, scale: f32) -> (f32, f32) {
    let air = 48.0 * scale;
    bodies.fold((0.0, 0.0), |f: (f32, f32), b| (f.0.max(b.r + air), f.1.max(b.b + air)))
}

fn low_scene(st: &State, idx: usize, now: f64, stage: look::Stage) -> crate::shell::skin::Scene<'_> {
    crate::shell::skin::Scene { band: [0.0; 4], caps: Vec::new(), marks: Vec::new(), outs: stage.outs, figures: stage.figures, ..scene_of(st, idx, now) }
}

/// **A skinned frame** ([`crate::shell::skin`]): the writing again if it changed, then the matter.
fn paint_skinned(gpu: &crate::shell::gpu::Gpu, surface: &crate::shell::gpu::Surface, st: &mut State, idx: usize, now: f64) -> Result<(), String> {
    let refused = |e| {
        BROKEN.store(true, Ordering::Relaxed);
        e
    };
    let alone = std::mem::take(&mut st.mons[idx].sight.alone);
    if !alone {
        write_skinned(gpu, st, idx, now).map_err(refused)?;
    }
    see(gpu, st, idx, now);
    let id = st.mons[idx].id;
    if alone && std::mem::replace(&mut st.mons[idx].sight.even, alone) && !surface.is_fresh() {
        let scene = scene_of(st, idx, now);
        let on = glass_near(&st.mons[idx], &scene);
        if on.is_empty() {
            return Ok(());
        }
        return gpu.draw_shaded_in(surface, &on, |back| crate::shell::skin::compose_in(gpu, (id, crate::shell::skin::Layer::Over), back, Some(&[]), &scene, &on));
    }
    st.mons[idx].sight.even = alone;
    let mut fp = std::mem::take(&mut st.mons[idx].fp);
    let scene = scene_of(st, idx, now);
    let drawn = gpu.draw_shaded(surface, &mut fp, |back, stale| crate::shell::skin::compose(gpu, (id, crate::shell::skin::Layer::Over), back, stale, &scene).map_err(refused));
    st.mons[idx].fp = fp;
    drawn
}

/// Where the desktop is looked at for a panel that rests at `rest`: its own blur reaches past it.
fn looked_at(m: &Mon, rest: &Box2) -> Box2 {
    rest.grow(40.0 * m.scale).intersect(&m.zones.hole)
}

/// **The windows behind the glass, as they are now**: which glass lies over any is said to
/// [`crate::shell::behind`], and what came from there is laid on the picture the glass is made from.
fn see(gpu: &crate::shell::gpu::Gpu, st: &mut State, idx: usize, now: f64) {
    let m = &st.mons[idx];
    let mut glass: Vec<Box2> = Vec::new();
    if !m.aside {
        glass.extend(m.outs.iter().map(|o| looked_at(m, &o.rest)));
        // (A band that hides itself comes out over the windows.)
        if m.sight.float || m.drawers.hides() {
            glass.extend(capsules(m, &st.settings.shell).into_iter().map(|c| c.0));
        }
        glass.retain(|b| !b.is_empty());
    }
    let (id, origin, of, scale) = (m.id, (m.bounds.left, m.bounds.top), (m.w as u32, m.h as u32), m.scale);
    if m.picture != 0 {
        crate::shell::behind::want(gpu, id, origin, &glass);
    }
    let changed = glass != m.sight.glass;
    if changed || !glass.is_empty() && m.sight.moved {
        let panes = (!glass.is_empty()).then(|| crate::shell::behind::panes(id, origin));
        if let Err(e) = crate::shell::skin::see(gpu, id, of, scale, &glass, panes.as_deref()) {
            eprintln!("{e}");
        }
    }
    let s = &mut st.mons[idx].sight;
    if std::mem::take(&mut s.moved) {
        s.at = now;
    }
    s.glass = glass;
}

/// The glass that looks different when what is behind it does, whole pixels: the panels, and the capsules
/// near enough for their blur to reach it.
fn glass_near(m: &Mon, scene: &crate::shell::skin::Scene) -> Vec<Box2> {
    let screen = Box2::new(0.0, 0.0, m.w as f32, m.h as f32);
    let near = |c: &&Box2| m.sight.glass.iter().any(|g| !g.grow(90.0 * m.scale).intersect(c).is_empty());
    let whole = |b: Box2| Box2::new((b.l - 1.0).floor(), (b.t - 1.0).floor(), (b.r + 1.0).ceil(), (b.b + 1.0).ceil()).intersect(&screen);
    scene.outs.iter().map(|o| o.body()).chain(scene.caps.iter().filter(near).copied()).map(whole).filter(|b| !b.is_empty()).collect()
}

/// A float pulled under a band is seen through its glass; back on the strip, nothing there is watched.
fn watch_floats() {
    let mut st = state();
    if st.settings.skin != Skin::Glass {
        return;
    }
    let mut ids = Vec::new();
    for i in 0..st.mons.len() {
        let m = &st.mons[i];
        let on = |r: RECT| Box2::new((r.left - m.bounds.left) as f32, (r.top - m.bounds.top) as f32, (r.right - m.bounds.left) as f32, (r.bottom - m.bounds.top) as f32);
        let floats: Vec<Box2> = st.snaps.iter().filter(|s| s.monitor == m.id).flat_map(|s| &s.floats).filter_map(|f| crate::shell::win::frame_bounds(crate::shell::win::hwnd_of(f.0))).map(on).collect();
        let under = !floats.is_empty() && capsules(m, &st.settings.shell).iter().any(|c| floats.iter().any(|f| !f.intersect(&c.0).is_empty()));
        if under != m.sight.float {
            let m = &mut st.mons[i];
            (m.sight.float, m.dirty) = (under, true);
            ids.push(m.id);
        }
    }
    drop(st);
    ids.into_iter().for_each(crate::shell::curtain::frame_paint);
}

/// What is written on the skin of a monitor, drawn if anything of it may have changed.
fn write_skinned(gpu: &crate::shell::gpu::Gpu, st: &mut State, idx: usize, now: f64) -> Result<(), String> {
    use crate::shell::skin;
    let (id, w, h) = (st.mons[idx].id, st.mons[idx].w as u32, st.mons[idx].h as u32);
    if std::mem::take(&mut st.mons[idx].fx_only) && skin::has_content(id, w, h) {
        return Ok(());
    }
    let before = std::mem::take(&mut st.mons[idx].outs);
    let (worn, colours) = (st.settings.skin, crate::shell::bar::style_now().1);
    // The bands and what is out of them; with nothing out the sheet is as large as the bands alone need.
    let far = |m: &Mon, outs: &[skin::Out]| furthest(m.edges.iter().flatten().copied().chain(outs.iter().map(|o| o.rest)), m.scale);
    let mut size = skin::sheet(far(&st.mons[idx], &before), (w, h));
    let marks = loop {
        thumb::begin(id);
        let (drawn, marks) = skin::with_skin(worn, colours, || skin::content(gpu, (id, skin::Layer::Over), size, (w, h), |kit| paint_band(kit, st, id, now, None, None)));
        thumb::end(id);
        drawn?;
        let m = &st.mons[idx];
        let need = skin::sheet(far(m, &m.outs), (w, h));
        if need.0 <= size.0 && need.1 <= size.1 {
            break marks;
        }
        size = (need.0.max(size.0), need.1.max(size.1));
        st.mons[idx].outs.clear();
    };
    let m = &mut st.mons[idx];
    m.marks = marks;
    // A panel on its way out: the screen still shows what its glass will. Never one already out, a
    // page of it turned or not: the glass would see itself.
    if worn == Skin::Glass {
        for o in m.outs.iter().filter(|o| !before.iter().any(|b| b.kind == o.kind)) {
            skin::look_under(gpu, id, (w, h), m.scale, (m.bounds.left, m.bounds.top), looked_at(m, &o.rest));
        }
    }
    Ok(())
}

/// **A capsule to each zone of an edge that holds something**, [`crate::model::skin::INSET`] inside its
/// band: the zone's widgets as last laid out (an empty one, no width, is none). With its side.
fn capsules(m: &Mon, shell: &crate::model::shell_config::ShellSettings) -> Vec<(Box2, usize)> {
    use crate::model::shell_config::SIDES;
    use crate::model::skin::INSET;
    let slots = crate::shell::widgets::preset::hits(m.id).0;
    let mut out = Vec::new();
    for side in SIDES {
        let Some(band) = m.edges[side as usize] else { continue };
        let v = matches!(side, Side::Left | Side::Right);
        let mut put = |a: f32, b: f32| {
            let (air, i) = (12.0 * m.scale, INSET * m.scale);
            out.push((if v { Box2::new(band.l + i, (a - air).max(band.t + i), band.r - i, (b + air).min(band.b - i)) } else { Box2::new((a - air).max(band.l + i), band.t + i, (b + air).min(band.r - i), band.b - i) }, side as usize));
        };
        let mut any = false;
        for zone in [Zone::Left, Zone::Center, Zone::Right] {
            let spans = slots.iter().filter(|s| s.side == side && s.zone == zone).map(span_of).filter(|(a, b)| b - a > 1.0);
            if let Some((a, b)) = spans.reduce(|x, y| (x.0.min(y.0), x.1.max(y.1))) {
                any = true;
                put(a, b);
            }
        }
        // An open content drag's plates stand where the widgets did: one capsule under them all.
        if !any && shell.edge(side).widgets.iter().any(|w| w.enabled) {
            put(if v { band.t } else { band.l }, if v { band.b } else { band.r });
        }
    }
    out
}

/// The facts of a monitor's skinned frame, as the shader takes them.
fn scene_of(st: &State, idx: usize, now: f64) -> crate::shell::skin::Scene<'_> {
    let m = &st.mons[idx];
    // What of each is on the screen.
    let band = std::array::from_fn(|i| m.edges[i].map_or(0.0, |b| [b.b, b.r, m.w as f32 - b.l, m.h as f32 - b.t][i]));
    let caps: Vec<Box2> = capsules(m, &st.settings.shell).into_iter().map(|c| c.0).collect();
    // The active pill lies in its capsule with the same air all round.
    let air = 3.0 * m.scale;
    let lie = |b: &Box2| caps.iter().find(|c| c.contains((b.l + b.r) / 2.0, (b.t + b.b) / 2.0)).map_or(*b, |c| b.intersect(&c.grow(-air)));
    crate::shell::skin::Scene {
        skin: st.settings.skin,
        w: m.w as f32,
        h: m.h as f32,
        scale: m.scale,
        band,
        colours: crate::shell::bar::style_now().1,
        life: &m.life,
        now,
        marks: m.marks.iter().map(lie).collect(),
        caps,
        outs: m.outs.clone(),
        figures: None,
    }
}

/// What a drawer of `m` resting at `rest` on `side` grows out of: the widget that opened it, else a
/// short pill of its edge, over the drawer's middle.
fn grown_from(m: &Mon, shell: &crate::model::shell_config::ShellSettings, kind: Kind, rest: &Box2, side: usize) -> Box2 {
    use crate::model::skin::INSET;
    let v = side == 1 || side == 2;
    let i = INSET * m.scale;
    let Some(band) = m.edges[side] else { return *rest };
    let across = if v { (band.l + i.min(band.w() / 2.0), band.r - i.min(band.w() / 2.0)) } else { (band.t + i.min(band.h() / 2.0), band.b - i.min(band.h() / 2.0)) };
    let widget = m.widget.as_ref().filter(|w| w.kind == kind).map(|w| w.anchor);
    let (a, b) = match widget {
        Some((a, b)) => (a - 8.0 * m.scale, b + 8.0 * m.scale),
        None => {
            let mid = if v { (rest.t + rest.b) / 2.0 } else { (rest.l + rest.r) / 2.0 };
            // Out of the capsule that stands there, if one does.
            capsules(m, shell).into_iter().find(|(c, s)| *s == side && if v { c.t < mid && c.b > mid } else { c.l < mid && c.r > mid }).map_or(
                (mid - 40.0 * m.scale, mid + 40.0 * m.scale),
                // A long one lends only the stretch under the panel's middle.
                |(c, _)| {
                    let (a, b) = if v { (c.t, c.b) } else { (c.l, c.r) };
                    (a.max(mid - 70.0 * m.scale), b.min(mid + 70.0 * m.scale))
                },
            )
        }
    };
    if v { Box2::new(across.0, a, across.1, b) } else { Box2::new(a, across.0, b, across.1) }
}

/// One skinned frame of `monitor` in memory, as the render thread would make it (shots and tests).
pub fn skin_offscreen(gpu: &crate::shell::gpu::Gpu, monitor: MonitorId, now: f64) -> Result<Vec<u8>, String> {
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return Err("no such monitor".into()) };
    write_skinned(gpu, &mut st, idx, now)?;
    see(gpu, &mut st, idx, now);
    crate::shell::skin::offscreen(gpu, (monitor, crate::shell::skin::Layer::Over), &scene_of(&st, idx, now))
}

/// One frame of `monitor`'s layer under the windows in memory, premultiplied BGRA, and the rectangles it
/// says it painted in; `None` where there is nothing to dress (shots and tests). Before the frame over it.
pub fn low_offscreen(gpu: &crate::shell::gpu::Gpu, monitor: MonitorId, now: f64) -> Result<Option<(Vec<u8>, Vec<Box2>)>, String> {
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return Err("no such monitor".into()) };
    if !look::stage_wanted(&st, idx) {
        return Ok(None);
    }
    if st.settings.skin == Skin::Glass {
        let stage = write_low(gpu, &mut st, idx, now)?;
        let scene = low_scene(&st, idx, now, stage);
        return Ok(Some((crate::shell::skin::offscreen(gpu, (monitor, crate::shell::skin::Layer::Under), &scene)?, scene.area())));
    }
    let (w, h) = (st.mons[idx].w as u32, st.mons[idx].h as u32);
    let mut painted = Vec::new();
    let px = gpu.kit.offscreen(w, h, |kit| painted = look::paint_low(kit, &mut st, idx, now).0)?;
    Ok(Some((px, painted)))
}

/// [`crate::shell::skin::stopwatch`] on `monitor`'s frame at `now`.
pub fn skin_stopwatch(gpu: &crate::shell::gpu::Gpu, monitor: MonitorId, now: f64, n: u32) -> Result<f64, String> {
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return Err("no such monitor".into()) };
    write_skinned(gpu, &mut st, idx, now)?;
    crate::shell::skin::stopwatch(gpu, (monitor, crate::shell::skin::Layer::Over), &scene_of(&st, idx, now), n)
}

/// The same on its empty desk, Glass's figures and drops.
pub fn low_stopwatch(gpu: &crate::shell::gpu::Gpu, monitor: MonitorId, now: f64, n: u32) -> Result<f64, String> {
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return Err("no such monitor".into()) };
    let stage = write_low(gpu, &mut st, idx, now)?;
    crate::shell::skin::stopwatch(gpu, (monitor, crate::shell::skin::Layer::Under), &low_scene(&st, idx, now, stage), n)
}

/// The `next-skin` action: the next one is chosen through the configurator's door, like any setting.
pub fn next_skin() {
    let next = state().settings.skin.next();
    choose_skin(next);
}

pub fn choose_skin(skin: Skin) {
    crate::shell::config_ui::post(crate::model::configurator::Intent::Keep("frame.skin", crate::model::settings::Value::Chosen(skin.word())));
}

/// **A frame of a skin of its own** ([`look`]): its forms for the drawers that are out, the user's edges and
/// widgets on its bodies (ADR 0024), and over them the drawers it has no form for. The rectangles painted come
/// back.
fn paint_own(kit: &crate::shell::paint::Kit, st: &mut State, idx: usize, now: f64, outline: Option<(f32, f32)>, show_open: Option<crate::shell::mock::ShowOpen>) -> Vec<Box2> {
    use crate::shell::skin::dressed;
    let (skin, monitor, s) = (st.settings.skin, st.mons[idx].id, st.mons[idx].scale);
    let colours = crate::shell::bar::style_now().1;
    crate::shell::dress::set_unit(s);
    let m = &mut st.mons[idx];
    m.out = m.drawers.bands(now);
    if st.mons[idx].edges.iter().all(Option::is_none) {
        // Where the widgets stand, and with them what a drawer grows from, is known once they have been laid out:
        // the first time, out of sight.
        kit.clip(0.0, 0.0, 0.0, 0.0, || dressed(skin, colours, || { paint_edges(kit, st, monitor, now); }));
    }
    st.mons[idx].region.clear();
    st.mons[idx].hits.clear();
    open_shown(st, idx, show_open);
    // The forms first: the bands lie over whatever fills the desktop behind a panel.
    let mut painted = look::paint(kit, st, idx, now);
    let forms = std::mem::take(&mut st.mons[idx].region);
    dressed(skin, colours, || paint_edges(kit, st, monitor, now));
    painted.extend(st.mons[idx].region.iter().map(|b| b.grow(16.0 * s)));
    st.mons[idx].region.extend(forms);
    point_at(kit, st, idx, outline);
    let n = st.mons[idx].region.len();
    let band = st.mons[idx].edges[0].map_or(0.0, |e| e.b);
    dressed(skin, colours, || paint::hosted_drawer(kit, st, idx, band, now));
    // With the shade it throws.
    painted.extend(st.mons[idx].region[n..].iter().map(|b| b.grow(48.0 * s)));
    painted
}

/// One frame of `monitor`'s skin of its own in memory, premultiplied BGRA, and the rectangles it says it
/// painted in (shots and tests).
pub fn own_offscreen(kit: &crate::shell::paint::Kit, monitor: MonitorId, now: f64) -> Result<(Vec<u8>, Vec<Box2>), String> {
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.id == monitor) else { return Err("no such monitor".into()) };
    let (w, h) = (st.mons[idx].w as u32, st.mons[idx].h as u32);
    let mut painted = Vec::new();
    let px = kit.offscreen(w, h, |kit| painted = paint_own(kit, &mut st, idx, now, None, None))?;
    Ok((px, painted))
}

/// The plain shell's frame, on Direct2D alone.
fn paint_plain(gpu: &crate::shell::gpu::Gpu, surface: &crate::shell::gpu::Surface, st: &mut State, idx: usize, monitor: MonitorId, now: f64) -> Result<(), String> {
    let mut fp = std::mem::take(&mut st.mons[idx].fp);
    // Window thumbnails this frame does not ask for again (a closed Workspaces page) go.
    thumb::begin(monitor);
    let drawn = gpu.draw_partial(surface, 96, &mut fp, |kit| {
        if st.settings.skin.own() {
            return paint_own(kit, st, idx, now, None, None);
        }
        paint_band(kit, st, monitor, now, None, None);
        // Two pixels of slack for a stroke at a rectangle's rim.
        st.mons[idx].region.iter().map(|b| b.grow(2.0)).collect()
    });
    thumb::end(monitor);
    st.mons[idx].fp = fp;
    if let Err(e) = &drawn {
        eprintln!("bar paint: {e}");
    }
    drawn
}

/// The time until the next timeout something is waiting for (an OSD hiding), if any.
pub fn next_deadline_ms() -> Option<f64> {
    if !hosting() {
        return None;
    }
    let now = now_ms();
    let st = state();
    let watch = st.mons.iter().any(|m| m.drawers.watching() || m.drawers.watching_bands()).then_some(now + WATCH_MS);
    let sight = st.mons.iter().filter(|m| m.sight.moved).map(|m| m.sight.at + LIVE_MS).reduce(f64::min);
    st.mons
        .iter()
        .filter_map(|m| m.drawers.next_deadline())
        .chain(watch)
        .chain(sight)
        .chain(notifs::next_deadline())
        .map(|d| (d - now).max(0.0))
        .reduce(f64::min)
}

// ------------------------------------------------------------------------------ the pump thread

/// What the frame's clicks ask of the model, drained by the pump; also applies the
/// catcher's regions the painter asked for.
pub fn pump(at_ms: u64) -> Vec<crate::model::events::DomainEvent> {
    if !hosting() {
        return Vec::new();
    }
    apply_regions();
    keep_low();
    if FOLLOW_TITLE.load(Ordering::Relaxed) {
        follow_focus();
    }
    tell_tray();
    step_aside();
    watch_floats();
    let tasks = crate::shell::tasks::generation();
    if TASKS_SEEN.swap(tasks, Ordering::Relaxed) != tasks {
        repaint_all();
    }
    if crate::shell::task_windows::changed() {
        // The last window of the group whose previews are out is gone.
        let shown = state().mons.iter().find_map(|m| m.open_widget().and_then(|w| w.item));
        let gone = |i: u64| i & crate::model::bar_widgets::GROUP_ITEM != 0 && crate::shell::task_windows::group(i ^ crate::model::bar_widgets::GROUP_ITEM).1.is_empty();
        if shown.is_some_and(gone) {
            crate::shell::bar_panel::close();
        }
        repaint_all();
    }
    if crate::shell::keyboard::take_win_tap() {
        toggle(Kind::Launcher);
    }
    // Over a window that runs as administrator the hook hears nothing: the pump's own second does.
    if HIDES.load(Ordering::Relaxed) {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        let screens: Vec<_> = state().mons.iter().map(|m| crate::model::geom::Rect::new(m.bounds.left as f64, m.bounds.top as f64, m.w as f64, m.h as f64)).collect();
        edge_touched((p.x as f64, p.y as f64), &screens);
    }
    drain_events(at_ms)
}

fn drain_events(at_ms: u64) -> Vec<crate::model::events::DomainEvent> {
    std::mem::take(&mut *lock_events())
        .into_iter()
        .map(|(monitor, spot)| crate::model::events::DomainEvent::Overlay {
            event: crate::model::events::OverlayEvent {
                surface: crate::model::events::OverlaySurface::Bar { monitor, spot },
                phase: crate::model::events::PointerPhase::Up,
                at: (0.0, 0.0),
            },
            at_ms,
        })
        .collect()
}

static EVENTS: Mutex<Vec<(MonitorId, crate::model::events::BarSpot)>> = Mutex::new(Vec::new());

fn lock_events() -> MutexGuard<'static, Vec<(MonitorId, crate::model::events::BarSpot)>> {
    match EVENTS.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn ask(monitor: MonitorId, spot: crate::model::events::BarSpot) {
    lock_events().push((monitor, spot));
    overlay::wake();
}

static TASKS_SEEN: AtomicU64 = AtomicU64::new(0);
/// Whether the visualiser is listening ([`hear`]).
static HEARING: Mutex<bool> = Mutex::new(false);
/// Whether the radios are scanned (while Quick settings or the Utilities drawer is placed).
static RADIOS: AtomicBool = AtomicBool::new(false);

/// **A fullscreen program in front goes unobstructed** (caelestia hides its frame): the
/// frame's windows of that monitor drop to the bottom and come back when it leaves.
fn step_aside() {
    let fg = unsafe { GetForegroundWindow() };
    let mut r = RECT::default();
    let full = !fg.0.is_null()
        && !crate::shell::keyboard::ours_foreground()
        && !desktop_or_ours(fg)
        && !tiled_whole(fg)
        && unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowRect(fg, &mut r) }.is_ok();
    let mut st = state();
    for m in st.mons.iter_mut() {
        let covered = full
            && fg.0 as isize != m.picture
            && fg.0 as isize != m.catcher
            && r.left <= m.bounds.left
            && r.top <= m.bounds.top
            && r.right >= m.bounds.right
            && r.bottom >= m.bounds.bottom;
        if covered != m.aside {
            m.aside = covered;
            for h in [m.picture, m.catcher] {
                if covered {
                    let _ = unsafe { ShowWindow(hwnd(h), windows::Win32::UI::WindowsAndMessaging::SW_HIDE) };
                } else {
                    zorder::put(hwnd(h), zorder::Tier::Shell, None, SWP_SHOWWINDOW);
                }
            }
            m.dirty = true;
        }
    }
}

/// **A window of the strip that merely fills the monitor**: with every band hiding itself and no margin
/// a full-width column covers it all, and is no fullscreen program. One of those has taken its title bar off.
pub(crate) fn tiled_whole(h: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, GWL_STYLE, WS_CAPTION};
    HIDES.load(Ordering::Relaxed) && FLUSH.load(Ordering::Relaxed) && unsafe { GetWindowLongPtrW(h, GWL_STYLE) } as u32 & WS_CAPTION.0 == WS_CAPTION.0
}

/// The desktop (it covers the whole monitor too) and NiriWin's own windows (the overview, the
/// key tips) are never a full-screen program the frame steps aside for.
pub(crate) fn desktop_or_ours(h: HWND) -> bool {
    ours(h) || matches!(class_of(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// No title for the bar's middle: the desktop, or a window of NiriWin's own (its
/// desktop-focus marker, the overview) standing in front of it.
fn untitled(h: HWND) -> bool {
    ours(h) || matches!(class_of(h).as_str(), "Progman" | "WorkerW")
}

fn ours(h: HWND) -> bool {
    let mut pid = 0u32;
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(h, Some(&mut pid)) };
    pid == unsafe { windows::Win32::System::Threading::GetCurrentProcessId() }
}

fn class_of(h: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClassNameW(h, &mut buf) } as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// The tray icons' places, told to the host on the pump thread when they moved.
fn tell_tray() {
    let mut st = state();
    for m in st.mons.iter_mut() {
        if m.tray_rects == m.tray_told {
            continue;
        }
        let at = |b: &Box2| RECT { left: m.bounds.left + b.l as i32, top: m.bounds.top + b.t as i32, right: m.bounds.left + b.r as i32, bottom: m.bounds.top + b.b as i32 };
        for (key, b) in &m.tray_rects {
            crate::shell::tray_host::set_icon_rect(*key, at(b));
        }
        if let Some(bar) = &m.tray_bar {
            crate::shell::tray_host::set_bar_rect(at(bar));
        }
        m.tray_told = m.tray_rects.clone();
    }
}

/// **Nothing stands under the layer but the desktop.** A window sent to the bottom - the floating layer
/// sunk, another program's own doing - would go under it and out of reach: the layer goes under it again.
fn keep_low() {
    let low: Vec<isize> = state().mons.iter().flat_map(|m| [m.low.catcher, m.low.picture]).filter(|h| *h != 0).collect();
    for l in &low {
        let mut h = hwnd(*l);
        while let Ok(next) = unsafe { GetWindow(h, GW_HWNDNEXT) } {
            h = next;
            if low.contains(&(h.0 as isize)) || !unsafe { IsWindowVisible(h) }.as_bool() {
                continue;
            }
            if !matches!(class_of(h).as_str(), "Progman" | "WorkerW") {
                unsafe {
                    let _ = SetWindowPos(hwnd(*l), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
                }
            }
            break;
        }
    }
}

fn apply_regions() {
    let mut st = state();
    for m in st.mons.iter_mut() {
        cut_to(m.catcher, &m.region, &mut m.region_applied);
        cut_to(m.low.catcher, &m.low.region, &mut m.low.region_applied);
    }
}

/// The catcher takes the mouse in `region` and nowhere else.
fn cut_to(catcher: isize, region: &[Box2], applied: &mut Vec<Box2>) {
    if region == applied.as_slice() || catcher == 0 {
        return;
    }
    unsafe {
        let all = CreateRectRgn(0, 0, 0, 0);
        for b in region {
            let r = CreateRectRgn(b.l.floor() as i32, b.t.floor() as i32, b.r.ceil() as i32, b.b.ceil() as i32);
            CombineRgn(Some(all), Some(all), Some(r), RGN_OR);
            let _ = DeleteObject(r.into());
        }
        // The window owns the region from here on.
        SetWindowRgn(hwnd(catcher), Some(all), true);
    }
    *applied = region.to_vec();
}

/// The focused window's title, for the bar's middle.
fn follow_focus() {
    let fg = unsafe { GetForegroundWindow() };
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(fg, &mut buf) };
    let ours = state().mons.iter().any(|m| m.catcher == fg.0 as isize || m.picture == fg.0 as isize);
    if ours {
        return;
    }
    let title = if untitled(fg) { String::new() } else { String::from_utf16_lossy(&buf[..n.max(0) as usize]) };
    let changed = {
        let mut st = state();
        if st.focus_title != title || st.focus_hwnd != fg.0 as isize {
            st.focus_title = title;
            st.focus_hwnd = fg.0 as isize;
            true
        } else {
            false
        }
    };
    if changed {
        trace("repaint: focus");
        repaint_all();
    }
}

fn mon_of(h: HWND) -> Option<(MonitorId, RECT)> {
    let st = state();
    st.mons.iter().find(|m| m.catcher == h.0 as isize || m.low.catcher == h.0 as isize).map(|m| (m.id, m.bounds))
}

fn xy(l: LPARAM) -> (f32, f32) {
    ((l.0 & 0xFFFF) as u16 as i16 as f32, ((l.0 >> 16) & 0xFFFF) as u16 as i16 as f32)
}

/// **The pointer is at (`x`, `y`) of `monitor`** (or nowhere over the frame): the hover
/// rules run and the hovered thing is noted.
pub fn pointer(monitor: MonitorId, at: Option<(f32, f32)>) {
    let now = now_ms();
    let mut st = state();
    let Some(m) = st.mons.iter_mut().find(|m| m.id == monitor) else { return };
    m.pointer = at;
    let watched = hold(m);
    let hit = at.and_then(|(x, y)| m.hit(x, y));
    let zones = m.zones;
    let before = m.drawers.dashboard.is_open();
    // A drawer hovers by the edge the pointer is over; only an empty part of it opens one.
    let (over, on_widget) = edge_under(m, at);
    m.drawers.over = over;
    if hosting() {
        m.drawers.pointer(at, &zones, now);
        aim(m, over, at);
        m.drawers.hover_edge_moved(over, on_widget, now);
    }
    let panel = hover_panel(m, at, now);
    // The preset painter lights what a click would hit, on whichever edge.
    let over = at.and_then(|(x, y)| {
        let f = under_in(m, x, y);
        crate::shell::widgets::preset::hover_of(f.part, f.slot.as_ref())
    });
    if tracing() {
        trace(&format!("pointer {at:?} hit={hit:?} dash {before}->{}", m.drawers.dashboard.is_open()));
    }
    if m.hover != hit {
        // A tray icon hears the pointer arrive and leave, as on the taskbar (its own rich
        // tooltip, NIN_POPUPOPEN / NIN_POPUPCLOSE).
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        if let Some(Hit::Tray(k) | Hit::CurtainIcon(k)) = &m.hover {
            crate::shell::tray_host::hover(*k, false, p.x, p.y);
        }
        if let Some(Hit::Tray(k) | Hit::CurtainIcon(k)) = &hit {
            crate::shell::tray_host::hover(*k, true, p.x, p.y);
        }
        // Its popout opens: the program's menu is read again, it may have changed.
        if let Some(Hit::Tray(k) | Hit::CurtainIcon(k)) = &hit {
            crate::shell::tray_menu::read(*k);
        }
        m.hover = hit;
        m.dirty = true;
    }
    if m.drawers.moving(now) {
        m.dirty = true;
    }
    let (id, dirty) = (m.id, m.dirty);
    let watch = m.drawers.watching() != watched;
    drop(st);
    if watch {
        crate::shell::curtain::nudge();
    }
    crate::shell::widgets::preset::set_hover(id, over);
    if panel {
        crate::shell::bar_panel::changed();
    }
    if dirty {
        crate::shell::curtain::frame_paint(id);
    }
}

/// **What holds the things the pointer opened**: a slider in the hand, a menu of one of them (ours, or a tray
/// program's own). Whether the pointer was being watched.
fn hold(m: &mut Mon) -> bool {
    let menu = || {
        let mut p = POINT::default();
        crate::shell::menu::is_open() || unsafe { GetCursorPos(&mut p) }.is_ok() && class_of(unsafe { WindowFromPoint(p) }) == "#32768"
    };
    let out = m.drawers.watching() || m.open_widget().is_some_and(|w| w.by_hover);
    m.drawers.held = m.dragging.is_some() || out && (menu() || crate::shell::bar_panel::wants_keys());
    m.drawers.watching()
}

/// What the pointer is over, as the widgets see it: the widget's slot (with its edge and zone) and
/// the part of it, if any.
#[derive(Default)]
pub(crate) struct Found {
    pub slot: Option<crate::model::shell_slots::Slot>,
    pub part: Option<crate::shell::widgets::preset::Spot>,
}

/// **The one answer** ([`crate::model::shell_pointer::resolve`]) for a point on `m`: the top
/// edge's widgets and the other edges' as last painted, and the drawers out. A drawer over a band
/// is the drawer's, so it answers nothing here.
fn under_in(m: &Mon, x: f32, y: f32) -> Found {
    use crate::model::shell_pointer::Under;
    let (slots, under) = verdict(m, Some((x, y)));
    match under {
        Under::Empty | Under::Drawer(_) => Found::default(),
        Under::Slot(n) => Found { slot: Some(slots[n].clone()), part: None },
        Under::Part { slot, id } => Found { slot: slot.map(|n| slots[n].clone()), part: Some(id) },
    }
}

/// The slots of every edge and what is under `at` (`None`: the pointer is away).
fn verdict(m: &Mon, at: Option<(f32, f32)>) -> (Vec<crate::model::shell_slots::Slot>, crate::model::shell_pointer::Under<crate::shell::widgets::preset::Spot>) {
    let (slots, parts) = crate::shell::widgets::preset::hits(m.id);
    let drawers: Vec<Box2> = m.hits.iter().filter(|(_, h)| matches!(h, Hit::Inert)).map(|(b, _)| *b).collect();
    let under = at.map_or(crate::model::shell_pointer::Under::Empty, |(x, y)| crate::model::shell_pointer::resolve(&slots, &parts, &drawers, x, y));
    (slots, under)
}

/// **The panel a point on `slot` asks for**: the glyph or icon of the widget under it - the scheme
/// look's own boxes, a tray icon's spot - else the widget's own ([`crate::model::shell_pointer::panel_under`]).
fn panel_at(m: &Mon, slot: &crate::model::shell_slots::Slot, part: Option<&crate::shell::widgets::preset::Spot>, x: f32, y: f32) -> Option<Panel> {
    use crate::shell::widgets::preset::Spot;
    match m.hits.iter().rev().find(|(b, _)| b.contains(x, y)).map(|(_, h)| h) {
        Some(Hit::TrayCurtain) => return Some(Panel::Tray),
        Some(Hit::Tray(key)) => return Some(Panel::TrayMenu(*key)),
        Some(Hit::ActiveWindow) => return Some(Panel::ActiveWindow),
        _ => {}
    }
    match part {
        Some(Spot::Tray { key, .. }) if slot.kind == crate::model::bar_widgets::Kind::Tray => Some(Panel::TrayMenu(*key)),
        // A task of several windows has its group's panel; every other place of the widget none.
        Some(Spot::Task { key, .. }) => key.map(Panel::Group),
        _ if slot.kind == crate::model::bar_widgets::Kind::Tasks => None,
        _ => crate::model::shell_pointer::panel_under(slot, x, y),
    }
}

/// Open `panel` of the widget in `s` out of its edge, placed by its zone and span (the monitor's pixels).
fn open_panel(m: &mut Mon, s: &crate::model::shell_slots::Slot, panel: Panel, by_hover: bool, now: f64) {
    if let Panel::TrayMenu(key) = panel {
        // The program's menu is read again, it may have changed.
        crate::shell::tray_menu::read(key);
    }
    let w = widget_at(s, panel, by_hover);
    m.open_drawer(w.kind, s.side, now);
    m.drawers.popout_item = w.item.or(m.drawers.popout_item);
    m.widget = Some(w);
}

/// The widget `s` as the hanger of `panel`'s drawer.
fn widget_at(s: &crate::model::shell_slots::Slot, panel: Panel, by_hover: bool) -> WidgetAt {
    let vertical = matches!(s.side, Side::Left | Side::Right);
    let anchor = if vertical { (s.at.t, s.at.b) } else { (s.at.l, s.at.r) };
    WidgetAt { index: s.index, kind: crate::shell::bar_panel::kind_of(panel), side: s.side, zone: s.zone, anchor, text: String::new(), at: Box2::default(), by_hover, item: panel.popout_item() }
}

/// **A hover-mode widget's panel** opens when the pointer rests on the widget and closes when it
/// leaves widget and drawer ([`crate::model::shell_pointer::panel_move`]); the catcher's
/// mouse-leave reports `None`. Moving along a widget from one glyph or icon to another changes
/// the panel it opened. Whether a panel opened or closed.
fn hover_panel(m: &mut Mon, at: Option<(f32, f32)>, now: f64) -> bool {
    use crate::model::shell_pointer::{panel_move, Out, PanelMove, Under};
    let (slots, under) = verdict(m, at);
    let out = m.open_widget().map(|w| Out { side: w.side, index: w.index, by_hover: w.by_hover });
    let (on, part) = match &under {
        Under::Slot(n) => (Some(*n), None),
        Under::Part { slot: Some(n), id } => (Some(*n), Some(id)),
        _ => (None, None),
    };
    let wanted = |m: &Mon, n: usize| at.and_then(|(x, y)| panel_at(m, &slots[n], part, x, y));
    let place = |n: usize| (slots[n].side, slots[n].index);
    let part_of = |m: &Mon, n: usize| (slots[n].side, slots[n].index, wanted(m, n).and_then(|p| p.popout_item()).unwrap_or(0));
    let here = on.map(|n| part_of(m, n));
    let hushed = m.drawers.hushed(here);
    let hung = m.open_widget().filter(|w| w.by_hover).map(|w| (w.side, w.index, w.item));
    let mut mv = panel_move(&slots, &under, out);
    if let Some((side, index, _)) = hung {
        // It goes when the pointer has been off it and its widget for a while, and is not on its way there.
        let own = matches!(under, Under::Drawer(_)) || on.map(place) == Some((side, index));
        let zones = m.zones;
        let gone = m.drawers.panel_left(own, side, at, &zones, now);
        if mv == PanelMove::Close && !gone {
            mv = PanelMove::Keep;
        }
    }
    // A hover panel opens once the pointer has rested on its widget for the hover delay; in place of
    // another one, once it has rested there at all.
    m.wait_at = at;
    if hushed && matches!(mv, PanelMove::Open(_)) {
        return false;
    }
    if let PanelMove::Open(n) = mv {
        let ready = if hung.is_some() { m.drawers.part_ready(Some(!(n as u64)), now) } else { m.drawers.panel_ready(Some(place(n)), now) };
        if !ready {
            return false;
        }
    } else {
        m.drawers.panel_ready(None, now);
    }
    match mv {
        PanelMove::Keep => {
            let other = hung.and_then(|(side, index, item)| {
                let n = on.filter(|n| place(*n) == (side, index))?;
                wanted(m, n).filter(|p| p.popout_item().is_some() && p.popout_item() != item).map(|p| (n, p))
            });
            if !m.drawers.part_ready(other.as_ref().and_then(|(_, p)| p.popout_item()), now) {
                return false;
            }
            let Some((n, panel)) = other else { return false };
            open_panel(m, &anchored(&slots[n], part), panel, true, now);
        }
        PanelMove::Close => m.close_widget(now),
        PanelMove::Open(n) => {
            let Some(panel) = wanted(m, n) else { return false };
            open_panel(m, &anchored(&slots[n], part), panel, true, now);
        }
    }
    m.dirty = true;
    true
}

/// [`under_in`] for the monitor `id`'s point (`x`, `y`), in its pixels.
pub(crate) fn under_at(id: MonitorId, x: f32, y: f32) -> Found {
    let st = state();
    st.mons.iter().find(|m| m.id == id).map(|m| under_in(m, x, y)).unwrap_or_default()
}

/// Tell the drawers where along `side` the pointer is and where their triggers lie now.
fn aim(m: &mut Mon, side: Option<Side>, at: Option<(f32, f32)>) {
    m.drawers.along = at.map(|(x, y)| if matches!(side, Some(Side::Left | Side::Right)) { y } else { x });
    let zones = m.zones;
    m.drawers.set_triggers(&zones, (m.w as f32, m.h as f32), m.scale);
}

/// Which side of the frame the pointer is over (outside the hole), and whether it is on a
/// widget's slot there.
fn edge_under(m: &Mon, at: Option<(f32, f32)>) -> (Option<Side>, bool) {
    let h = m.zones.hole;
    let Some((x, y)) = at.filter(|_| h.r > h.l) else { return (None, false) };
    let side = if y < h.t {
        Side::Top
    } else if y >= h.b {
        Side::Bottom
    } else if x < h.l {
        Side::Left
    } else if x >= h.r {
        Side::Right
    } else {
        return (None, false);
    };
    (Some(side), under_in(m, x, y).slot.is_some())
}

/// **The pointer is over a hosted band** at (`x`, `y`) of `monitor`: over an empty part of it a
/// drawer on that edge that hovers opens; over a widget nothing does.
pub fn bar_hover(monitor: MonitorId, x: f32, y: f32) {
    if !hosting() {
        return;
    }
    let now = now_ms();
    let mut st = state();
    let Some(m) = st.mons.iter_mut().find(|m| m.id == monitor) else { return };
    let watched = hold(m);
    let (side, on_widget) = edge_under(m, Some((x, y)));
    aim(m, side, Some((x, y)));
    m.drawers.hover_edge_moved(side, on_widget, now);
    let panel = hover_panel(m, Some((x, y)), now);
    m.dirty |= m.drawers.moving(now);
    let dirty = m.dirty;
    let watch = m.drawers.watching() != watched;
    drop(st);
    if panel {
        crate::shell::bar_panel::changed();
    }
    if dirty {
        crate::shell::curtain::frame_paint(monitor);
    } else if watch {
        crate::shell::curtain::nudge();
    }
}

/// **The pointer left the hosted band's window**: a hover panel it opened is watched from here on, and closes
/// unless the pointer is on its way there.
pub fn bar_leave(monitor: MonitorId) {
    let now = now_ms();
    let mut st = state();
    let Some(m) = st.mons.iter_mut().find(|m| m.id == monitor) else { return };
    hold(m);
    let panel = hover_panel(m, None, now);
    let watch = m.drawers.watching();
    drop(st);
    if watch {
        crate::shell::curtain::nudge();
    }
    if panel {
        crate::shell::bar_panel::changed();
        crate::shell::curtain::frame_paint(monitor);
    }
}

/// Where the cursor really is, for a window that just lost it to another of ours.
fn pointer_from_cursor(monitor: MonitorId) {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    let bounds = state().mons.iter().find(|m| m.id == monitor).map(|m| m.bounds);
    let Some(b) = bounds else { return };
    let inside = p.x >= b.left && p.x < b.right && p.y >= b.top && p.y < b.bottom;
    let at = inside.then(|| ((p.x - b.left) as f32, (p.y - b.top) as f32));
    // Over the hole and over nothing of ours, the frame sees no pointer - unless a drawer out
    // on hover is watching it (spec frame-fixes §1.3).
    let at = at.filter(|&(x, y)| {
        let st = state();
        st.mons.iter().find(|m| m.id == monitor).is_some_and(|m| {
            m.drawers.watching() || m.region.iter().any(|r| r.contains(x, y)) || y < m.zones.hole.t || unsafe { WindowFromPoint(p) }.0 as isize == m.low.catcher
        })
    });
    pointer(monitor, at);
}

/// While a drawer is out on hover, the cursor is read on every pass of the render loop: the
/// catcher hears the pointer only over the frame, and a drawer must see it leave across the
/// desktop, or arrive across it while still sliding.
pub fn watch_pointer() {
    if !hosting() {
        return;
    }
    let touched = AT_EDGE.swap(false, Ordering::Relaxed);
    if HIDES.load(Ordering::Relaxed) {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        edge_pointer((p.x, p.y), touched, now_ms());
    }
    let watched: Vec<MonitorId> = state().mons.iter().filter(|m| m.drawers.watching()).map(|m| m.id).collect();
    for id in watched {
        pointer_from_cursor(id);
    }
}

/// Some edge hides itself; no margin stands round the strip; the pointer reached an edge since the last pass.
static HIDES: AtomicBool = AtomicBool::new(false);
static FLUSH: AtomicBool = AtomicBool::new(false);
static AT_EDGE: AtomicBool = AtomicBool::new(false);

/// **The pointer moved to `p`** (the mouse hook's word, on its thread): at an edge of one of `screens` the
/// render thread looks. Nothing of ours stands at an edge whose band is away, so nothing else would say it.
pub fn edge_touched(p: (f64, f64), screens: &[crate::model::geom::Rect]) {
    if HIDES.load(Ordering::Relaxed) && shell_layout::at_edge(p, screens) && !AT_EDGE.swap(true, Ordering::Relaxed) {
        crate::shell::curtain::nudge();
    }
}

/// The bands that hide themselves, with the pointer at `p` of the screen ([`Drawers::hover_bands`]): on every
/// monitor when it `touched` an edge, else where one is out or waits.
pub fn edge_pointer(p: (i32, i32), touched: bool, now: f64) {
    let mut st = state();
    for i in 0..st.mons.len() {
        let thick = st.thick(i);
        let m = &mut st.mons[i];
        if !m.drawers.hides() || !(touched || m.drawers.watching_bands()) {
            continue;
        }
        let (x, y) = (p.0 - m.bounds.left, p.1 - m.bounds.top);
        let at = (!m.aside && x >= 0 && y >= 0 && x < m.w && y < m.h).then_some((x as f32, y as f32));
        let held = m.dragging.is_some() || crate::shell::menu::is_open();
        m.dirty |= m.drawers.hover_bands(at, (m.w as f32, m.h as f32), m.scale, thick, held, now);
    }
}

/// How often the cursor is read while a drawer watches it.
const WATCH_MS: f64 = 33.0;

/// A press anywhere on screen that the catcher did not take (the mouse hook's): drawers
/// opened by request close on it, as caelestia's focus grab does.
pub fn outside_press(x: i32, y: i32) {
    if !hosting() {
        return;
    }
    outside_press_at(x, y, now_ms());
}

/// [`outside_press`] at a given time. The bar's own window is not ours to close on: its press
/// is the bar's (a panel's widget toggles its drawer there).
pub fn outside_press_at(x: i32, y: i32, now: f64) {
    let on_bar = crate::shell::bar::over_bar(x, y);
    let mut st = state();
    let mut ids = Vec::new();
    for m in st.mons.iter_mut() {
        let lx = (x - m.bounds.left) as f32;
        let ly = (y - m.bounds.top) as f32;
        let on_us = on_bar || m.region.iter().any(|r| r.contains(lx, ly));
        if !on_us {
            m.drawers.dismiss(now);
            ids.push(m.id);
        }
    }
    let keyboard = st.mons.iter().any(|m| m.drawers.wants_keyboard());
    let was_panel = st.mons.iter().any(|m| m.widget.is_some() && !ids.is_empty());
    drop(st);
    if !keyboard {
        crate::shell::keyboard::set_ours_foreground(false);
    }
    if was_panel {
        crate::shell::bar_panel::changed();
    }
    for id in ids {
        crate::shell::curtain::frame_paint(id);
    }
}

// ------------------------------------------------------------------------------ actions

/// **A bar widget's panel opens as a drawer** out of `side` of `monitor`, placed by the widget's
/// `zone` and `anchor` (its span along that edge, the monitor's pixels). The same widget again
/// closes it; another one moves it - one panel at a time, and one drawer per edge.
#[allow(clippy::too_many_arguments)]
pub fn open_widget(monitor: MonitorId, index: usize, kind: Kind, side: Side, zone: Zone, anchor: (f32, f32), text: &str, item: Option<u64>) {
    open_widget_item_at(monitor, index, kind, side, zone, anchor, text, item, now_ms());
    crate::shell::curtain::frame_paint(monitor);
}

/// [`open_widget`] at a given time, for a panel that is no popout.
pub fn open_widget_at(monitor: MonitorId, index: usize, kind: Kind, side: Side, zone: Zone, anchor: (f32, f32), text: &str, now: f64) {
    open_widget_item_at(monitor, index, kind, side, zone, anchor, text, None, now);
}

/// [`open_widget`] at a given time.
#[allow(clippy::too_many_arguments)]
pub fn open_widget_item_at(monitor: MonitorId, index: usize, kind: Kind, side: Side, zone: Zone, anchor: (f32, f32), text: &str, item: Option<u64>, now: f64) {
    let mut st = state();
    let Some(m) = st.mons.iter_mut().find(|m| m.id == monitor) else { return };
    let same = m.open_widget().filter(|w| w.index == index && w.side == side && w.item == item).map(|w| w.by_hover);
    if same == Some(true) {
        // The hand that came to open it finds it open already: from now on it stays.
        m.widget.iter_mut().for_each(|w| w.by_hover = false);
    } else if same.is_some() {
        m.close_widget(now);
        m.drawers.hush((side, index, item.unwrap_or(0)));
    } else {
        m.open_drawer(kind, side, now);
        m.drawers.popout_item = item.or(m.drawers.popout_item);
        m.widget = Some(WidgetAt { index, kind, side, zone, anchor, text: text.into(), at: Box2::default(), by_hover: false, item });
    }
    m.dirty = true;
}

/// A zone's span along its edge, as the drawer's anchor.
fn span_of(slot: &crate::model::shell_slots::Slot) -> (f32, f32) {
    if matches!(slot.side, Side::Left | Side::Right) { (slot.at.t, slot.at.b) } else { (slot.at.l, slot.at.r) }
}

/// **A zone's "+N" pill pressed**: the overflow drawer (hidden widgets as rows, `index:kind` each)
/// comes out of the pill's edge, aligned to the pill like any widget's panel; pressed again, it closes.
pub fn open_overflow(monitor: MonitorId, slot: &crate::model::shell_slots::Slot) {
    let text = {
        let st = state();
        let list = &st.settings.shell.edge(slot.side).widgets;
        slot.more.iter().filter_map(|&i| list.get(i).map(|w| format!("{i}:{}", w.kind.word()))).collect::<Vec<_>>().join(",")
    };
    crate::shell::bar_panel::toggle_overflow(monitor, slot.index, slot.side, slot.zone, span_of(slot), &text);
}

/// **A widget in the overflow drawer pressed** (`index` in the edge's list): the drawer closes and the
/// widget does what a press on it would do on the band, its panel coming out of where the pill stands.
pub fn press_hidden(index: usize) {
    use crate::model::bar_widgets::Button as B;
    let now = now_ms();
    let mut st = state();
    let out = st.mons.iter_mut().find_map(|m| {
        let at = m.open_widget().filter(|w| w.kind == Kind::Overflow)?.clone();
        m.close_widget(now);
        m.dirty = true;
        Some((m.id, at.side, at.zone, at.anchor))
    });
    let Some((id, side, zone, anchor)) = out else { return };
    let Some(w) = st.settings.shell.edge(side).widgets.get(index).cloned() else { return };
    drop(st);
    let vertical = matches!(side, Side::Left | Side::Right);
    let at = if vertical { Box2::new(0.0, anchor.0, 0.0, anchor.1) } else { Box2::new(anchor.0, 0.0, anchor.1, 0.0) };
    let slot = crate::model::shell_slots::Slot {
        index,
        kind: w.kind,
        side,
        zone,
        form: crate::model::shell_slots::Form::Inline,
        at,
        step: 0,
        floats: 0,
        open: w.open_mode(),
        more: Vec::new(),
    };
    press_widget(id, &w, &slot, None, None, B::Left, w.kind.panel());
    crate::shell::bar_panel::changed();
}

/// Close every panel. Whether one was open.
pub fn close_widgets() -> bool {
    let now = now_ms();
    let mut st = state();
    let mut ids = Vec::new();
    for m in st.mons.iter_mut() {
        if m.open_widget().is_some() {
            m.close_widget(now);
            m.dirty = true;
            ids.push(m.id);
        }
    }
    drop(st);
    for id in &ids {
        crate::shell::curtain::frame_paint(*id);
    }
    !ids.is_empty()
}

/// The widget whose panel is out on `monitor`.
pub fn widget_open_from(monitor: MonitorId) -> Option<usize> {
    let st = state();
    let m = st.mons.iter().find(|m| m.id == monitor)?;
    m.open_widget().map(|w| w.index)
}

/// Which panel is out, on any monitor.
pub fn widget_kind() -> Option<Kind> {
    let st = state();
    st.mons.iter().find_map(|m| m.open_widget().map(|w| w.kind))
}

/// The monitor a panel is out on.
pub fn widget_monitor() -> Option<MonitorId> {
    let st = state();
    st.mons.iter().find(|m| m.open_widget().is_some()).map(|m| m.id)
}

/// **The shelf's drawer** (ticket 17): the model's view arrived (`Some`: the monitor it hangs
/// under and what from) or went down. It comes out of the shelf widget's edge, whichever edge
/// that is, and stays while the model keeps the view.
pub fn shelf_view(open: Option<(MonitorId, crate::model::bar::PanelAnchor)>) {
    shelf_view_at(open, now_ms());
    match open {
        Some((monitor, _)) => crate::shell::curtain::frame_paint(monitor),
        None => repaint_all(),
    }
}

/// [`shelf_view`] at a given time, without the repaint.
pub fn shelf_view_at(open: Option<(MonitorId, crate::model::bar::PanelAnchor)>, now: f64) {
    let Some((monitor, anchor)) = open else {
        let mut st = state();
        for m in st.mons.iter_mut() {
            if m.open_widget().is_some_and(|w| w.kind == Kind::Shelf) {
                m.drawers.close(Kind::Shelf, now);
                m.dirty = true;
            }
        }
        return;
    };
    let bar_x = crate::shell::bar::panel_anchor(monitor, anchor).map(|a| a.0);
    let bar_index = crate::shell::bar::shelf_index();
    let (index, side, zone, anchor) = {
        let st = state();
        let Some(m) = st.mons.iter().find(|m| m.id == monitor) else { return };
        // The top edge, at the button or the zone.
        let x = bar_x.map_or(m.w as f32 / 2.0, |x| (x - m.bounds.left) as f32);
        (bar_index.unwrap_or(usize::MAX), Side::Top, Zone::Center, (x, x))
    };
    open_shelf_at(monitor, index, side, zone, anchor, now);
}

/// The shelf's drawer out of `side` of `monitor`, placed by `zone` and `anchor` (the monitor's
/// pixels). Another panel on the monitor makes way; one already out follows the widget.
pub fn open_shelf_at(monitor: MonitorId, index: usize, side: Side, zone: Zone, anchor: (f32, f32), now: f64) {
    let mut st = state();
    let Some(m) = st.mons.iter_mut().find(|m| m.id == monitor) else { return };
    let work = (m.w as f32 / m.scale, m.h as f32 / m.scale);
    if !m.open_widget().is_some_and(|w| w.kind == Kind::Shelf) {
        m.open_drawer(Kind::Shelf, side, now);
    }
    let at = m.widget.as_ref().map(|w| w.at).unwrap_or_default();
    m.widget = Some(WidgetAt { index, kind: Kind::Shelf, side, zone, anchor, text: String::new(), at, by_hover: false, item: None });
    m.dirty = true;
    drop(st);
    shelf_ui::set_work(work.0, work.1);
}

/// Whether a screen point is on the shelf's drawer or on the shelf widget of an edge: a press
/// there is not an outside press.
pub fn over_shelf(x: i32, y: i32) -> bool {
    let st = state();
    st.mons.iter().any(|m| {
        let (lx, ly) = ((x - m.bounds.left) as f32, (y - m.bounds.top) as f32);
        m.widget.as_ref().is_some_and(|w| w.kind == Kind::Shelf && w.at.grow(2.0).contains(lx, ly))
    })
}

/// Open or close a drawer on the monitor under the cursor (keys).
pub fn toggle(kind: Kind) {
    toggle_by(kind, Drawers::toggle);
}

/// [`toggle`] by a press on a button of the shell's, which answers though the drawer's switch is off.
fn press_drawer(kind: Kind) {
    toggle_by(kind, Drawers::press);
}

fn toggle_by(kind: Kind, how: fn(&mut Drawers, Kind, f64)) {
    if !hosting() {
        return;
    }
    // The keyboard is the launcher's now: nothing typed there may end up in a password.
    crate::shell::bar_panel::forget_secret();
    if kind == Kind::Launcher && !APPS.load(Ordering::Relaxed) {
        // A chord opens the Launcher even where nothing placed asked for the app list.
        crate::shell::apps::set_wake(|| data_changed());
        crate::shell::apps::refresh();
    }
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    let now = now_ms();
    let mut st = state();
    let idx = st
        .mons
        .iter()
        .position(|m| p.x >= m.bounds.left && p.x < m.bounds.right && p.y >= m.bounds.top && p.y < m.bounds.bottom)
        .unwrap_or(0);
    if st.mons.is_empty() {
        return;
    }
    if kind == Kind::Launcher {
        st.launcher.query.clear();
        st.launcher.selected = 0;
    }
    if kind == Kind::Session {
        st.session_selected = 0;
    }
    let m = &mut st.mons[idx];
    how(&mut m.drawers, kind, now);
    if tracing() {
        trace(&format!("toggle {kind:?} open={}", m.drawers.get(kind).is_open()));
    }
    m.dirty = true;
    let catcher = m.catcher;
    let id = m.id;
    let keyboard = m.drawers.wants_keyboard();
    drop(st);
    take_keyboard(catcher, keyboard);
    crate::shell::curtain::frame_paint(id);
}

/// The window that had the keyboard before a panel's field took it.
static KEYS_FROM: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// The open panel's field has the keyboard, or gives it back to the window it was taken from.
pub(crate) fn keys_for_panel(take: bool) {
    let catcher = widget_monitor().and_then(catcher_of).unwrap_or(0);
    if take {
        KEYS_FROM.store(unsafe { GetForegroundWindow() }.0 as isize, Ordering::Relaxed);
        return take_keyboard(catcher, true);
    }
    crate::shell::keyboard::set_ours_foreground(false);
    let from = KEYS_FROM.swap(0, Ordering::Relaxed);
    let ours_still = state().mons.iter().any(|m| m.catcher == unsafe { GetForegroundWindow() }.0 as isize);
    if from != 0 && ours_still {
        let _ = crate::shell::place::foreground(hwnd(from));
    }
}

fn take_keyboard(catcher: isize, take: bool) {
    if take {
        crate::shell::keyboard::set_ours_foreground(true);
        unsafe {
            let _ = SetForegroundWindow(hwnd(catcher));
        }
    } else {
        crate::shell::keyboard::set_ours_foreground(false);
    }
}

/// What the OSD shows instead of its sliders: a glyph and a line (night light, media), set by
/// [`osd_notice`] and dropped by the next volume or brightness event.
pub static NOTICE: Mutex<Option<(&'static str, String)>> = Mutex::new(None);

/// [`NOTICE`] as the OSD of `m` has it: one that was pointed at or asked for is there for its sliders.
pub fn notice(m: &Mon) -> Option<(&'static str, String)> {
    use crate::model::drawers::Why;
    let wanted = matches!(m.drawers.osd.why, Some(Why::Hover | Why::Asked { .. }));
    if wanted { None } else { NOTICE.lock().unwrap_or_else(|e| e.into_inner()).clone() }
}

/// Shows `glyph` and `text` in the OSD drawer.
pub fn osd_notice(glyph: &'static str, text: String) {
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some((glyph, text));
    show_osd();
}

/// Something to say that a panel cannot: a card where cards are taken, else the OSD's line.
pub(crate) fn tell(glyph: &'static str, title: &str, body: &str) {
    if notifs::taken() {
        notifs::push("NiriWin".into(), title.into(), body.into());
    } else {
        osd_notice(glyph, if body.is_empty() { title.into() } else { format!("{title}. {body}") });
    }
}

/// The night-light and media verbs (`.scratch/shell-taskbar`): the act, then its OSD. With no
/// media session the media verbs say nothing.
pub fn system_verb(a: crate::model::actions::Action) {
    use crate::model::actions::Action;
    use crate::shell::bar_data::{self as bd, Command};
    if a == Action::ToggleNightLight {
        bd::switch(bd::Switch::NightLight);
        let on = bd::current().night_light.unwrap_or(false);
        osd_notice("bedtime", if on { "Night light on" } else { "Night light off" }.into());
        return;
    }
    let c = match a {
        Action::MediaPlayPause => Command::PlayPause,
        Action::MediaNext => Command::Next,
        _ => Command::Previous,
    };
    let _ = std::thread::Builder::new().name("media-verb".into()).spawn(move || {
        crate::shell::sources::thread_init();
        crate::shell::sources::perform(c);
        // The player needs a moment to name the new track.
        std::thread::sleep(std::time::Duration::from_millis(400));
        if let Some(Some(m)) = crate::shell::sources::media() {
            osd_notice(if m.playing { "play_arrow" } else { "pause" }, m.title);
        }
    });
}

/// The volume or brightness changed (the OSD shows).
pub fn osd_event() {
    *NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    show_osd();
}

fn show_osd() {
    if !hosting() {
        return;
    }
    let now = now_ms();
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    let mut st = state();
    let mut ids = Vec::new();
    for m in st.mons.iter_mut() {
        if p.x >= m.bounds.left && p.x < m.bounds.right && p.y >= m.bounds.top && p.y < m.bounds.bottom {
            m.drawers.event_osd(now);
            m.dirty = true;
            ids.push(m.id);
        }
    }
    drop(st);
    for id in ids {
        crate::shell::curtain::frame_paint(id);
    }
}

// ------------------------------------------------------------------------------ windows

unsafe extern "system" fn picture_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => unsafe { DefWindowProcW(hwnd, msg, w, l) },
    }
}

/// Whether the frame, not the bar, takes this mouse message of the Bar layout's catcher: over a
/// panel's drawer (or while dragging its slider) the mouse is the frame's - the wheel too, whose
/// position is in screen coordinates.
pub fn takes_mouse(h: HWND, msg: u32, l: LPARAM) -> bool {
    // Before the lock: `sync` holds it while it opens the pair, and the creation messages come here.
    if !matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_MOUSEWHEEL) {
        return false;
    }
    let (x, y) = xy(l);
    let Some(st) = try_state() else { return false };
    let Some(m) = st.mons.iter().find(|m| m.catcher == h.0 as isize) else { return false };
    let (x, y) = match msg {
        WM_MOUSEWHEEL => (x - m.bounds.left as f32, y - m.bounds.top as f32),
        _ => (x, y),
    };
    // A widget on any edge but the top (whose press the bar's own path still takes) is the frame's.
    let f = under_in(m, x, y);
    m.dragging.is_some()
        || m.hits.iter().any(|(b, _)| b.contains(x, y))
        || f.slot.as_ref().is_some_and(|s| s.side != Side::Top)
        // A task on the top edge too: its press may start a carry.
        || matches!(f.part, Some(crate::shell::widgets::preset::Spot::Task { .. } | crate::shell::widgets::preset::Spot::TasksMore { .. }))
        // The empty strip or a rim of any edge: the zone's binding is the frame's to resolve.
        || (f.slot.is_none() && msg != WM_MOUSEMOVE && crate::model::shell_pointer::zone_at(&m.edges, x, y).is_some())
}

/// Whoever moves a window of the lower layer in the stack, it goes to the bottom.
fn stay_low(msg: u32, l: LPARAM) {
    if msg == WM_WINDOWPOSCHANGING {
        // The message's own contract: a WINDOWPOS of the sender's, ours to change.
        let at = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
        if at.flags.0 & SWP_NOZORDER.0 == 0 {
            at.hwndInsertAfter = HWND_BOTTOM;
        }
    }
}

unsafe extern "system" fn low_picture_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    stay_low(msg, l);
    unsafe { picture_proc(h, msg, w, l) }
}

unsafe extern "system" fn low_catcher_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    stay_low(msg, l);
    unsafe { frame_input(h, msg, w, l) }
}

unsafe extern "system" fn catcher_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // The Bar layout: the catcher is the bar's window (appbar callback, mouse, hover).
    // Over a panel's drawer (or dragging its slider) the mouse is the frame's.
    let keys = matches!(msg, WM_KEYDOWN | WM_CHAR | WM_ACTIVATE) && try_state().is_some_and(|st| st.mons.iter().any(|m| m.catcher == h.0 as isize && (m.drawers.wants_keyboard() || crate::shell::bar_panel::wants_keys())));
    if !keys && !takes_mouse(h, msg, l) {
        return unsafe { crate::shell::bar::wnd_proc(h, msg, w, l) };
    }
    unsafe { frame_input(h, msg, w, l) }
}

/// A message of a catcher that is the frame's to answer.
unsafe extern "system" fn frame_input(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => {
            // Only the launcher and the session menu take the foreground, and they take it
            // themselves; a click on the frame never steals it from the window you work in.
            LRESULT(MA_NOACTIVATE as isize)
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: core::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: h,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut t);
            }
            if let Some((id, _)) = mon_of(h) {
                let (x, y) = xy(l);
                pointer(id, Some((x, y)));
                drag_move(id, x, y);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            if let Some((id, _)) = mon_of(h) {
                pointer_from_cursor(id);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if let Some((id, _)) = mon_of(h) {
                let (x, y) = xy(l);
                if press(id, x, y) {
                    unsafe {
                        SetCapture(h);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            if let Some((id, _)) = mon_of(h) {
                let (x, y) = xy(l);
                click(id, x, y, Button::Left);
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if let Some((id, _)) = mon_of(h) {
                let (x, y) = xy(l);
                click(id, x, y, Button::Right);
            }
            LRESULT(0)
        }
        WM_MBUTTONUP => {
            if let Some((id, _)) = mon_of(h) {
                let (x, y) = xy(l);
                click(id, x, y, Button::Middle);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((w.0 >> 16) & 0xFFFF) as u16 as i16;
            if let Some((id, b)) = mon_of(h) {
                let (sx, sy) = xy(l);
                // The wheel's position is in screen coordinates.
                wheel(id, sx - b.left as f32, sy - b.top as f32, delta as i32);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            key(w.0 as u16);
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(w.0 as u32) {
                if !c.is_control() {
                    type_char(c);
                }
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            if (w.0 & 0xFFFF) as u32 == WA_INACTIVE {
                KEYS_FROM.store(0, Ordering::Relaxed);
                crate::shell::bar_panel::forget_secret();
                // The keyboard went elsewhere: the launcher and session menu go too.
                let now = now_ms();
                let mut st = state();
                let mut ids = Vec::new();
                for m in st.mons.iter_mut() {
                    if m.drawers.wants_keyboard() {
                        m.drawers.close(Kind::Launcher, now);
                        m.drawers.close(Kind::Session, now);
                        ids.push(m.id);
                    }
                }
                drop(st);
                crate::shell::keyboard::set_ours_foreground(false);
                for id in ids {
                    crate::shell::curtain::frame_paint(id);
                }
            }
            unsafe { DefWindowProcW(h, msg, w, l) }
        }
        _ => unsafe { DefWindowProcW(h, msg, w, l) },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

fn hit_at(id: MonitorId, x: f32, y: f32) -> Option<Hit> {
    let st = state();
    let m = st.mons.iter().find(|m| m.id == id)?;
    m.hit(x, y)
}

/// A press: sliders start dragging (and say so, so the window captures the mouse).
fn press(id: MonitorId, x: f32, y: f32) -> bool {
    let hit = hit_at(id, x, y);
    // A press the capture lost (a card carried out) must not stay half-pressed.
    if let Some(m) = state().mons.iter_mut().find(|m| m.id == id) {
        m.dragging = None;
        if hit.is_some() {
            m.drawers.pressed();
        }
    }
    // The shelf's cards: pressed, they may be carried out; its empty space is a marquee.
    if let Some(Hit::Shelf(c @ (shelf_ui::Ctl::Card(_) | shelf_ui::Ctl::Paste(_)))) = hit {
        if let Some(m) = state().mons.iter_mut().find(|m| m.id == id) {
            m.dragging = Some(Hit::Shelf(c));
        }
        shelf_ui::press(c, x, y);
        return true;
    }
    if let Some(Hit::Lasso(b, s)) = hit {
        if let Some(m) = state().mons.iter_mut().find(|m| m.id == id) {
            m.dragging = Some(Hit::Lasso(b, s));
        }
        shelf_ui::lasso_start((x - b.l) / s, (y - b.t) / s);
        return true;
    }
    if let Some(Hit::Level(l, b)) = hit {
        {
            let mut st = state();
            if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
                m.dragging = Some(Hit::Level(l, b));
            }
        }
        drag_move(id, x, y);
        return true;
    }
    if let Some(Hit::Slider(s, b)) = hit {
        {
            let mut st = state();
            if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
                m.dragging = Some(Hit::Slider(s, b));
            }
        }
        drawers_paint::hand_on(Some(s));
        drag_move(id, x, y);
        return true;
    }
    if let Some(Hit::Notif(n)) = hit {
        let mut st = state();
        if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
            m.dragging = Some(Hit::Notif(n));
            m.drag_from = x;
        }
        return true;
    }
    // A managed task or thumbnail may be carried to a pill; let go where it was, it is a click.
    let carried = match &hit {
        Some(Hit::Thumb(key, i)) => crate::shell::task_windows::group(*key).1.get(*i).and_then(|w| crate::model::tasks::draggable(crate::model::tasks::land_on(w))),
        _ => match under_at(id, x, y).part {
            // One the model does not manage goes to no pill, but it may be pinned to another place.
            Some(crate::shell::widgets::preset::Spot::Task { request, ident, .. }) => request.and_then(crate::model::tasks::draggable).or(ident.exe.map(|_| NO_WINDOW)),
            _ => None,
        },
    };
    if let Some(w) = carried {
        if let Some(m) = state().mons.iter_mut().find(|m| m.id == id) {
            m.dragging = Some(Hit::Carry(w, (x, y)));
        }
        return true;
    }
    // A curtain row may be dragged to a new place; let go where it was, it is a click.
    if let Some(Hit::CurtainIcon(k)) = hit {
        let mut st = state();
        if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
            m.dragging = Some(Hit::CurtainIcon(k));
            m.drag_from = y;
        }
        return true;
    }
    false
}

/// A task that stands for no window that may go to another workspace.
const NO_WINDOW: crate::model::ids::WindowId = crate::model::ids::WindowId(0);

/// **A task carried from one place of its widget to another** is pinned there: before the pinned one it was let
/// go on, after them all elsewhere in the widget.
fn repin(id: MonitorId, from: (f32, f32), to: (f32, f32)) {
    use crate::shell::widgets::preset::Spot;
    let (a, b) = (under_at(id, from.0, from.1), under_at(id, to.0, to.1));
    let (Some(Spot::Task { ident, .. }), Some(s), Some(t)) = (a.part, a.slot, b.slot) else { return };
    let Some(exe) = ident.exe.filter(|_| (s.side, s.index) == (t.side, t.index)) else { return };
    let before = match b.part {
        Some(Spot::Task { ident, .. }) => ident.exe,
        _ => None,
    };
    if before != Some(exe) {
        let (flat, pins) = widget_flat(s.side, s.index);
        crate::shell::task_menu::set_pins(flat, crate::model::tasks::pin_before(&pins, exe, before));
    }
}

/// The place of a widget in the list of all edges', and its pins.
pub(crate) fn widget_flat(side: Side, index: usize) -> (usize, Vec<String>) {
    let st = state();
    let flat = st.settings.shell.edges.iter().take(side as usize).map(|e| e.widgets.len()).sum::<usize>() + index;
    (flat, st.settings.shell.edge(side).widgets.get(index).map(|w| w.pinned.clone()).unwrap_or_default())
}

/// The workspace pill under a screen point, on any monitor: (monitor, workspace, the edge it is on).
fn pill_at(sx: f32, sy: f32) -> Option<(MonitorId, usize, Side)> {
    use crate::shell::widgets::preset::Spot as P;
    let st = state();
    st.mons.iter().find_map(|m| {
        let b = m.bounds;
        if sx < b.left as f32 || sx >= b.right as f32 || sy < b.top as f32 || sy >= b.bottom as f32 {
            return None;
        }
        let f = under_in(m, sx - b.left as f32, sy - b.top as f32);
        match (f.slot, f.part) {
            (Some(s), Some(P::Workspace { ws, .. } | P::Column { ws, .. } | P::Float { ws, .. })) => Some((m.id, ws, s.side)),
            _ => None,
        }
    })
}

/// Lights the pill a carried window is over (and only it), on whichever monitor.
fn carry_highlight(over: Option<(MonitorId, usize, Side)>) {
    use crate::shell::widgets::preset::{set_hover, HoverKey};
    let ids: Vec<MonitorId> = state().mons.iter().map(|m| m.id).collect();
    for id in ids {
        set_hover(id, over.filter(|o| o.0 == id).map(|(_, ws, side)| (side, HoverKey::Workspace(ws))));
    }
    repaint_all();
}

/// A monitor's point as a screen point.
fn to_screen(id: MonitorId, x: f32, y: f32) -> (f32, f32) {
    state().mons.iter().find(|m| m.id == id).map_or((x, y), |m| (x + m.bounds.left as f32, y + m.bounds.top as f32))
}

fn drag_move(id: MonitorId, _x: f32, y: f32) {
    let dragging = {
        let st = state();
        st.mons.iter().find(|m| m.id == id).and_then(|m| m.dragging.clone())
    };
    if let Some(Hit::Carry(_, from)) = dragging {
        let (sx, sy) = to_screen(id, _x, y);
        // Lit only once the press has travelled: a click lights nothing.
        let travelled = (_x - from.0).abs().max((y - from.1).abs()) > crate::model::tasks::DRAG_PX;
        carry_highlight(if travelled { pill_at(sx, sy) } else { None });
    }
    if let Some(Hit::Level(l, b)) = dragging {
        panels::set_level(l, (_x - b.l) / b.w());
    }
    if let Some(Hit::Shelf(c)) = dragging {
        shelf_ui::moved(c);
    }
    if let Some(Hit::Lasso(b, s)) = dragging {
        shelf_ui::lasso_move((_x - b.l) / s, (y - b.t) / s);
    }
    if let Some(Hit::Slider(s, b)) = dragging {
        let v = ((b.b - y) / b.h()).clamp(0.0, 1.0);
        drawers_paint::set_slider(s, v);
        osd_event();
    }
    if let Some(Hit::Notif(n)) = dragging {
        let from = state().mons.iter().find(|m| m.id == id).map(|m| m.drag_from).unwrap_or(_x);
        notifs::set_drag(n, _x - from);
        repaint_all();
    }
    if let Some(Hit::CurtainIcon(k)) = dragging {
        let from = state().mons.iter().find(|m| m.id == id).map(|m| m.drag_from).unwrap_or(y);
        if (y - from).abs() > 4.0 {
            drawers_paint::tray_drag(Some((k, y - from)));
            repaint_all();
        }
    }
}

fn click(id: MonitorId, x: f32, y: f32, button: Button) {
    if tracing() {
        trace(&format!("click {x},{y} {button:?}"));
    }
    let dragged = {
        let mut st = state();
        st.mons.iter_mut().find(|m| m.id == id).and_then(|m| m.dragging.take().map(|d| (d, m.drag_from)))
    };
    drawers_paint::hand_on(None);
    match dragged {
        // A notification let go past 30 % of its width goes (caelestia's `clearThreshold`);
        // short of it, it springs back - and a drag of almost nothing was a click.
        Some((Hit::Notif(n), from)) => {
            let moved = (x - from).abs();
            let width = 398.0 * state().mons.iter().find(|m| m.id == id).map(|m| m.scale).unwrap_or(1.0);
            notifs::set_drag(n, 0.0);
            if moved > width * 0.3 {
                notifs::dismiss(n);
                return;
            }
            if moved > 4.0 {
                repaint_all();
                return;
            }
        }
        Some((Hit::Shelf(c), _)) => {
            shelf_ui::release(c, x, y);
            return;
        }
        Some((Hit::Lasso(..), _)) => {
            shelf_ui::lasso_end();
            return;
        }
        Some((Hit::CurtainIcon(k), from)) if (y - from).abs() > 4.0 => {
            drawers_paint::tray_drop(k, y - from);
            repaint_all();
            return;
        }
        Some((Hit::CurtainIcon(_), _)) => drawers_paint::tray_drag(None),
        Some((Hit::Carry(w, from), _)) if button == Button::Left => {
            carry_highlight(None);
            let (sx, sy) = to_screen(id, x, y);
            let over = pill_at(sx, sy).map(|(m, ws, _)| (m, ws));
            use crate::model::tasks::{release, Released};
            match release(w, from, (x, y), over) {
                Released::Move { window, monitor, workspace } => {
                    if window != NO_WINDOW {
                        ask_move(monitor, window, workspace);
                        crate::shell::bar_panel::close();
                    }
                    return;
                }
                Released::Nothing => {
                    repin(id, from, (x, y));
                    return;
                }
                // The click it was: handled below as any press on a task or thumbnail.
                Released::Click => {}
            }
        }
        Some(_) => return,
        None => {}
    }
    let b = match button {
        Button::Left => crate::model::bar_widgets::Button::Left,
        Button::Right => crate::model::bar_widgets::Button::Right,
        Button::Middle => crate::model::bar_widgets::Button::Middle,
    };
    // In a skin of its own what a form has there answers first; beside it the bands are still the bands.
    let own = state().settings.skin.own();
    let own = own.then(|| hit_at(id, x, y)).flatten().filter(|h| !matches!(h, Hit::Inert | Hit::Away));
    if own.is_none() && edge_input(id, x, y, b) {
        return;
    }
    let Some(hit) = hit_at(id, x, y) else { return };
    act(id, hit, button);
}

fn shift_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    // Not `GetKeyState`: that is as this thread last heard, and the keyboard is another window's.
    let state = unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) };
    state < 0
}

fn wheel(id: MonitorId, x: f32, y: f32, delta: i32) {
    use crate::model::bar_widgets::Button as B;
    let hit = hit_at(id, x, y);
    let own = state().settings.skin.own();
    let over = own && matches!(hit, Some(Hit::Level(..) | Hit::Slider(..) | Hit::Shelf(_) | Hit::Lasso(..)));
    if !over && edge_input(id, x, y, if delta > 0 { B::WheelUp } else { B::WheelDown }) {
        return;
    }
    let up = delta > 0;
    use crate::model::actions::Action;
    use crate::model::events::BarSpot;
    match hit {
        Some(Hit::Pill) | Some(Hit::Workspace(_)) | Some(Hit::Window { .. }) => {
            ask(id, BarSpot::Act(if up { Action::WorkspaceUp } else { Action::WorkspaceDown }));
        }
        Some(Hit::Tabs) | Some(Hit::Tab(_)) => {
            let mut st = state();
            let now = now_ms();
            if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
                let n = if own { look::TABS } else { dash::TABS.len() };
                m.tab = if up { (m.tab + n - 1) % n } else { (m.tab + 1) % n };
                m.tab_anim.go(m.tab as f64, now);
                m.dirty = true;
            }
            drop(st);
            crate::shell::curtain::frame_paint(id);
        }
        Some(Hit::Calendar) => {
            let mut st = state();
            if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
                m.month_offset += if up { -1 } else { 1 };
                m.dirty = true;
            }
            drop(st);
            crate::shell::curtain::frame_paint(id);
        }
        Some(hit @ (Hit::Shelf(_) | Hit::Lasso(..))) => {
            // A card's hit does not say where the drawer stands; the column's, behind it, does.
            let column = state().mons.iter().find(|m| m.id == id).and_then(|m| {
                m.hits.iter().find_map(|(b, h)| match h {
                    Hit::Lasso(rest, s) if b.contains(x, y) => Some(((x - rest.l) / s, (y - rest.t) / s)),
                    _ => None,
                })
            });
            let sideways = shift_down() || hit == Hit::Shelf(shelf_ui::Ctl::Header);
            let (x, y) = column.unwrap_or((-1.0, -1.0));
            shelf_ui::scroll(delta, sideways, x, y);
        }
        Some(Hit::Slider(s, _)) => nudge(s, delta),
        Some(Hit::Level(l, _)) => panels::nudge_level(l, delta),
        _ => {}
    }
}

/// A wheel turn on a level: a notch (120) is 10 %, a precision wheel's finer steps less.
pub fn nudge(s: Slider, delta: i32) {
    drawers_paint::set_slider(s, drawers_paint::slider_value(s) + delta as f32 / 1200.0);
    osd_event();
}

/// A click on something of the frame.
fn act(id: MonitorId, hit: Hit, button: Button) {
    use crate::model::events::BarSpot;
    let now = now_ms();
    match (hit, button) {
        (Hit::Logo, Button::Left) => press_drawer(Kind::Launcher),
        (Hit::Power, Button::Left) => press_drawer(Kind::Session),
        (Hit::Workspace(ws), Button::Left) => ask(id, BarSpot::Land { workspace: ws, window: None }),
        (Hit::Window { workspace, window }, Button::Left) => ask(id, BarSpot::Land { workspace, window: Some(window) }),
        (Hit::Clock, Button::Left) => press_drawer(Kind::Dashboard),
        (Hit::Away, _) => close_all(),
        (Hit::Night, Button::Left) => {
            look::turn_night();
            crate::shell::bar::turn_page();
            repaint_all();
        }
        (Hit::Panel(c), Button::Left) => panels::click(c),
        (Hit::Shelf(c), Button::Left) => shelf_ui::click(c),
        (Hit::Tab(t), Button::Left) => {
            let mut st = state();
            if let Some(m) = st.mons.iter_mut().find(|m| m.id == id) {
                m.tab = t;
                m.tab_anim.go(t as f64, now);
                m.dirty = true;
            }
            drop(st);
            crate::shell::curtain::frame_paint(id);
        }
        (Hit::Tray(key) | Hit::CurtainIcon(key), b) => tray_click(id, key, None, b),
        (hit, b) => {
            if drawers_paint::act(id, &hit, b) {
                crate::shell::curtain::frame_paint(id);
            }
        }
    }
}

fn key(vk: u16) {
    if crate::shell::bar_panel::wants_keys() {
        match vk {
            v if v == VK_ESCAPE.0 => {
                crate::shell::bar_panel::forget_secret();
                repaint_all();
            }
            v if v == VK_BACK.0 => crate::shell::bar_panel::type_secret(None),
            v if v == VK_RETURN.0 => crate::shell::bar_panel::send_secret(),
            _ => {}
        }
        return;
    }
    let now = now_ms();
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.drawers.wants_keyboard()) else { return };
    let launcher = st.mons[idx].drawers.launcher.is_open();
    let id = st.mons[idx].id;
    if vk == VK_ESCAPE.0 {
        st.mons[idx].drawers.dismiss(now);
        drop(st);
        crate::shell::keyboard::set_ours_foreground(false);
        crate::shell::curtain::frame_paint(id);
        return;
    }
    if launcher {
        let n = launcher_ui::count(&st);
        let cols = st.settings.skin.launcher().1;
        let sel = st.launcher.selected;
        match vk {
            v if v == VK_UP.0 => st.launcher.selected = sel.checked_sub(cols).unwrap_or(sel % cols),
            v if v == VK_DOWN.0 => st.launcher.selected = if sel + cols < n { sel + cols } else { sel },
            v if v == VK_TAB.0 || (cols > 1 && v == VK_RIGHT.0) => st.launcher.selected = (sel + 1).min(n.saturating_sub(1)),
            v if cols > 1 && v == VK_LEFT.0 => st.launcher.selected = sel.saturating_sub(1),
            v if v == VK_HOME.0 => st.launcher.selected = 0,
            v if v == VK_END.0 => st.launcher.selected = n.saturating_sub(1),
            v if v == VK_BACK.0 => {
                st.launcher.query.pop();
                st.launcher.selected = 0;
            }
            v if v == VK_DELETE.0 => {
                st.launcher.query.clear();
                st.launcher.selected = 0;
            }
            v if v == VK_RETURN.0 => {
                drop(st);
                launcher_ui::choose(None);
                return;
            }
            _ => {}
        }
        let s = st.launcher.selected as f64;
        st.launcher.sel_anim.go(s, now);
    } else {
        let sel = st.session_selected;
        match vk {
            v if v == VK_UP.0 || v == VK_LEFT.0 => st.session_selected = sel.saturating_sub(1),
            v if v == VK_DOWN.0 || v == VK_RIGHT.0 || v == VK_TAB.0 => st.session_selected = (sel + 1).min(3),
            v if v == VK_RETURN.0 => {
                drop(st);
                drawers_paint::session_do(sel);
                return;
            }
            _ => {}
        }
    }
    st.mons[idx].dirty = true;
    drop(st);
    crate::shell::curtain::frame_paint(id);
}

fn type_char(c: char) {
    if crate::shell::bar_panel::wants_keys() {
        return crate::shell::bar_panel::type_secret(Some(c));
    }
    let mut st = state();
    let Some(idx) = st.mons.iter().position(|m| m.drawers.launcher.is_open()) else { return };
    st.launcher.query.push(c);
    st.launcher.selected = 0;
    let now = now_ms();
    st.launcher.sel_anim.go(0.0, now);
    st.mons[idx].dirty = true;
    let id = st.mons[idx].id;
    drop(st);
    crate::shell::curtain::frame_paint(id);
}
