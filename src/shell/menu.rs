//! **The one window every menu of this program is shown in** (ADR 0026), drawn by [`crate::shell::dress`] in the
//! skin that is on. What stands in it is a [`Menu`]; a new menu is a call of [`open`] with one, and has the
//! look, the motion, the keyboard and the placing of all the others with it. Nothing else in `src` may open a
//! native menu (`tests/menus.rs` holds that).
//!
//! The window is made once, on the pump's thread ([`prepare`]), and answers there; it is painted on the render
//! thread ([`pass`]). A menu stays up while its switches and sliders are worked and is made anew as it stands
//! open, so it shows what is true now.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::{w, HSTRING};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::UI::Accessibility::NotifyWinEvent;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_BACK, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, KillTimer, PostMessageW, SetLayeredWindowAttributes, SetTimer, SetWindowTextW, ShowWindow, CHILDID_SELF, EVENT_OBJECT_FOCUS,
    LWA_ALPHA, OBJID_CLIENT, SWP_SHOWWINDOW, SW_HIDE, WA_INACTIVE, WINDOW_EX_STYLE, WM_ACTIVATE, WM_APP, WM_CHAR, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_RBUTTONUP, WM_SYSKEYDOWN, WM_TIMER, WS_EX_LAYERED, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use crate::model::frame::Box2;
use crate::model::menu::{self as mm, Deed, Face, Key, Menu, Open, Row, Spot, State};
use crate::model::shell_config::Side;
use crate::model::skin::Skin;
use crate::shell::dress::{self, Dress, Inks};
use crate::shell::frame::gfx::{self, Align, Font};
use crate::shell::frame::look::Small;
use crate::shell::gpu::{Gpu, Kind, Surface};
use crate::shell::paint::Kit;
use crate::shell::{curtain, keyboard, motion, overlay, zorder};

/// Where a menu is asked for, and what it reads.
#[derive(Clone, Copy, Default)]
pub struct Ask {
    /// The pointer, on the screen.
    pub at: (i32, i32),
    /// The band it was asked on: the menu stands off it.
    pub clear: Option<(Side, RECT)>,
    /// The readings it shows ([`crate::shell::bar_data::Group`]): taken while it is up.
    pub readings: u32,
}

impl Ask {
    /// At the pointer.
    pub fn here(readings: u32) -> Ask {
        let mut p = POINT::default();
        let _ = unsafe { GetCursorPos(&mut p) };
        Ask { at: (p.x, p.y), clear: None, readings }
    }
}

type Run = Arc<dyn Fn(usize, Option<u32>) + Send + Sync>;
type Make = Arc<dyn Fn() -> Option<(Menu<usize>, Run)> + Send + Sync>;

/// The menu that is up.
struct Live {
    ask: Ask,
    make: Make,
    run: Run,
    menu: Menu<usize>,
    nav: Open,
    /// The monitor and the window, px of the desktop; the menu's scale.
    screen: Box2,
    win: Box2,
    u: f32,
    /// The slider in the hand, by its row.
    drag: Option<usize>,
    /// Who had the keyboard.
    from: isize,
    turn: u64,
    /// Where the pointer was last: a window that comes up under a resting one moves nothing.
    seen: (i32, i32),
}

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static OPEN: AtomicBool = AtomicBool::new(false);
static TURN: AtomicU64 = AtomicU64::new(0);
static LIVE: Mutex<Option<Live>> = Mutex::new(None);
static ASKED: Mutex<Option<(Ask, Make)>> = Mutex::new(None);
/// Something of it is to be drawn; something of it still moves.
static DIRTY: AtomicBool = AtomicBool::new(false);
static MOVING: AtomicBool = AtomicBool::new(false);

const WM_OPEN: u32 = WM_APP + 0x51;
const WM_SHUT: u32 = WM_APP + 0x52;
const WM_GONE: u32 = WM_APP + 0x53;
/// It is made anew this often while it is up.
const FRESH: usize = 1;
const FRESH_MS: u32 = 350;
const GAP: f32 = 8.0;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn window() -> HWND {
    HWND(WINDOW.load(Ordering::Relaxed) as *mut _)
}

/// How many times a menu was asked for: what comes late (a tray program's own) looks whether it is still wanted.
static ASKS: AtomicU64 = AtomicU64::new(0);

/// One more was asked for; its number.
pub(crate) fn ask() -> u64 {
    ASKS.fetch_add(1, Ordering::Relaxed) + 1
}

pub(crate) fn asked() -> u64 {
    ASKS.load(Ordering::Relaxed)
}

/// The window, out of sight, on the thread that pumps.
pub fn prepare() {
    let ex = WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_LAYERED.0 | WS_EX_NOREDIRECTIONBITMAP.0);
    if let Some(h) = overlay::open(w!("NiriWinMenu"), w!("Menu"), Some(wnd_proc), overlay::Brush::None, ex, (0, 0, 1, 1)) {
        unsafe {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
        }
        WINDOW.store(h.0 as isize, Ordering::Relaxed);
    }
}

/// **A menu shown**: `build` says what stands in it (`None`: nothing, and it goes), as often as it is asked;
/// `pick` does what was chosen, with what a slider was moved to or a switch thrown to (1 or 0). From any thread; both are called on the pump's.
pub fn open<A: Clone + Send + Sync + 'static>(ask: Ask, build: impl Fn() -> Option<Menu<A>> + Send + Sync + 'static, pick: impl Fn(A, Option<u32>) + Send + Sync + 'static) {
    let pick = Arc::new(pick);
    let make: Make = Arc::new(move || {
        let mut acts = Vec::new();
        let menu = build()?.map(&mut |a| {
            acts.push(a);
            acts.len() - 1
        });
        let pick = pick.clone();
        let run = move |i: usize, v| {
            if let Some(a) = acts.get(i) {
                pick(a.clone(), v)
            }
        };
        Some((menu, Arc::new(run) as Run))
    });
    self::ask();
    *lock(&ASKED) = Some((ask, make));
    post(WM_OPEN);
}

fn post(msg: u32) {
    let _ = unsafe { PostMessageW(Some(window()), msg, WPARAM(0), LPARAM(0)) };
}

/// Whether a menu is up: what it hangs from stays.
pub fn is_open() -> bool {
    OPEN.load(Ordering::Relaxed)
}

/// A press anywhere on the screen (the mouse hook's word): off the menu, it goes.
pub fn outside_press(x: i32, y: i32) {
    if is_open() && !lock(&LIVE).as_ref().is_some_and(|l| l.body().contains(x as f32, y as f32)) {
        post(WM_SHUT);
    }
}

impl Live {
    /// Where a page `size` large (logical px) stands, px of the desktop, and what it grows from.
    fn stand(&self, size: (f32, f32)) -> (Box2, (f32, f32)) {
        let clear = self.ask.clear.map(|(s, r)| (s, Box2::new(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32)));
        mm::place((size.0 * self.u, size.1 * self.u), (self.ask.at.0 as f32, self.ask.at.1 as f32), clear, &self.screen, GAP * self.u)
    }

    fn page(&self) -> (&Menu<usize>, bool) {
        let (m, n) = self.menu.page(&self.nav.trail);
        (m, n > 0)
    }

    fn body(&self) -> Box2 {
        let (m, deep) = self.page();
        let p = mm::plan(m, deep);
        self.stand((p.w, p.h)).0
    }

    /// The window has room for every page and what they throw round them: turning to one moves nothing.
    fn fit(&mut self) {
        let air = dress::MENU_AIR * self.u;
        let all = self.menu.sizes(false).into_iter().map(|s| self.stand(s).0).reduce(|a, b| Box2::new(a.l.min(b.l), a.t.min(b.t), a.r.max(b.r), a.b.max(b.b)));
        let all = all.unwrap_or_default().grow(air);
        self.win = Box2::new(all.l.floor(), all.t.floor(), all.r.ceil(), all.b.ceil());
        let at = (self.win.l as i32, self.win.t as i32, self.win.w() as i32, self.win.h() as i32);
        zorder::put(window(), zorder::Tier::Menu, Some(at), SWP_SHOWWINDOW);
    }

    /// A point of the window, in the page's logical px; `None`: off its body.
    fn at(&self, x: i32, y: i32) -> Option<(f32, f32)> {
        let b = self.body();
        let (x, y) = (x as f32 + self.win.l, y as f32 + self.win.t);
        b.contains(x, y).then(|| ((x - b.l) / self.u, (y - b.t) / self.u))
    }

    fn turn_page(&mut self, by: Option<f32>) {
        let room = self.body().h() / self.u;
        let (menu, mut nav) = (&self.menu, self.nav.clone());
        nav.turn_page(menu, by, room);
        self.nav = nav;
    }
}

fn redraw() {
    DIRTY.store(true, Ordering::Relaxed);
    curtain::nudge();
}

/// What is pointed at is the window's name: a screen reader says it, as it says a menu's own row.
fn say(l: &Live) {
    let words = l.nav.said(&l.menu);
    unsafe {
        let _ = SetWindowTextW(window(), &HSTRING::from(words));
        NotifyWinEvent(EVENT_OBJECT_FOCUS, window(), OBJID_CLIENT.0, CHILDID_SELF as i32);
    }
}

fn show() {
    let Some((ask, make)) = lock(&ASKED).take() else { return };
    let Some((menu, run)) = make().filter(|(m, _)| !m.rows.is_empty()) else { return shut(None) };
    // One that was up hands the keyboard's owner on.
    let from = lock(&LIVE).take().map_or_else(|| unsafe { GetForegroundWindow() }.0 as isize, |l| l.from);
    let (mut mi, monitor) = (MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() }, unsafe { MonitorFromPoint(POINT { x: ask.at.0, y: ask.at.1 }, MONITOR_DEFAULTTONEAREST) });
    let _ = unsafe { GetMonitorInfoW(monitor, &mut mi) };
    let r = mi.rcMonitor;
    let dpi = crate::shell::monitors::dpi_of(crate::model::ids::MonitorId(monitor.0 as usize as u64));
    let u = dpi as f32 / 96.0 * crate::shell::frame::state().settings.ui_scale;
    let mut seen = POINT::default();
    let _ = unsafe { GetCursorPos(&mut seen) };
    let mut l = Live {
        ask,
        make,
        run,
        menu,
        nav: Open::default(),
        screen: Box2::new(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32),
        win: Box2::default(),
        u,
        drag: None,
        from,
        turn: TURN.fetch_add(1, Ordering::Relaxed) + 1,
        seen: (seen.x, seen.y),
    };
    l.fit();
    say(&l);
    *lock(&LIVE) = Some(l);
    OPEN.store(true, Ordering::Relaxed);
    crate::shell::bar_data::want_menu(ask.readings);
    unsafe { SetTimer(Some(window()), FRESH, FRESH_MS, None) };
    redraw();
    let _ = crate::shell::place::foreground(window());
}

/// The menu goes; then what was chosen is done, with the keyboard back where it was.
fn shut(then: Option<(Run, usize, Option<u32>)>) {
    let was = lock(&LIVE).take();
    OPEN.store(false, Ordering::Relaxed);
    if let Some(l) = was {
        unsafe {
            let _ = KillTimer(Some(window()), FRESH);
            let _ = ReleaseCapture();
        }
        crate::shell::bar_data::want_menu(0);
        redraw();
        if unsafe { GetForegroundWindow() } == window() {
            keyboard::set_ours_foreground(false);
            if l.from != 0 {
                let _ = crate::shell::place::foreground(HWND(l.from as *mut _));
            }
        }
    }
    if let Some((run, i, v)) = then {
        run(i, v);
    }
}

/// Whether another window of this program is in front.
fn ours_in_front() -> bool {
    let h = unsafe { GetForegroundWindow() };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    h != window() && pid == std::process::id()
}

/// It is made anew from what is true now; nothing is under a hand that is moving it.
fn refresh() {
    // Another program's window may have put itself on top meanwhile.
    zorder::put(window(), zorder::Tier::Menu, None, Default::default());
    let Some(make) = lock(&LIVE).as_ref().filter(|l| l.drag.is_none()).map(|l| l.make.clone()) else { return };
    // Not under the lock: it asks the rest of the program.
    let made = make();
    let Some((menu, run)) = made else { return shut(None) };
    let mut live = lock(&LIVE);
    let Some(l) = live.as_mut() else { return };
    l.run = run;
    if l.menu != menu {
        let sizes = l.menu.sizes(false);
        let was = std::mem::replace(&mut l.menu, menu);
        l.nav.settle(&was, &l.menu);
        if l.menu.sizes(false) != sizes {
            l.fit();
        }
        drop(live);
        redraw();
    }
}

/// What a key or a press came to.
fn done(d: Deed<usize>, spot: Option<Spot>, trail: Vec<usize>) {
    match d {
        Deed::Close => shut(None),
        Deed::Nothing => {
            if let Some(l) = lock(&LIVE).as_mut() {
                l.turn_page(None);
                say(l);
            }
            redraw();
        }
        Deed::Run { act, value, stay } => {
            let (run, value) = {
                let mut live = lock(&LIVE);
                let Some(l) = live.as_mut() else { return };
                let mut value = value;
                if let (true, Some(s)) = (stay, spot) {
                    l.menu.answer(&trail, s, value);
                    // Pressed twice before it is made anew, a switch is where the second press put it.
                    value = value.or(l.menu.thrown(&trail, s));
                    say(l);
                }
                (l.run.clone(), value)
            };
            if stay {
                run(act, value);
                // The word of those who do it is waited for, not asked at once.
                unsafe { SetTimer(Some(window()), FRESH, FRESH_MS, None) };
                redraw();
            } else {
                shut(Some((run, act, value)));
            }
        }
    }
}

fn xy(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xFFFF) as u16 as i16 as i32, ((l.0 >> 16) & 0xFFFF) as u16 as i16 as i32)
}

fn slide(x: i32) {
    let d = {
        let live = lock(&LIVE);
        let Some(l) = live.as_ref() else { return };
        let Some(i) = l.drag else { return };
        let px = (x as f32 + l.win.l - l.body().l) / l.u;
        (l.nav.slide(&l.menu, i, Ok(px)), i, l.nav.trail.clone())
    };
    done(d.0, Some(Spot::Row(d.1)), d.2);
}

fn moved(x: i32, y: i32) {
    let mut live = lock(&LIVE);
    let Some(l) = live.as_mut() else { return };
    let on = (x + l.win.l as i32, y + l.win.t as i32);
    if std::mem::replace(&mut l.seen, on) == on {
        return;
    }
    let (page, deep) = l.page();
    let spot = l.at(x, y).and_then(|(x, y)| mm::plan(page, deep).at(x, y + l.nav.scroll));
    if l.nav.at != spot {
        l.nav.at = spot;
        say(l);
        drop(live);
        redraw();
    }
}

fn pressed(x: i32, y: i32) {
    let d = {
        let mut live = lock(&LIVE);
        let Some(l) = live.as_mut() else { return };
        let Some((x, y)) = l.at(x, y) else {
            drop(live);
            return shut(None);
        };
        let (page, deep) = l.page();
        let (spot, trail) = (mm::plan(page, deep).at(x, y + l.nav.scroll), l.nav.trail.clone());
        let mut nav = l.nav.clone();
        let d = nav.press(&l.menu, x, y);
        l.nav = nav;
        (d, spot, trail)
    };
    done(d.0, d.1, d.2);
}

fn key(k: Key) {
    let d = {
        let mut live = lock(&LIVE);
        let Some(l) = live.as_mut() else { return };
        let (at, trail, mut nav) = (l.nav.at, l.nav.trail.clone(), l.nav.clone());
        let d = nav.key(&l.menu, k);
        l.nav = nav;
        // Enter on a slider is its button.
        let level = matches!((at, k), (Some(Spot::Row(i)), Key::Enter) if matches!(l.page().0.rows.get(i), Some(Row::Level { .. })));
        let at = if let (true, Some(Spot::Row(i))) = (level, at) { Some(Spot::Mute(i)) } else { at };
        (d, at, trail)
    };
    done(d.0, d.1, d.2);
}

fn wheel(x: i32, y: i32, delta: i32) {
    let d = {
        let mut live = lock(&LIVE);
        let Some(l) = live.as_mut() else { return };
        let Some((x, y)) = l.at(x - l.win.l as i32, y - l.win.t as i32) else { return };
        match l.nav.level_at(&l.menu, x, y) {
            Some(i) => (l.nav.slide(&l.menu, i, Err(delta / 120 * mm::STEP)), Some(Spot::Row(i)), l.nav.trail.clone()),
            None => {
                l.turn_page(Some(-delta as f32 / 120.0 * 64.0));
                drop(live);
                return redraw();
            }
        }
    };
    done(d.0, d.1, d.2);
}

unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    const WM_MOUSELEAVE: u32 = 0x02A3;
    let (x, y) = xy(l);
    match msg {
        WM_OPEN => show(),
        WM_SHUT => shut(None),
        WM_GONE => {
            if !is_open() {
                let _ = unsafe { ShowWindow(h, SW_HIDE) };
            }
        }
        WM_TIMER => refresh(),
        WM_ACTIVATE => {
            let ours = (w.0 & 0xFFFF) as u32 != WA_INACTIVE;
            // Another window of this program that takes the keyboard has said so itself, maybe before this.
            if ours || !ours_in_front() {
                keyboard::set_ours_foreground(ours);
            }
            if !ours && is_open() {
                post(WM_SHUT);
            }
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
            let _ = unsafe { TrackMouseEvent(&mut t) };
            if lock(&LIVE).as_ref().is_some_and(|l| l.drag.is_some()) {
                slide(x);
            } else {
                moved(x, y);
            }
        }
        WM_MOUSELEAVE => {
            if let Some(l) = lock(&LIVE).as_mut() {
                l.nav.at = None;
            }
            redraw();
        }
        WM_LBUTTONDOWN => {
            let mut live = lock(&LIVE);
            let on = live.as_mut().and_then(|l| {
                let (x, y) = l.at(x, y)?;
                l.drag = l.nav.level_at(&l.menu, x, y);
                l.drag
            });
            drop(live);
            if on.is_some() {
                unsafe { SetCapture(h) };
                slide(x);
            }
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let held = lock(&LIVE).as_mut().and_then(|l| l.drag.take());
            if held.is_some() {
                let _ = unsafe { ReleaseCapture() };
            } else {
                pressed(x, y);
            }
        }
        WM_MOUSEWHEEL => wheel(x, y, ((w.0 >> 16) & 0xFFFF) as u16 as i16 as i32),
        WM_KEYDOWN => {
            let back = !lock(&LIVE).as_ref().is_some_and(|l| l.nav.trail.is_empty());
            let vk = w.0 as u16;
            let k = [(VK_UP, Key::Up), (VK_DOWN, Key::Down), (VK_TAB, Key::Down), (VK_LEFT, Key::Left), (VK_RIGHT, Key::Right), (VK_HOME, Key::Home), (VK_END, Key::End), (VK_RETURN, Key::Enter), (VK_SPACE, Key::Enter), (VK_ESCAPE, Key::Escape)];
            match k.iter().find(|(v, _)| v.0 == vk) {
                Some((_, k)) => key(*k),
                None if vk == VK_BACK.0 && back => key(Key::Escape),
                None => {}
            }
        }
        WM_CHAR => {
            if let Some(c) = char::from_u32(w.0 as u32).filter(|c| c.is_alphanumeric()) {
                key(Key::Letter(c));
            }
        }
        // Alt puts a menu away, as everywhere.
        WM_SYSKEYDOWN => shut(None),
        _ => return unsafe { DefWindowProcW(h, msg, w, l) },
    }
    LRESULT(0)
}

// ------------------------------------------------------------------------------ the picture

/// What of a menu is on its way, kept by the render thread.
#[derive(Default)]
pub struct Painted {
    surface: Option<(Surface, i32, i32)>,
    turn: u64,
    /// How much of it is there, 0 to 1.
    here: f32,
    /// The body and the mark on the row that is pointed at, px of the window; how much of the mark is there.
    body: Box2,
    mark: Option<(Box2, f32)>,
    /// The page it shows, and how far in it still has to come (1 to 0, its sign the way).
    trail: Vec<usize>,
    slide: f32,
    /// How far each switch of the page is thrown.
    thrown: HashMap<(Vec<usize>, usize), f32>,
    behind: Option<Small>,
    last: Option<Still>,
    skin: Option<Dress>,
}

/// A menu as it is to be drawn.
#[derive(Clone)]
struct Still {
    menu: Menu<usize>,
    nav: Open,
    body: Box2,
    from: (f32, f32),
    u: f32,
}

/// Whether the render thread has something of a menu to do.
pub fn restless() -> bool {
    DIRTY.load(Ordering::Relaxed) || MOVING.load(Ordering::Relaxed)
}

/// **One pass of the render thread over the menu**: `dt` seconds since the last.
pub fn pass(gpu: &Gpu, p: &mut Painted, dt: f32) {
    if !DIRTY.swap(false, Ordering::Relaxed) && !MOVING.load(Ordering::Relaxed) {
        // A menu that is up follows a skin that is changed under it.
        if !is_open() || p.skin == Some(dress::now()) {
            return;
        }
    }
    let d = dress::now();
    p.skin = Some(d);
    let still = motion::reduced() || motion::anim_scale() <= 0.0;
    let near = |k: f32| if still { 1.0 } else { 1.0 - (-dt * k).exp() };
    let now = lock(&LIVE).as_ref().map(|l| {
        let (body, from) = {
            let (m, deep) = l.page();
            let q = mm::plan(m, deep);
            l.stand((q.w, q.h))
        };
        let (dx, dy) = (-l.win.l, -l.win.t);
        let body = Box2::new(body.l + dx, body.t + dy, body.r + dx, body.b + dy);
        (Still { menu: l.menu.clone(), nav: l.nav.clone(), body, from: (from.0 + dx, from.1 + dy), u: l.u }, l.win, l.screen, l.turn)
    });
    let mut moving = false;
    match now {
        Some((s, win, screen, turn)) => {
            let (w, h) = (win.w() as i32, win.h() as i32);
            match &mut p.surface {
                Some((f, sw, sh)) if (*sw, *sh) != (w, h) => {
                    if f.resize(w, h).is_err() {
                        p.surface = None;
                        return;
                    }
                    (*sw, *sh) = (w, h);
                }
                Some(_) => {}
                None => match gpu.surface(Kind::Menu, window(), w, h) {
                    Ok(f) => p.surface = Some((f, w, h)),
                    Err(_) => return,
                },
            }
            if p.turn != turn {
                *p = Painted { surface: p.surface.take(), turn, body: s.body, trail: s.nav.trail.clone(), skin: p.skin, ..Default::default() };
                if d.skin == Skin::Glass {
                    // Nothing of it is on the screen yet: what is copied is what it will lie on.
                    let at = Box2::new(win.l - screen.l, win.t - screen.t, win.r - screen.l, win.b - screen.t);
                    p.behind = crate::shell::skin::screen_small((screen.w() as u32, screen.h() as u32), s.u, (screen.l as i32, screen.t as i32), at).map(|mut b| {
                        b.at = Box2::new(b.at.l - at.l, b.at.t - at.t, b.at.r - at.l, b.at.b - at.t);
                        b.key = format!("menu@{turn}");
                        b
                    });
                }
            }
            if p.trail != s.nav.trail {
                p.slide = if s.nav.trail.len() > p.trail.len() { 1.0 } else { -1.0 };
                p.trail = s.nav.trail.clone();
                p.mark = None;
            }
            let k = near(26.0);
            p.here += (1.0 - p.here) * near(20.0);
            p.slide -= p.slide * near(18.0);
            p.body = toward(p.body, s.body, k);
            let (page, n) = s.menu.page(&s.nav.trail);
            let goal = mark_of(page, n > 0, &s.nav, s.body, s.u);
            p.mark = match (p.mark, goal) {
                (None, Some(g)) => Some((g, k)),
                (Some((b, a)), Some(g)) => Some((toward(b, g, near(38.0)), a + (1.0 - a) * k)),
                (Some((b, a)), None) => Some((b, a - a * k)).filter(|x| x.1 > 0.02),
                (None, None) => None,
            };
            for (i, r) in page.rows.iter().enumerate() {
                if let Row::Act { state: State::Switch(on), .. } = r {
                    let to = *on as u8 as f32;
                    let t = p.thrown.entry((s.nav.trail.clone(), i)).or_insert(to);
                    *t += (to - *t) * near(24.0);
                    moving |= (to - *t).abs() > 0.01;
                }
            }
            moving |= p.here < 0.995 || p.slide.abs() > 0.01 || far(&p.body, &s.body) || goal.is_some_and(|g| p.mark.is_some_and(|(b, a)| far(&b, &g) || a < 0.99)) || goal.is_none() && p.mark.is_some();
            if !moving {
                (p.here, p.slide, p.body) = (1.0, 0.0, s.body);
                p.mark = goal.map(|g| (g, 1.0));
            }
            p.last = Some(s);
        }
        None => {
            p.here -= p.here * near(34.0);
            if p.here < 0.03 || still {
                p.here = 0.0;
                p.last = None;
                p.behind = None;
            }
            moving = p.last.is_some();
        }
    }
    MOVING.store(moving, Ordering::Relaxed);
    let Some((surface, ..)) = &p.surface else { return };
    let _ = gpu.draw(surface, 96, |kit| {
        if let Some(s) = &p.last {
            paint(kit, &d, s, p);
        }
    });
    if p.last.is_none() {
        post(WM_GONE);
    }
}

fn toward(a: Box2, b: Box2, k: f32) -> Box2 {
    let f = |a: f32, b: f32| a + (b - a) * k;
    Box2::new(f(a.l, b.l), f(a.t, b.t), f(a.r, b.r), f(a.b, b.b))
}

fn far(a: &Box2, b: &Box2) -> bool {
    (a.l - b.l).abs().max((a.t - b.t).abs()).max((a.r - b.r).abs()).max((a.b - b.b).abs()) > 0.4
}

/// A box of a page on its body.
fn on(body: &Box2, b: &Box2, scroll: f32, u: f32) -> Box2 {
    Box2::new(body.l + b.l * u, body.t + (b.t - scroll) * u, body.l + b.r * u, body.t + (b.b - scroll) * u)
}

/// Where the mark stands: on a plain row, never on a slider or a cell, which have their own.
fn mark_of<A>(page: &Menu<A>, deep: bool, nav: &Open, body: Box2, u: f32) -> Option<Box2> {
    let s = nav.at?;
    let plain = match s {
        Spot::Back => true,
        Spot::Row(i) => !matches!(page.rows.get(i), Some(Row::Level { .. })),
        _ => false,
    };
    plain.then(|| mm::plan(page, deep).of(s)).flatten().map(|b| on(&body, &b, nav.scroll, u))
}

fn paint(kit: &Kit, d: &Dress, s: &Still, p: &Painted) {
    let u = s.u;
    dress::set_unit(u);
    let (page, n) = s.menu.page(&s.nav.trail);
    let grow = 0.90 + 0.10 * p.here;
    gfx::layer(kit, (p.here * 1.35).min(1.0), None, || {
        gfx::transformed(kit, 0.0, 0.0, grow, s.from.0, s.from.1, || {
            dress::menu(kit, d, p.body, p.behind.as_ref().map(|b| (b, b.at)), u);
            gfx::clip_rrect(kit, p.body.grow(-u), (dress::menu_corner(d.skin) - 1.0) * u, || {
                gfx::layer(kit, 1.0 - p.slide.abs(), None, || {
                    gfx::transformed(kit, p.slide * 28.0 * u, 0.0, 1.0, 0.0, 0.0, || {
                        let thrown = |i: usize| p.thrown.get(&(s.nav.trail.clone(), i)).copied();
                        rows(kit, d, page, n > 0, &s.nav, p.body, p.mark, &thrown, u);
                    });
                });
            });
        });
    });
}

/// **A menu drawn at rest** on `w` by `h` px, its corner at `at`: for the pictures and the goldens.
#[allow(clippy::too_many_arguments)]
pub fn paint_still<A>(kit: &Kit, menu: &Menu<A>, nav: &Open, at: (f32, f32), behind: Option<&Small>, u: f32) -> Box2 {
    let d = dress::now();
    dress::set_unit(u);
    let (page, n) = menu.page(&nav.trail);
    let q = mm::plan(page, n > 0);
    let body = Box2::new(at.0, at.1, at.0 + q.w * u, at.1 + q.h * u);
    dress::menu(kit, &d, body, behind.map(|b| (b, b.at)), u);
    rows(kit, &d, page, n > 0, nav, body, mark_of(page, n > 0, nav, body, u).map(|b| (b, 1.0)), &|_| None, u);
    body
}

#[allow(clippy::too_many_arguments)]
fn rows<A>(kit: &Kit, d: &Dress, page: &Menu<A>, deep: bool, nav: &Open, body: Box2, mark: Option<(Box2, f32)>, thrown: &dyn Fn(usize) -> Option<f32>, u: f32) {
    let q = mm::plan(page, deep);
    let c = &d.c;
    let quiet = dress::row_inks(d);
    let alarm = matches!(nav.at, Some(Spot::Row(i)) if matches!(page.rows.get(i), Some(Row::Act { alarm: true, .. })));
    let red = |on: bool| on.then(|| crate::shell::bar::ALARM.load());
    let marked = mark.map(|(b, a)| (b, dress::pointed(kit, d, b, b.l + 17.0 * u, red(alarm), a, u), a));
    // A row takes the mark's inks by how much of it the mark covers.
    let inks = |b: &Box2, alarm: bool| {
        let quiet = Inks { icon: red(alarm).unwrap_or(quiet.icon), ..quiet };
        let Some((m, i, a)) = &marked else { return quiet };
        let k = (m.intersect(b).h() / b.h()).clamp(0.0, 1.0) * a;
        Inks { ink: gfx::mix(quiet.ink, i.ink, k), icon: gfx::mix(quiet.icon, i.icon, k), quiet: gfx::mix(quiet.quiet, i.quiet, k) }
    };
    let font = |px: f32, weight: u16| Font::new(d.face(), px * u, weight);
    let icon = |name: &str, x: f32, y: f32, px: f32, rgb: u32| gfx::icon(kit, name, x, y, px * u, rgb, 1.0);
    let line = |b: &Box2, l: f32, r: f32| Box2::new(b.l + l * u, b.t, b.r - r * u, b.b);
    if let Some(h) = &q.head {
        let b = on(&body, h, nav.scroll, u);
        let cy = (b.t + b.b) / 2.0;
        if deep {
            let i = inks(&b, false);
            icon("chevron_left", b.l + 17.0 * u, cy, 13.0, i.icon);
            gfx::text(kit, &page.title, line(&b, 36.0, 8.0), font(13.0, 650), Align::Start, i.ink, 1.0);
        } else {
            let left = match &page.face {
                Face::None => 8.0,
                Face::Icon(name) => {
                    icon(name, b.l + 20.0 * u, cy, 19.0, c.accent);
                    42.0
                }
                Face::Program(exe) => {
                    let side = Box2::new(b.l + 6.0 * u, cy - 14.0 * u, b.l + 34.0 * u, cy + 14.0 * u);
                    crate::shell::widgets::program_icon(kit, u * 28.0 / 19.0, Some(exe).filter(|e| !e.is_empty()).map(String::as_str), side, c.ink);
                    42.0
                }
            };
            let t = line(&b, left, 8.0);
            let half = if page.note.is_empty() { t.b } else { cy + 1.0 * u };
            gfx::text(kit, &page.title, Box2::new(t.l, if page.note.is_empty() { t.t } else { t.t + 5.0 * u }, t.r, half), font(13.5, 680), Align::Start, c.ink, 1.0);
            gfx::text(kit, &page.note, Box2::new(t.l, half, t.r, t.b - 6.0 * u), font(11.0, 420), Align::Start, c.dim, 1.0);
        }
    }
    for (n, (r, b)) in page.rows.iter().zip(&q.rows).enumerate() {
        let b = on(&body, b, nav.scroll, u);
        if b.b < body.t || b.t > body.b {
            continue;
        }
        let (cx, cy, i) = (b.l + 17.0 * u, (b.t + b.b) / 2.0, inks(&b, matches!(r, Row::Act { alarm: true, .. })));
        match r {
            Row::Rule => {
                let y = cy.round();
                let (rgb, a, thick) = if d.skin == Skin::Stickers { (c.ink, 1.0, 1.5 * u) } else { (c.ink, 0.13, u.max(1.0)) };
                kit.fill_rect(b.l + 8.0 * u, y, b.w() - 16.0 * u, thick, rgb, a);
            }
            Row::Act { icon: name, label, note, state, enabled, .. } => {
                let a = if *enabled { 1.0 } else { 0.42 };
                gfx::icon(kit, name, cx, cy, 13.0 * u, i.icon, a);
                let mut right = 10.0;
                match state {
                    State::Switch(is) => {
                        let s = Box2::new(b.r - 38.0 * u, cy - 8.0 * u, b.r - 8.0 * u, cy + 8.0 * u);
                        dress::switch(kit, d, s, thrown(n).unwrap_or(*is as u8 as f32), i.ink, u);
                        right = 46.0;
                    }
                    State::Tick(is) => {
                        if *is {
                            icon("check", b.r - 17.0 * u, cy, 13.0, i.ink);
                        }
                        right = 32.0;
                    }
                    State::None => {}
                }
                words(kit, label, note, line(&b, if name.is_empty() { 12.0 } else { 36.0 }, right), font(12.5, 450), font(11.0, 420), &i, a);
            }
            Row::More { icon: name, label, note, .. } => {
                icon(name, cx, cy, 13.0, i.icon);
                icon("chevron_right", b.r - 15.0 * u, cy, 11.0, i.quiet);
                words(kit, label, note, line(&b, 36.0, 28.0), font(12.5, 450), font(11.0, 420), &i, 1.0);
            }
            Row::Level { icon: name, value, muted, .. } => {
                if matches!(nav.at, Some(Spot::Row(x)) if x == n) {
                    gfx::fill_rrect(kit, b, 9.0 * u, c.ink, 0.07);
                }
                if matches!(nav.at, Some(Spot::Mute(x)) if x == n) {
                    gfx::fill_circle(kit, cx, cy, 14.0 * u, c.ink, 0.13);
                }
                icon(name, cx, cy, 14.0, if *muted { c.dim } else { quiet.icon });
                let t = mm::track(&q.rows[n]);
                dress::slider(kit, d, on(&body, &t, nav.scroll, u), *value as f32 / 100.0, !muted, u);
                gfx::text(kit, &value.to_string(), Box2::new(b.r - 36.0 * u, b.t, b.r - 9.0 * u, b.b), font(12.0, 600), Align::End, if *muted { c.dim } else { c.ink }, 1.0);
            }
            Row::Pick { icon: name, label, cells, .. } => {
                let head = Box2::new(b.l, b.t, b.r, b.t + 24.0 * u);
                icon(name, cx, (head.t + head.b) / 2.0, 12.0, quiet.icon);
                let at = if let Some(Spot::Cell(x, c)) = nav.at { (x == n).then_some(c) } else { None };
                let named = at.or_else(|| cells.iter().position(|c| c.chosen)).and_then(|c| cells.get(c)).map_or("", |c| c.name.as_str());
                words(kit, label, named, line(&head, 36.0, 10.0), font(12.0, 450), font(11.0, 420), &quiet, 1.0);
                for (k, x) in cells.iter().enumerate() {
                    let b = on(&body, &mm::cell_of(&q.rows[n], cells.len(), k), nav.scroll, u).grow(-1.5 * u);
                    if x.chosen {
                        dress::chosen(kit, d, b, u);
                    } else if at == Some(k) {
                        gfx::fill_rrect(kit, b, if d.skin == Skin::Amber { 4.0 * u } else { b.h() / 2.0 }, c.ink, 0.16);
                    }
                    let rgb = if x.chosen { c.on } else { c.ink };
                    if x.icon.is_empty() {
                        gfx::text(kit, &x.text, b, font(12.0, if x.chosen { 700 } else { 500 }), Align::Center, rgb, 1.0);
                    } else {
                        icon(x.icon, (b.l + b.r) / 2.0, (b.t + b.b) / 2.0, 12.5, rgb);
                    }
                }
            }
        }
    }
    // A page longer than the screen says so at its side.
    let room = body.h() / u;
    if q.h > room + 1.0 {
        let (all, long) = (body.h() - 24.0 * u, room / q.h);
        let t = body.t + 12.0 * u + all * nav.scroll / q.h;
        gfx::fill_rrect(kit, Box2::new(body.r - 5.0 * u, t, body.r - 2.5 * u, t + all * long), 1.25 * u, c.ink, 0.35);
    }
}

/// A row's words and its quiet ones at the end; those give way, not the words.
#[allow(clippy::too_many_arguments)]
fn words(kit: &Kit, label: &str, note: &str, b: Box2, font: Font, small: Font, i: &Inks, a: f32) {
    let wide = gfx::measure(kit, label, font).0 + 1.0;
    gfx::text(kit, label, b, font, Align::Start, i.ink, a);
    let left = b.l + wide + small.size;
    if !note.is_empty() && b.r - left > small.size * 2.0 {
        gfx::text(kit, note, Box2::new(left, b.t, b.r, b.b), small, Align::End, i.quiet, a);
    }
}
