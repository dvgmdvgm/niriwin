//! The event loop: Win32 on one side, the seam on the other.
//!
//! Everything here is translation. Raw WinEvents and the two timers become
//! [`DomainEvent`]s, the model answers with [`PlacementIntent`]s, and applying one can
//! produce another event (a batch reports what it failed to place, a verification
//! reports a frame) - so intents are drained through a queue until the model is quiet.
//! No decision is taken in this file; if something here looks like a choice, it is a
//! translation of one the model already made.

use crate::shell::win::rect_of;
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{MonitorFromPoint, MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetWindowRect, EVENT_OBJECT_DESTROY, EVENT_OBJECT_LOCATIONCHANGE,
    EVENT_OBJECT_NAMECHANGE, EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND,
    EVENT_SYSTEM_MOVESIZESTART,
};

use crate::model::actions::Action;
use crate::model::attrs::Identity;
use crate::model::config::{Config, Output};
use crate::model::events::{
    Chord, DomainEvent, DragEndCause, MonitorDesc, MouseButton, OverlayEvent, OverlaySurface, PointerInput, PointerPhase, ShelfSpot,
};
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::{Diagnostic, DragLevel, PlacementBatch, PlacementIntent, Target};
use crate::model::layout::Layout;
use crate::model::predicate::takes_focus_back;
use crate::model::configurator;
use crate::model::keytip;
use crate::model::chord_sheet::{Machine as SheetMachine, Out as SheetOut};
use crate::model::settings;
use crate::shell::{
    bar, carry, chord_sheet, clipboard, config_io, config_ui, curtain, desktop, icon_font, keyboard, keytips, levels, lifecycle, log, monitors, motion, rustauncher,
    mouse, observe, overview_ui, picker, picture, place, seam, shelf_panel, tab_strip, tray, ui_thread, win, zorder,
};

/// How many refusals stay explainable. 512 observed windows on the capture machine, so
/// one full rescan's worth of first-time refusals always fits.
const REFUSAL_RING: usize = 1024;

/// Dropping this file into `.\data\` asks for a refusal dump on the next rescan; the
/// program deletes it again and opens the result.
///
/// The tray's "Dump refusals" writes it too, and that is the point of it staying a file:
/// the tray runs inside a window procedure that cannot reach the model, and the sentinel
/// keeps the seam intact instead of growing a second way in.
pub const DUMP_SENTINEL: &str = "dump-refusals";

/// A follow-up chain longer than this is a bug, not a desktop. The automaton converges
/// in a handful of steps (three strikes end any fight), so the cut-off is a tripwire
/// and never a throttle.
const MAX_FOLLOW_UPS: usize = 512;

pub fn run(mut log: log::Log, dir: PathBuf) {
    let mut pump = Pump {
        reader: win::Reader::new(),
        layout: Layout::new(REFUSAL_RING),
        identities: HashMap::new(),
        enumerated: HashSet::new(),
        windows: Vec::new(),
        foreground: None,
        topology: Vec::new(),
        desktop: desktop::Binding::bind(&mut log),
        log,
        dir,
        // Replaced a few lines below by what the file actually says. A default here
        // rather than an `Option` because "no config file" already means exactly this.
        config: Config::default(),
        session: configurator::Session::new(&Config::default()),
        strip: String::new(),
        keytips: KeyTips::default(),
        sheet: SheetMachine::new(),
        wallpaper_seen: None,
        palette_follows: false,
        bar_accent: false,
        config_stamp: None,
        curtains_up: HashSet::new(),
        held: place::HeldParks::default(),
        curtains_moving: HashSet::new(),
        deferred_checks: BTreeSet::new(),
        pending_hides: Vec::new(),
        strays: HashMap::new(),
        foreign: HashMap::new(),
        round: 0,
        calm: 0,
        touched: 0,
    };
    // Before the first observation: a strip read after adoption had already run would
    // be a second authority over it (ticket 35). A file here means the previous process
    // did not survive - a clean exit takes its own file with it.
    lifecycle::seed_strip(&mut pump.layout, &pump.dir, &mut pump.log);
    // The config, read once and applied before the hooks: they are handed *copies* of
    // what they answer with, so an override that arrived later would never reach them.
    // This is also `open-on-output`'s only say - see `shell::config_io` (ticket 33).
    // ...and **kept**: from ticket 41 the configurator edits this very value and hands it
    // back through the seam, so the program holds one config rather than reading one.
    pump.config = config_io::apply(&mut pump.layout, &pump.dir, &mut pump.log);
    pump.config_stamp = config_io::stamp(&pump.dir);
    // What the file said is what Cancel goes back to, and the window's first picture.
    pump.session = configurator::Session::new(&pump.config);
    pump.publish_snapshot();
    // The hook gets its own thread and its own copy of the table: its callback has a
    // ~300 ms budget and may not ask this thread anything (issue 02).
    keyboard::start(pump.layout.bindings().clone(), pump.dir.clone());
    // The mouse gets a second one, for the same reasons and with the same shape. Its
    // table is a pure function, so it carries nothing at all (ticket 28).
    mouse::start(pump.dir.clone());
    observe::run(|tick| {
        pump.on(tick);
        seam::refresh();
    });
}

struct Pump {
    reader: win::Reader,
    layout: Layout,
    /// Class, exe and title per window - the model has never seen them, and a log line
    /// naming only a handle is not an explanation.
    identities: HashMap<WindowId, String>,
    /// What the last `EnumWindows` returned. A window heard about through an event but
    /// never enumerated (a child) was never in here, so it can never be reported gone.
    enumerated: HashSet<WindowId>,
    /// **The open windows** as the last complete rescan read them (visible, not cloaked,
    /// one per identity) - the configurator's "catches N open windows". Kept here so a
    /// publish never enumerates.
    windows: Vec<Identity>,
    /// The windows the model has nothing to do with, as the last full read left them: how each looked at a
    /// glance, and what [`Pump::windows`] lists it as. Emptied when the rules may have changed.
    foreign: HashMap<WindowId, (win::Glance, Option<Identity>)>,
    /// Which of [`FULL_EVERY`] rescans this one is.
    round: u64,
    /// The rescan's ticks since something happened ([`rescan_due`]): an event of a window, or a hand on the
    /// keyboard or the mouse, whose last touch is beside it (`GetLastInputInfo`).
    calm: u32,
    touched: u32,
    /// The window that held the foreground as of the last foreground event we let
    /// through - what `hold-focus` hands it back to.
    foreground: Option<WindowId>,
    topology: Vec<MonitorDesc>,
    /// The native desktop we started on, and whether it is the one on screen.
    desktop: desktop::Binding,
    log: log::Log,
    dir: PathBuf,
    /// **What the program is configured with right now** (ticket 41). Read from the file
    /// once and never re-read - `04` killed hot reloading - but *edited* by the
    /// configurator, which is the only other author there is. Every edit goes from here
    /// to the model as one `Configured` event and to the shell through `config_io::spread`,
    /// so the value the program runs on is one value and not several agreeing copies.
    config: Config,
    /// **The configurator's model half** (`configurator-port/03`): the config as last saved
    /// and what is touched since. Kept for the life of the process, so closing the window
    /// loses nothing.
    session: configurator::Session,
    /// **The persistent strip as it last went to disk** (ticket 35), header excluded.
    /// The rescan tick formats the live model and writes only when the text differs, so
    /// a desktop nobody is touching costs one string comparison a second and no I/O.
    strip: String,
    /// **KeyTip mode** (`.scratch/keytips/spec.md`). The shell's, like close and minimize:
    /// it addresses Windows' foreground, and the layout never hears of it.
    keytips: KeyTips,
    /// **The chord sheet's machine** (`.scratch/hotkey-overlay/spec.md`) and the held set it
    /// was last told.
    sheet: SheetMachine,
    /// The wallpaper stamp the last rescan saw - overview's picture and, while
    /// `follow_wallpaper` is on, the palette were made from it. `None` before the first rescan.
    wallpaper_seen: Option<Option<(Vec<u16>, Option<std::time::SystemTime>)>>,
    /// Whether `follow_wallpaper` was on at the last rescan, so switching it on makes the
    /// palette at the next one even when the picture did not change.
    palette_follows: bool,
    /// Whether the bar's wallpaper accent was read for the picture last seen (ADR 0008).
    bar_accent: bool,
    /// When `niriwin.toml` was last written, as the last rescan saw it: a change is an edit
    /// on disk, read again live (ADR 0008).
    config_stamp: Option<std::time::SystemTime>,
    /// Monitors whose curtain was raised and not yet lowered.
    curtains_up: HashSet<MonitorId>,
    /// Placements held while a curtain is up, so a leaving window keeps painting its stand-in.
    held: place::HeldParks,
    /// Monitors whose curtain was raised and has not settled yet.
    curtains_moving: HashSet<MonitorId>,
    /// Held windows whose check waits for their curtain to stop moving.
    deferred_checks: BTreeSet<WindowId>,
    /// Windows asked *hidden* whose drag picture is not on screen yet, with when they were asked.
    pending_hides: Vec<(WindowId, std::time::Instant)>,
    /// Parked windows seen on a monitor, and whether the log has been told
    /// ([`Pump::trip_strays`]).
    strays: HashMap<WindowId, bool>,
}

/// A foreign window that looks the same is read in full once in this many rescans: what a glance does
/// not show - a title, a cloak, a place - and no event told of is repaired by then. Every other window
/// is read each time.
const FULL_EVERY: u64 = 8;

/// How many ticks of the rescan a desk has to be calm for before some are let go by, and which are not.
const CALM_AFTER: u32 = 5;
const CALM_EVERY: u32 = 3;

/// **Whether this second has its rescan.** It is there for an event that was lost; where none was heard and
/// no one touched anything for [`CALM_AFTER`] seconds, one second in [`CALM_EVERY`] will do. The first event
/// or touch has it every second again.
fn rescan_due(calm: u32) -> bool {
    calm <= CALM_AFTER || calm.is_multiple_of(CALM_EVERY)
}

/// Whether an event about a window may have more behind it: not the title of any, nor the place of one the
/// model has nothing to do with - a player's clock, a page that moves its parts.
fn stirs(event: u32, foreign: bool) -> bool {
    !(event == EVENT_OBJECT_NAMECHANGE || event == EVENT_OBJECT_LOCATIONCHANGE && foreign)
}

/// When a hand last touched the keyboard or the mouse, the system's own tick.
fn last_touch() -> u32 {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut i) };
    i.dwTime
}

/// Whether it is `id`'s turn: the windows take turns, so no rescan pays for all of them.
fn full_read_due(id: WindowId, round: u64) -> bool {
    (id.0 / 2).wrapping_add(round).is_multiple_of(FULL_EVERY)
}

/// How long a scan may take before the mode gives up on it (R7, Q11).
///
/// Measured 2026-10-07 (`tests/keytip_live.rs`): an Electron window with 133 targets 75-95 ms,
/// Firefox 38-74 ms, a Win32 file manager 100-130 ms, a minimized window at most 350 ms.
/// Every scan also lands in the log (`keytips scan ... took`), which is where a slower
/// program on another machine would show up.
const KEYTIP_DEADLINE_MS: u64 = 500;

/// How long "No controls" stays (Q14).
const KEYTIP_NOTICE_MS: u64 = 1000;

/// The pump's clock is `GetTickCount64`, which moves in ~15.6 ms steps: a doorbell rung
/// exactly on the moment can find the clock a step short of it, and nothing rings again.
const TICK_SLACK_MS: u64 = 32;

/// The mode and what the shell keeps beside it: the shown scan's targets by index, the
/// window the notice centres on, the running scan's deadline and the notice's end.
struct KeyTips {
    mode: keytip::Mode,
    targets: Vec<Rect>,
    window: Rect,
    deadline: Option<(u64, u64)>,
    notice_until: Option<u64>,
}

impl Default for KeyTips {
    fn default() -> Self {
        KeyTips {
            mode: keytip::Mode::new(Vec::new()),
            targets: Vec::new(),
            window: Rect::new(0.0, 0.0, 0.0, 0.0),
            deadline: None,
            notice_until: None,
        }
    }
}

impl Pump {
    /// A left press the panel's own window did not take is an outside press. The hook's
    /// press carries no position: the last move seen (the cursor at the drain's start)
    /// stands for it.
    fn shelf_outside(&mut self, input: PointerInput, at: &mut (f64, f64), now: u64) {
        if let PointerInput::Button { down: true, .. } = input {
            crate::shell::frame::outside_press(at.0 as i32, at.1 as i32);
        }
        match input {
            PointerInput::Moved { x, y } => *at = (x, y),
            // The bar's panel is a drawer: `frame::outside_press`, above, closes it on any press
            // outside it and off the bars (ADR 0008).
            PointerInput::Button { down: true, .. } if crate::shell::frame::widget_kind().is_some() => {
                if matches!(input, PointerInput::Button { button: MouseButton::Left, .. }) && shelf_panel::outside(at.0, at.1) {
                    self.dispatch(DomainEvent::Overlay {
                        event: OverlayEvent { surface: OverlaySurface::Shelf(ShelfSpot::Outside), phase: PointerPhase::Down, at: *at },
                        at_ms: now,
                    });
                }
            }
            PointerInput::Button { button: MouseButton::Left, down: true } if shelf_panel::outside(at.0, at.1) => {
                self.dispatch(DomainEvent::Overlay {
                    event: OverlayEvent {
                        surface: OverlaySurface::Shelf(ShelfSpot::Outside),
                        phase: PointerPhase::Down,
                        at: *at,
                    },
                    at_ms: now,
                });
            }
            _ => {}
        }
    }

    /// **Fullscreen in front**, per monitor: the foreground window's rectangle covers the
    /// whole monitor, taskbar included - a game, a video, an F11 browser. Our own windows
    /// (overview) never count, or the corner could not close the picture it opened; nor does
    /// the desktop, which covers the monitor too and holds the foreground on an empty workspace.
    fn fullscreen_monitors(&self) -> Vec<MonitorId> {
        let fg = unsafe { GetForegroundWindow() };
        let mut r = RECT::default();
        if fg.0.is_null()
            || keyboard::ours_foreground()
            || crate::shell::frame::desktop_or_ours(fg)
            || crate::shell::frame::tiled_whole(fg)
            || unsafe { GetWindowRect(fg, &mut r) }.is_err()
        {
            return Vec::new();
        }
        let r = rect_of(r);
        self.topology
            .iter()
            .filter(|m| {
                r.x <= m.bounds.x && r.y <= m.bounds.y && r.right() >= m.bounds.right() && r.bottom() >= m.bounds.bottom()
            })
            .map(|m| m.id)
            .collect()
    }

    fn on(&mut self, tick: observe::Tick) {
        let now = now_ms();
        // The tray menu runs inside a window procedure and cannot reach the model; a
        // restart it asked for is performed here, and never returns if it succeeded.
        tray::service(&mut self.log);

        let was_ours = self.desktop.ours();
        if !self.watch_desktop(now) {
            // Dormant. The model drops every event, so reading windows would be work for
            // nothing - and the bookkeeping this skips (`enumerated`, `topology`) is what
            // makes the waking rescan able to tell what changed while we were away.
            // Chords are still taken off the hook's queue, or they would all fire at once
            // on waking; the model hears them and answers nothing.
            if matches!(tick, observe::Tick::Wake) {
                for chord in keyboard::drain() {
                    self.dispatch(DomainEvent::Key { chord, at_ms: now });
                }
                // Drained for the same reason as the chords, and dropped by the same
                // gate: a pointer queue left to grow would replay a whole gesture the
                // moment the user came back.
                let mut at = cursor();
                for input in mouse::drain() {
                    // A button or the wheel used under a held modifier is that modifier put
                    // to use, exactly as a chord is: the chord sheet stays down (audit F-OVR-3).
                    if !matches!(input, PointerInput::Moved { .. }) {
                        let out = self.sheet.pressed();
                        self.sheet_out(out);
                    }
                    self.shelf_outside(input, &mut at, now);
                    self.dispatch(DomainEvent::Pointer { input, at_ms: now });
                }
                mouse::drain_cursor();
            }
            return;
        }
        if !was_ours {
            // Waking is a full rescan, never a replay: nothing was recorded while
            // dormant, because nothing happened that the program authored (issue 14).
            self.foreign.clear();
            self.rescan(now);
        }

        match tick {
            observe::Tick::Rescan => {
                let touched = last_touch();
                self.calm = if std::mem::replace(&mut self.touched, touched) == touched { self.calm + 1 } else { 0 };
                if !rescan_due(self.calm) && !lifecycle::resync_asked() {
                    return;
                }
                self.rescan(now);
                self.watch_wallpaper();
                self.watch_config(now);
                self.dump_if_asked();
                for line in crate::shell::bar::take_notes() {
                    self.log.line(&line);
                }
                // The clock used to be ticked from here once a second (ticket 28); it
                // moved to the curtain's own render thread with ticket `look/20`, which
                // now wakes for the minute boundary itself rather than piggybacking on
                // this rescan (`spec.md` §8, `crate::shell::curtain::until_next_minute`).
            }
            // The 400 ms episode check reaches the model as a plain tick.
            observe::Tick::Check => {
                // The hook may never see the button-up (a drop into an elevated window).
                if (self.layout.content_drag_open() || mouse::frame_open()) && mouse::missed_release() {
                    let input = PointerInput::Button { button: MouseButton::Left, down: false };
                    self.log.line(&format!("pointer {input:?} (missed by the hook)"));
                    self.dispatch(DomainEvent::Pointer { input, at_ms: now });
                }
                rustauncher::tell_look();
                self.dispatch(DomainEvent::Tick { at_ms: now })
            }
            // The carried column's row, one frame further along. Its own event, because
            // the 400 ms tick above also runs the episode checks and a relayout.
            observe::Tick::Pan => {
                overview_ui::glide_tick();
                self.dispatch(DomainEvent::PanTick { at_ms: now });
                // The same cadence carries overview's camera moves.
                for event in overview_ui::move_step(now) {
                    self.dispatch(event);
                }
                overview_ui::cadence();
            }
            // The keyboard hook swallowed something. It stamped nothing: the model's
            // clock has one source and it is this thread.
            observe::Tick::Wake => {
                // The configurator rang the same doorbell. It lives on its own UI thread,
                // which may no more reach the model than a hook's callback may - so its
                // intents wait in a queue like everything else that catches input.
                self.apply_intents(now);
                self.keytip_wake(now);
                self.sheet_wake(now);
                for chord in keyboard::drain() {
                    let out = self.sheet.pressed();
                    self.sheet_out(out);
                    self.log.line(&format!("chord   {chord:?}"));
                    if self.keytip_chord(chord, now) || self.frame_chord(chord) || self.levels_chord(chord) || self.request(chord) {
                        continue;
                    }
                    self.dispatch(DomainEvent::Key { chord, at_ms: now });
                }
                // The mouse hook took something, or passed a button-up through and
                // told us about it anyway. Same contract as the chords: the hook
                // stamped nothing, because the model's clock has one source.
                let mut at = cursor();
                for input in mouse::drain() {
                    // A button or the wheel used under a held modifier is that modifier put
                    // to use, exactly as a chord is: the chord sheet stays down (audit F-OVR-3).
                    if !matches!(input, PointerInput::Moved { .. }) {
                        let out = self.sheet.pressed();
                        self.sheet_out(out);
                    }
                    self.shelf_outside(input, &mut at, now);
                    // Cursor positions are not logged: they arrive ahead of every
                    // reported event and a resize gesture is hundreds of them.
                    // Nor the left-down the hook now reports on every click.
                    if !matches!(
                        input,
                        PointerInput::Moved { .. } | PointerInput::Button { button: MouseButton::Left, down: true }
                    ) {
                        self.log.line(&format!("pointer {input:?}"));
                    }
                    self.dispatch(DomainEvent::Pointer { input, at_ms: now });
                }
                // **The hot corner's positions**, each one, with the fullscreen fact read
                // once for the whole burst.
                let moves = mouse::drain_cursor();
                if !moves.is_empty() {
                    let fullscreen = self.fullscreen_monitors();
                    for at in moves {
                        self.dispatch(DomainEvent::Cursor { at, fullscreen: fullscreen.clone(), at_ms: now });
                    }
                }
                // **The three overlay surfaces that catch the mouse**, through the same
                // door as everything else (ticket 3). Their window procedures may no
                // more reach the model than a hook's callback may, so what they caught
                // waited in a queue; each turns it into overlay events and decides
                // nothing - not even whether a press that travelled is a drag.
                for surface in [overview_ui::pump(now), tab_strip::pump(now), bar::pump(now), crate::shell::frame::pump(now), shelf_panel::pump(now), carry::pump(now), clipboard::pump(now), rustauncher::pump(now)] {
                    for event in surface {
                        self.dispatch(event);
                    }
                }
                // The renderer's springs came to rest. The model turns that into the
                // one-shot frame-bounds verification that actually lowers the curtain.
                self.release_hides();
                for id in curtain::drain_flights() {
                    self.dispatch(DomainEvent::DragFlightSettled { id, at_ms: now });
                }
                for monitor in curtain::drain_settled() {
                    self.log.line(&format!("curtain settled on {monitor}; verifying"));
                    self.curtains_moving.remove(&monitor);
                    let mut answers = VecDeque::new();
                    self.verify_deferred(&mut answers);
                    for event in answers {
                        self.dispatch(event);
                    }
                    self.dispatch(DomainEvent::CurtainSettled {
                        monitor,
                        at_ms: now,
                    });
                }
            }
            observe::Tick::Event { event, hwnd } => {
                let id = win::window_id(hwnd);
                // Something of it changed: the next rescan reads it in full.
                self.foreign.remove(&id);
                if stirs(event, self.layout.is_foreign(id)) {
                    self.calm = 0;
                }
                // Where the pointer is as the window is born: `open-on-pointer-monitor` reads it.
                self.layout.note_pointer_monitor(pointer_monitor());
                match event {
                    // DESTROY is the only event that means "gone". HIDE and CLOAKED
                    // need no special case: re-running the predicates releases them.
                    EVENT_OBJECT_DESTROY => {
                        self.identities.remove(&id);
                        self.enumerated.remove(&id);
                        self.dispatch(DomainEvent::WindowVanished { id, at_ms: now });
                    }
                    EVENT_SYSTEM_MOVESIZESTART => {
                        mouse::set_frame_open(true);
                        self.dispatch(DomainEvent::DragStarted { id, at_ms: now })
                    }
                    EVENT_SYSTEM_MOVESIZEEND => {
                        mouse::set_frame_open(false);
                        self.dispatch(DomainEvent::DragEnded {
                            id,
                            cause: DragEndCause::MoveSizeEnd,
                            drop_point: cursor(),
                            at_ms: now,
                        })
                    }
                    EVENT_SYSTEM_MINIMIZESTART => self.dispatch(DomainEvent::MinimizedChanged {
                        id,
                        minimized: true,
                        at_ms: now,
                    }),
                    EVENT_SYSTEM_MINIMIZEEND => self.dispatch(DomainEvent::MinimizedChanged {
                        id,
                        minimized: false,
                        at_ms: now,
                    }),
                    // Reality authors who holds the foreground; the model authors what
                    // "the column to the left" is counted from.
                    EVENT_SYSTEM_FOREGROUND => {
                        crate::shell::automation::front_changed();
                        let seen = self.observed(hwnd, now);
                        // **A stale activation is not followed.** Minimizing the focused
                        // window makes Windows activate its z-order pick while the model
                        // hands focus to the neighbour; the pick's event arrives after the
                        // handoff already took the foreground, and following it would
                        // scroll the strip away and back.
                        if !place::is_foreground(hwnd) {
                            return;
                        }
                        // **`hold-focus`** - the foreground left a window a rule holds, and
                        // the person did not ask for it: hand it straight back before the
                        // model hears of the move, so neither the screen nor the strip's
                        // viewport follows the intruder. The newcomer was observed above
                        // all the same; it is adopted, just not looked at.
                        if let Some(held) = self.foreground.filter(|h| *h != id) {
                            if self.layout.holds_focus(held)
                                && takes_focus_back(
                                    place::standing(held),
                                    place::same_program(held, id),
                                    keyboard::since_switch(now),
                                )
                            {
                                let ok = place::focus(held);
                                self.log.line(&format!(
                                    "hold    {} kept from {} ok={ok}",
                                    self.name(held),
                                    self.name(id)
                                ));
                                if ok {
                                    return;
                                }
                            }
                        }
                        // **`stay-on-empty-workspace`** - the window that held the foreground
                        // stopped standing (closed, hidden, minimized) and Windows passed the
                        // foreground to its z-order pick. When that pick is parked on a hidden
                        // workspace and the closed window was the last one on screen, the
                        // desktop takes the foreground and the viewport stays, as in niri.
                        if let Some(closed) = self.foreground.filter(|h| *h != id) {
                            if !place::standing(closed) && self.layout.stays_on_emptied(closed, id) {
                                let ok = place::foreground_to_desktop();
                                self.log.line(&format!("stay    on emptied workspace, {} not followed ok={ok}", self.name(id)));
                                if ok {
                                    self.foreground = None;
                                    return;
                                }
                            }
                        }
                        self.foreground = Some(id);
                        // A foreground change ends KeyTip mode (Q6).
                        if self.keytips.mode.interrupt() {
                            self.keytip_out(keytip::Out::Ended, now);
                        }
                        // Read off the same observation one line above, which is what
                        // makes "re-evaluated on every event" true of it: the rules ran
                        // over this window's identity inside `observed`, and this only
                        // fetches the answer they left (ticket 22).
                        keyboard::set_foreground_inhibits(self.layout.inhibits_binds(id));
                        self.sheet_silence();
                        // Both fields come off the observation one line above - the
                        // read the model needs anyway - so the activation costs no
                        // Win32 call of its own (ticket 33). `None` means we went
                        // dormant between the two, and the model drops the event.
                        if let Some((monitor, has_owner, outranks_us, _)) = seen {
                            // **The third fact off the same read** (ticket 39): the
                            // foreground just moved, so whether the program can still
                            // hear the keyboard moved with it. It goes to the tray,
                            // which is the escalation floor, and to nobody in the model
                            // - deafness is measured and shown entirely by the shell.
                            tray::set_deaf(outranks_us, &mut self.log);
                            self.dispatch(DomainEvent::FocusObserved {
                                id,
                                monitor,
                                has_owner,
                                at_ms: now,
                            });
                        }
                    }
                    // Everything else - LOCATIONCHANGE above all - is one path: read
                    // the window afresh and let the predicates and the automaton read
                    // the same record. A move and a rescan sighting are the same thing.
                    _ => {
                        self.observed(hwnd, now);
                    }
                }
            }
        }
    }

    /// **The configurator's intents, applied to the running program** (ticket 41).
    ///
    /// Three destinations and not one, because the config has three kinds of reader and
    /// only one of them is behind the seam:
    ///
    /// * the **model**, as a single `Configured` event carrying the whole value - the same
    ///   value and the same `Layout::configure` the file gets, which is why a gap typed
    ///   here and a gap read from disk cannot mean two different things;
    /// * the **shell's own consumers**, through the one call `config_io::spread`, because
    ///   colours, springs and the bar's reservation are not decisions the model takes;
    /// * the **keyboard hook's private copy of the chord table**, which is the one thing
    ///   the seam structurally cannot carry: that thread was handed a clone precisely so
    ///   that its callback asks nobody anything, and a rebinding that stopped at the model
    ///   would move the row and not the key.
    ///
    /// What each intent means is the model's ([`configurator::Session::apply`]); this only
    /// carries out the [`configurator::Effect`] it returns, and answers the window with a
    /// fresh snapshot whatever happened (`configurator-port/03`).
    fn apply_intents(&mut self, now: u64) {
        let mut intents = config_ui::drain();
        // **"Press a key" answered** (`configurator-port/08`): the hook read the key raw and
        // rang this doorbell; it enters as an intent like anything the window said.
        if let Some(vk) = keyboard::captured_mask_vk() {
            self.log.line(&format!("config: captured mask-vk 0x{vk:02X}"));
            intents.insert(0, configurator::Intent::MaskCaptured(vk));
        }
        // **"Record" answered** (`configurator-port/09`), the same way: the chord the hook
        // swallowed for the Bindings panel.
        if let Some(chord) = keyboard::recorded() {
            self.log.line(&format!("config: recorded {}", crate::model::config::spell_chord(chord)));
            intents.insert(0, configurator::Intent::ChordRecorded(chord));
        }
        // **The crosshair answered** (`configurator-port/11`): its window procedure read the
        // window under the click and rang; the model decides what the click means.
        if let Some(found) = picker::outcome() {
            self.log.line(&format!("config: picked {found:?}"));
            intents.insert(0, configurator::Intent::Picked(found));
        }
        if intents.is_empty() {
            return;
        }
        let (mut changed, mut repaint) = (false, false);
        for intent in &intents {
            let effect = self.session.apply(&mut self.config, intent);
            changed |= effect.changed;
            repaint |= effect.repaint;
            // **Saving is a separate act from applying** (ticket 42): it stores what is
            // already live and changes nothing, so no `Configured` event follows it.
            if effect.save {
                config_io::save(&self.config, &self.dir, &mut self.log);
                // Our own write is not an edit on disk: without this the next rescan reads
                // it back and resets the session, dropping any edit made in between.
                self.config_stamp = config_io::stamp(&self.dir);
            }
            if let Some(act) = effect.act {
                self.act(act);
            }
            if let Some(on) = effect.autostart {
                self.act(configurator::Act::SetAutostart(on));
            }
        }
        // What the running program wears: the live config, under a preset tile being
        // hovered (story 30) - a palette recolours, a density re-lays the real windows, a
        // motion retunes the springs. A preview is never saved or counted; leaving the tile
        // is one more `shown`, the live config again.
        if changed || repaint {
            let shown = self.session.shown(&self.config);
            self.dispatch(DomainEvent::Configured {
                config: Box::new(shown.clone()),
                at_ms: now,
            });
            // After the model, never before: the table this hands over is the one the event
            // above just rebuilt.
            keyboard::set_bindings(self.layout.bindings().clone());
            config_io::spread(&shown);
            self.log
                .line(&format!("config: {} intent(s) applied live", intents.len()));
        }
        self.publish_snapshot();
    }

    /// **The one wallpaper watch**: once a rescan, one stat of the wallpaper file. A new
    /// picture is decoded off this thread - for overview always, and for the palette while
    /// `follow-wallpaper` is on (the same act as the "From wallpaper" button). The first
    /// rescan after start counts as a change, so overview's picture is ready before it opens.
    fn watch_wallpaper(&mut self) {
        let stamp = config_ui::wallpaper_stamp();
        let changed = self.wallpaper_seen.as_ref() != Some(&stamp);
        let follow = self.config.follow_wallpaper;
        let palette = follow && (changed || !self.palette_follows);
        self.palette_follows = follow;
        // The bar's `accent = "wallpaper"` (ADR 0008, decision 9): the same picture, the same
        // counting, read when the style starts asking and whenever the picture changes.
        let wants = crate::shell::bar::wants_wallpaper_accent();
        let accent = wants && (changed || !self.bar_accent);
        self.bar_accent = wants;
        if accent && !changed {
            std::thread::spawn(bar_accent_from_wallpaper);
        }
        if !changed && !palette {
            return;
        }
        let picture = stamp.as_ref().map(|s| s.1);
        self.wallpaper_seen = Some(stamp);
        if palette {
            self.log.line("config: palette from wallpaper (following)");
        }
        std::thread::spawn(move || {
            if changed {
                overview_ui::load_wallpaper(picture);
            }
            if palette {
                palette_from_wallpaper(configurator::Intent::FollowPalette);
            }
            if accent {
                bar_accent_from_wallpaper();
            }
        });
    }

    /// **An edit on disk, read again live** (ADR 0008): one stat a rescan, and "Reload
    /// config" from the actions panel. A file that is not TOML keeps the program on the last
    /// config that was, and the configurator says why; a good one replaces the live config
    /// and the configurator's saved state both, through the same three doors an edit uses.
    fn watch_config(&mut self, now: u64) {
        let stamp = config_io::stamp(&self.dir);
        let asked = config_io::reload_requested();
        if !asked && stamp == self.config_stamp {
            return;
        }
        self.config_stamp = stamp;
        match config_io::read_again(&self.dir, &mut self.log) {
            Ok(cfg) => {
                let changed = cfg != self.config;
                self.config = cfg;
                self.session = configurator::Session::new(&self.config);
                self.session.set_file_error(None);
                if changed || asked {
                    self.dispatch(DomainEvent::Configured { config: Box::new(self.config.clone()), at_ms: now });
                    keyboard::set_bindings(self.layout.bindings().clone());
                    config_io::spread(&self.config);
                    self.log.line("config: read again live");
                }
            }
            Err(e) => {
                self.log.line(&format!("config: {e}; the last working config stays in use"));
                self.session.set_file_error(Some(e));
            }
        }
        self.publish_snapshot();
    }

    /// **What only the shell can do for the configurator** (`configurator-port/07`, `/08`):
    /// the model chose the act; this performs it. Autostart, the log and the dump are the
    /// tray's own three items, reached from the window too.
    fn act(&mut self, act: configurator::Act) {
        match act {
            configurator::Act::PickColour(role) => {
                match settings::value_of(&self.config, role) {
                    Some(settings::Val::Rgb(c)) => config_ui::pick_colour(role, c),
                    // A bar colour that follows the palette or the wallpaper starts the picker on white.
                    Some(settings::Val::Own { shown, .. }) => {
                        let c = crate::model::config::parse_rgb(&shown).unwrap_or(0xFF_FF_FF);
                        config_ui::pick_colour(role, c);
                    }
                    _ => {}
                }
            }
            // Answered through the window's own queue, so the palette is one more intent
            // the next pass applies - counted, revertible, like a tile.
            // Decoded off this thread: a 4K picture would stall input for a beat.
            configurator::Act::ReadWallpaper => {
                self.log.line("config: palette from wallpaper");
                std::thread::spawn(|| palette_from_wallpaper(configurator::Intent::ApplyPalette));
            }
            configurator::Act::SetAutostart(on) => {
                let ok = tray::set_autostart(on);
                self.log.line(&format!("config: autostart {} ok={ok}", if on { "on" } else { "off" }));
            }
            configurator::Act::OpenLog => {
                let ok = tray::open_with_shell(&self.dir.join(log::FILE));
                self.log.line(&format!("config: open log ok={ok}"));
            }
            // The tray's sentinel, taken at once: the dump reads the model's refusal ring,
            // and this is the thread that owns it.
            configurator::Act::DumpRefusals => {
                let _ = std::fs::write(self.dir.join(DUMP_SENTINEL), "");
                self.dump_if_asked();
            }
            configurator::Act::CaptureMask => keyboard::capture_next_mask_vk(),
            configurator::Act::RecordChord => keyboard::record_next_chord(),
            configurator::Act::CopyRulesToml => {
                let ok = config_ui::copy_text(&crate::model::rule_editor::rules_toml(&self.config));
                self.log.line(&format!("config: rules copied as TOML ok={ok}"));
            }
            configurator::Act::Pick => {
                let ok = picker::start().is_some();
                self.log.line(&format!("config: crosshair up ok={ok}"));
            }
            configurator::Act::PickHere => picker::here(),
            configurator::Act::Disarm => {
                picker::end();
                keyboard::disarm();
            }
        }
    }

    /// The window's picture of the session, with the shell's facts filled in: the monitors
    /// connected right now, the Windows accent, the Startup shortcut, the icon font.
    fn publish_snapshot(&self) {
        let infos = monitors::enumerate();
        let output_sizes = infos
            .iter()
            .map(|m| {
                let scale = m.dpi.max(96) as f32 / 96.0;
                (((m.bounds.right - m.bounds.left) as f32 / scale).round() as u32, ((m.bounds.bottom - m.bounds.top) as f32 / scale).round() as u32)
            })
            .collect();
        let outputs = infos
            .into_iter()
            .map(|m| Output { name: m.device, id: m.id, primary: m.primary, key: m.key, label: m.label })
            .collect();
        config_ui::publish(configurator::Snapshot {
            outputs,
            output_sizes,
            windows: self.windows.clone(),
            system_accent: config_ui::system_accent(),
            autostart: tray::autostart_enabled(),
            icon_font: icon_font::family().to_string(),
            reduced_motion: motion::reduced(),
            ..self.session.snapshot(&self.config)
        });
    }

    /// Ask which native desktop is on screen and tell the model when the answer moved.
    /// Returns whether we are awake now.
    ///
    /// It is one `DWMWA_CLOAKED` read (about 1 us), which is why it can be afforded on
    /// every event and on every window of a rescan - and it has to be, because a rescan
    /// takes long enough for the user to leave in the middle of one.
    fn watch_desktop(&mut self, now: u64) -> bool {
        if let Some(ours) = self.desktop.poll(&mut self.log) {
            self.dispatch(DomainEvent::DesktopChanged { ours, at_ms: now });
            if !ours {
                // Over there we swallow nothing, so there is nothing for a rule to hand
                // back either, and a flag left standing would outlive the desktop it was
                // read on - it is only refreshed by work this thread is about to stop
                // doing.
                keyboard::set_foreground_inhibits(false);
            }
        }
        self.desktop.ours()
    }

    /// **The stray tripwire** (the ghost of 2026-12-10): a managed window the model parked
    /// that stands on a monitor anyway, on two rescans running and with no curtain up -
    /// under a curtain a held park stands on screen on purpose. One line per stray, with
    /// what decides who let it through: the automaton's state and whether the park is held.
    fn trip_strays(&mut self) {
        if !self.curtains_up.is_empty() {
            return;
        }
        let monitors: Vec<(Rect, bool)> = self.topology.iter().map(|m| (m.bounds, false)).collect();
        let mut seen = HashMap::new();
        for id in self.layout.managed_ids() {
            let Some((state, target)) = self.layout.expectation(id) else { continue };
            // A float's target is whatever the strip last asked of it: stale by design.
            if state == crate::model::automaton::WindowState::Floating {
                continue;
            }
            let Some(f) = win::frame_bounds(win::hwnd_of(id)) else { continue };
            let frame = rect_of(f);
            if !place::stray(&target, frame, &monitors) {
                continue;
            }
            let told = self.strays.get(&id).copied();
            if told == Some(false) {
                let held = self.held.holds(id);
                self.log.line(&format!(
                    "stray   {} on screen at {frame:?}; model expects {target:?}, state {state:?}, held={held}",
                    self.name(id)
                ));
            }
            seen.insert(id, told.is_some());
        }
        self.strays = seen;
    }

    /// The mandatory 1 s rescan: a full `EnumWindows` pass re-evaluating every window.
    /// It insures against lost events; it is not a substitute for them.
    fn rescan(&mut self, now: u64) {
        self.reader.begin_rescan();
        self.topology(now);

        // Taken before the pass so the pass can answer for it: the elevation relation
        // this needs is read for every window anyway, and asking for it a second time
        // afterwards would be a second read of a window we have just read.
        let foreground = unsafe { GetForegroundWindow() };
        let mut outranked = false;

        let mut live: HashSet<WindowId> = HashSet::with_capacity(768);
        let mut listed: Vec<Identity> = Vec::new();
        self.round += 1;
        self.layout.note_pointer_monitor(pointer_monitor());
        for hwnd in win::top_level_windows() {
            let id = win::window_id(hwnd);
            live.insert(id);
            // Hundreds of tooltips and hidden helpers, the same every second: a glance says so.
            let glance = self.reader.glance(hwnd);
            let still = self.foreign.get(&id).filter(|f| f.0 == glance && hwnd != foreground && !full_read_due(id, self.round));
            if let Some((_, open)) = still {
                if let Some(i) = open.as_ref().filter(|i| !listed.contains(i)) {
                    listed.push(i.clone());
                }
                continue;
            }
            let seen = self.observed(hwnd, now);
            match &seen {
                Some(s) if self.layout.is_foreign(id) => self.foreign.insert(id, (glance, s.3.clone())),
                _ => self.foreign.remove(&id),
            };
            if hwnd == foreground {
                outranked = seen.as_ref().is_some_and(|s| s.2);
            }
            if let Some(id) = seen.and_then(|s| s.3) {
                if !listed.contains(&id) {
                    listed.push(id);
                }
            }
            // Left in the middle of the pass. Everything after this point stays
            // unrecorded - `enumerated` above all, which is what lets the waking rescan
            // still tell which windows died while the program was asleep.
            if !self.desktop.ours() {
                return;
            }
        }
        let gone: Vec<WindowId> = self.enumerated.difference(&live).copied().collect();
        for id in gone {
            self.identities.remove(&id);
            self.foreign.remove(&id);
            self.dispatch(DomainEvent::WindowVanished { id, at_ms: now });
        }
        self.enumerated = live;
        if listed != self.windows {
            self.windows = listed;
            self.publish_snapshot();
        }

        // The rescan insures `inhibit-binds` - the half of "re-evaluated on every
        // rescan" that lives out here. A rule edited mid-session reaches the model as a
        // whole config, but the *hook* only learns of it when the foreground is read, and
        // without this line that would not happen until the user switched windows.
        let fg = win::window_id(foreground);
        keyboard::set_foreground_inhibits(self.layout.inhibits_binds(fg));
        self.sheet_silence();

        // **The return of hearing has no trigger and needs none** (CONTEXT.md,
        // *Deafness*): it is absorbed here, where the foreground is re-read once a
        // second anyway. This is also why the lock screen, a consent prompt and the
        // secure desktop stay silent without a rule saying so - none of them is a window
        // this pass enumerated, so `outranked` is simply false, and the surface that
        // would have spoken is not on screen for anyone to read either way.
        tray::set_deaf(outranked, &mut self.log);

        self.trip_strays();

        // The rescan is a tick too: an episode whose window went quiet must still be
        // checked, and the model has no clock of its own to notice.
        self.dispatch(DomainEvent::Tick { at_ms: now });

        // **The persistent strip, written once a second** (ticket 35), and after the
        // tick rather than before it: the tick is what closes the first-full-observation
        // gate and settles the layout this pass produced, and a file written a line
        // earlier would describe a strip that was about to change. Silent, and free when
        // nothing moved.
        lifecycle::persist_strip(&self.layout, &self.dir, &mut self.strip, &mut self.log);
    }

    /// Monitors, reported when they changed - **or when something asked for a reality
    /// resync** (ticket 36). Startup is the same event with nothing before it.
    ///
    /// Sleep and wake, an RDP session coming back and a user switch can leave the
    /// monitor list character for character identical while every window on the desktop
    /// has been moved by somebody else, so the notification is a trigger in its own
    /// right and not merely a hint to look at the monitors again.
    fn topology(&mut self, now: u64) {
        // **The bar's reservation lands before the work areas are read.** The order is
        // load-bearing: the top bar takes its strip through the shell's own
        // application-bar registration, so `rcWork` is smaller *because* we docked, and
        // numbers read before the docking would carry an unreserved work area into the
        // model's first `Topology` (ticket 28). Nothing else changes - the bar reaches
        // the model through the same channel the taskbar does.
        let mut infos = monitors::enumerate();
        bar::sync(&infos);
        if crate::shell::appbars::sync(&infos) {
            infos = monitors::enumerate();
        }
        // The hidden taskbar's own reservation, for every layout; the edges' are docked above.
        if crate::shell::taskbar::follow_work(&infos) {
            infos = monitors::enumerate();
        }
        crate::shell::frame::trace("topology: frame sync");
        crate::shell::frame::sync(&infos);
        crate::shell::frame::trace("topology: frame synced");
        let descs: Vec<MonitorDesc> = infos
            .iter()
            .map(|m| MonitorDesc {
                id: m.id,
                bounds: rect_of(m.bounds),
                work_area: rect_of(m.work_area),
                scale: m.dpi as f64 / 96.0,
                primary: m.primary,
                key: m.key.clone(),
            })
            .collect();
        let asked = lifecycle::take_resync_request();
        if descs == self.topology && asked.is_none() {
            return;
        }
        // **A monitor that left takes its overlays with it**, and this is the one place
        // that can tell "gone" from "quiet": the model publishes per monitor and the
        // renderer keys per monitor, but neither of them holds the two lists side by
        // side. A `MonitorId` is an `HMONITOR`, so a display switched off and back on
        // returns as a different one - without this the old curtain, seam and ring
        // outlive it, and the ring is the one of the three that was on screen.
        for gone in self
            .topology
            .iter()
            .filter(|old| !descs.iter().any(|m| m.id == old.id))
        {
            self.curtains_up.remove(&gone.id);
            curtain::close(gone.id);
        }
        self.topology.clone_from(&descs);
        mouse::set_screens(descs.iter().map(|m| m.bounds).collect());
        let desktop = descs
            .iter()
            .map(|m| m.bounds)
            .reduce(Rect::union)
            .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        // The work areas are named, not only counted: a scale change moves nothing but
        // them, and "the presets recomputed" is a claim about exactly these numbers.
        let areas: Vec<String> = descs
            .iter()
            .map(|m| {
                format!(
                    "{} key={} work={}x{}@{}%",
                    m.id,
                    m.key.as_deref().unwrap_or("-"),
                    m.work_area.w,
                    m.work_area.h,
                    (m.scale * 100.0).round()
                )
            })
            .collect();
        self.log.line(&format!(
            "resync ({}): {} monitor(s), desktop=({},{}) {}x{} [{}]",
            asked.unwrap_or("monitors changed"),
            descs.len(),
            desktop.x,
            desktop.y,
            desktop.w,
            desktop.h,
            areas.join(", ")
        ));
        // Re-park what must be parked: the model recomputes viewports, presets,
        // presence and parking in one pass, and migrates the workspaces of a monitor
        // that is gone. This is synchronous - the batch has landed when it returns.
        //
        // The device names first, from the same enumeration: the handles behind them
        // are what a wake re-issues, and a rule's `open-on-output` must follow its
        // name to the new one rather than to a monitor that is no longer on the desk.
        self.layout.set_outputs(
            &infos
                .iter()
                .map(|m| Output {
                    name: m.device.clone(),
                    id: m.id,
                    primary: m.primary,
                    key: m.key.clone(),
                    label: m.label.clone(),
                })
                .collect::<Vec<_>>(),
        );
        self.dispatch(DomainEvent::Topology {
            monitors: descs,
            desktop,
            at_ms: now,
        });
        // ...and then the stateless rescue scan for what must not: the **fourth**
        // caller of the one scan there is. Everything the model is parking on purpose
        // is skipped, or the two would fight each other over the same windows.
        let ours: HashSet<WindowId> = self.layout.managed_ids().into_iter().collect();
        lifecycle::rescue_scan_skipping(&mut self.log, &ours);
        // The settings window's monitor lists follow the desk while it is open.
        self.publish_snapshot();
    }

    /// One window, read afresh. Geometry is extended frame bounds, always.
    ///
    /// Returns the three facts the *next* event may need - which monitor the window is
    /// on, whether it has an owner, and whether it **outranks us** - or `None` when the
    /// report was dropped because the user left for another native desktop mid-read.
    /// Nothing here is computed for the sake of the return value: all three were already
    /// read, the third by the very predicate tier that refuses such a window (ticket 39).
    fn observed(&mut self, hwnd: HWND, now: u64) -> Option<(MonitorId, bool, bool, Option<Identity>)> {
        let attrs = self.reader.read(hwnd);
        let id = attrs.id;
        let frame = win::frame_bounds(hwnd)
            .map(rect_of)
            .unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0));
        // **Derived from the record, not read a second time** (ticket 20): the class,
        // the executable and the title travel on the attributes now, and this line is
        // what a person reads them as.
        self.identities
            .insert(id, format!("{id} {}", attrs.identity));
        // Between the read and the report, because that is the gap the shell can move
        // in: it cloaks every window of the desktop it is leaving in one go, and a
        // record read a moment before the switch must not be reported as a window that
        // lost its place. Our marker is cloaked in the same breath as the rest (measured
        // to the sample), so asking here costs one window at most.
        if !self.watch_desktop(now) {
            return None;
        }
        // The nearest monitor, which for a window we have not moved yet is the one it
        // lives on. A parked window would report the monitor it was parked behind
        // (issue 13) - which is why the model only reads this at adoption, and why an
        // activation carrying it is believed only for a window the model cannot place
        // itself. For one it can, the model knows better than this number.
        let monitor = monitor_of(hwnd);
        let has_owner = attrs.has_owner;
        // **Deafness is a relation, exactly as the refusal is** (`predicate.rs` tier 3):
        // what makes a window untouchable and the keyboard unreachable is not elevation
        // but the *asymmetry*. With UAC off this is false for every window, which is why
        // the signal cannot be reproduced on the development machine.
        let outranks_us = attrs.target_elevated && !attrs.self_elevated;
        // Open = what a person sees in the task switcher's world: on screen, uncloaked, not a shell surface.
        let open = attrs.is_open().then(|| attrs.identity.clone());
        // A window whose park is held stands where we left it on purpose - not news, and
        // as a frame off its target it was a strike (`place::HeldParks::holds`). The
        // model's own check lands the park before it reads the window.
        if self.held.holds(id) {
            return Some((monitor, has_owner, outranks_us, open));
        }
        self.dispatch(DomainEvent::WindowObserved {
            attrs,
            frame,
            minimized: win::is_minimized(hwnd),
            monitor,
            at_ms: now,
        });
        Some((monitor, has_owner, outranks_us, open))
    }

    /// Feed one event, apply what comes back, and keep going while applying produces
    /// more events. This is the whole loop.
    fn dispatch(&mut self, event: DomainEvent) {
        if matches!(event, DomainEvent::Configured { .. } | DomainEvent::Topology { .. }) {
            // Every window is judged again by what changed, at the next rescan.
            self.foreign.clear();
        }
        let mut queue = VecDeque::from([event]);
        let mut steps = 0usize;
        while let Some(e) = queue.pop_front() {
            steps += 1;
            if steps > MAX_FOLLOW_UPS {
                self.log
                    .line("pump: follow-up chain cut off - the model did not settle");
                return;
            }
            // The veil goes up before the batch moves a window and comes down after it.
            let intents = self.layout.handle(&e);
            seam::cover(&intents, &self.topology);
            for intent in crate::model::intents::picture_first(intents) {
                self.apply(intent, &mut queue);
            }
            seam::settle();
        }
        // `Esc` is reported while a drag or the shelf panel is up (the panel never has focus).
        keyboard::set_content_drag(self.layout.content_drag_open() || self.layout.shelf_panel_open());
        // A content drag keeps the frame cadence too: the live strip's edge scroll runs on it.
        overview_ui::carrying(self.layout.overview_carrying() || self.layout.content_drag_open());
    }

    /// Overview takes the foreground - **except under a carried load or a strip carry**. Nothing of ours
    /// moves the foreground during a content drag (the source's drag lives on it), and the
    /// hand-back when a landing closes overview read to the model as the source being
    /// activated: the strip went straight back to the window the load was dragged from. The OS move loop
    /// of a window carry (an open drag frame) is the same case: a foreground change may end it, and its
    /// end at the corner pixel would drop the window straight back. A column dragged by its tab strip is
    /// in hand in the session by now (`overview_carrying`). `Esc` and the chords reach the model through
    /// the keyboard hook whoever holds the foreground.
    fn overview_foreground(&mut self, monitor: MonitorId) {
        if !(self.layout.overview_carrying() || mouse::frame_open()) {
            overview_ui::take_foreground(monitor);
        }
    }

    /// The overview camera move of one monitor, in one of its two directions.
    fn overview_move(&mut self, monitor: MonitorId, camera: crate::model::overview::Camera, opening: bool) {
        keyboard::set_overview_open(self.layout.overview_open());
        self.sheet_silence();
        self.log.line(&format!("overview {} on {monitor}", if opening { "opening" } else { "closing" }));
        if opening {
            overview_ui::open_out(monitor, self.layout.overview_standing_pictures(), camera);
            self.overview_foreground(monitor);
        } else {
            overview_ui::give_back_foreground();
            overview_ui::close_in(monitor, camera);
        }
    }

    /// Write one batch, and report what it could not place.
    fn place(&mut self, b: &PlacementBatch, queue: &mut VecDeque<DomainEvent>) {
        let mut failed = place::apply_batch(b);
        // A write that failed because the window is already gone is a death, not a strike:
        // three strikes in one dispatch used to float a closing window out to the layer.
        failed.retain(|id| {
            let alive = unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(win::hwnd_of(*id))) }.as_bool();
            if !alive {
                self.log.line(&format!("gone    {} during batch {}", self.name(*id), b.generation));
                queue.push_back(DomainEvent::WindowVanished { id: *id, at_ms: now_ms() });
            }
            alive
        });
        if !failed.is_empty() {
            for id in &failed {
                self.log.line(&format!(
                    "FAILED  {} in batch {}",
                    self.name(*id),
                    b.generation
                ));
            }
            queue.push_back(DomainEvent::BatchOutcome {
                generation: b.generation,
                failed,
                at_ms: now_ms(),
            });
        }
    }

    /// The frame-bounds read the model asked for. A held placement lands before its check
    /// reads the window; the answer goes back through the same door every other frame does.
    fn verify(&mut self, id: WindowId, queue: &mut VecDeque<DomainEvent>) {
        self.deferred_checks.remove(&id);
        if let Some(b) = self.held.release(id) {
            self.place(&b, queue);
        }
        let at_ms = now_ms();
        let hwnd = win::hwnd_of(id);
        // A hung window cannot have moved, so its frame would only be read as resistance.
        if win::is_hung(hwnd) {
            queue.push_back(DomainEvent::WindowHung { id, at_ms });
            return;
        }
        match win::frame_bounds(hwnd) {
            Some(r) => queue.push_back(DomainEvent::WindowMoved {
                id,
                frame: rect_of(r),
                at_ms,
            }),
            None => queue.push_back(DomainEvent::WindowVanished { id, at_ms }),
        }
    }

    fn opacity(&mut self, id: WindowId, level: DragLevel) {
        let ok = place::drag_opacity(id, level);
        curtain::window_hidden(id, ok && level == DragLevel::Hidden);
        self.log.line(&format!("opacity {} {level:?} ok={ok}", self.name(id)));
    }

    /// The hides waiting for their picture: applied once it is on screen, or after 50 ms
    /// whatever is heard (no live overlay for the monitor, motion off, no picture at all).
    fn release_hides(&mut self) {
        let due: Vec<WindowId> = self
            .pending_hides
            .iter()
            .filter(|(id, at)| curtain::picture_shown(*id) || at.elapsed().as_millis() >= 50)
            .map(|(id, _)| *id)
            .collect();
        for id in due {
            self.pending_hides.retain(|(w, _)| *w != id);
            self.opacity(id, DragLevel::Hidden);
        }
    }

    /// Answer every check deferred behind a moving curtain - one has stopped moving.
    fn verify_deferred(&mut self, queue: &mut VecDeque<DomainEvent>) {
        for id in std::mem::take(&mut self.deferred_checks) {
            self.verify(id, queue);
        }
    }

    fn apply(&mut self, intent: PlacementIntent, queue: &mut VecDeque<DomainEvent>) {
        match intent {
            PlacementIntent::Batch(b) => {
                // A placement that would leave part of the window past the desktop's edge
                // waits under the curtain (`place::hold_for`).
                let monitors: Vec<(Rect, bool)> = self
                    .topology
                    .iter()
                    .map(|m| (m.bounds, self.curtains_up.contains(&m.id)))
                    .collect();
                // The columns that land now - one of them takes the foreground.
                let landing: Vec<Rect> = b
                    .entries()
                    .iter()
                    .filter_map(|e| match e.target {
                        Target::MoveAndSize(r) if place::on_desktop(&r, &monitors) => Some(r),
                        _ => None,
                    })
                    .collect();
                let (now, aside) = self.held.take_in(&b, |e| {
                    match (monitors.iter().any(|(_, up)| *up), win::frame_bounds(win::hwnd_of(e.id))) {
                        (true, Some(f)) => place::hold_for(&e.target, rect_of(f), &monitors, &landing),
                        _ => place::Hold::Now,
                    }
                });
                for e in b.entries() {
                    let held = match (now.entries().contains(e), aside.iter().any(|a| a.id == e.id)) {
                        (true, _) => "",
                        (false, false) => " held",
                        (false, true) => " held aside",
                    };
                    self.log
                        .line(&format!("place   {} {:?}{held}", self.name(e.id), e.target));
                }
                // Outside the model's expectation, and its windows' events are not
                // reported while they are held: a failed step aside is no strike.
                let _ = place::apply_batch(&PlacementBatch::new(b.generation, aside));
                self.place(&now, queue);
            }
            PlacementIntent::PlacementRestore { id, rect } => {
                let ok = place::restore(id, rect);
                self.log
                    .line(&format!("restore {} ok={ok} {rect:?}", self.name(id)));
            }
            // The model asked for a frame-bounds read. The answer goes back through
            // the same door every other frame does.
            PlacementIntent::VerifyFrame { id } => {
                // The 400 ms check of a held window waits for its curtain to settle: let go
                // mid-flight, the leaving picture went blank for the rest of the ride.
                if self.held.holds(id) && !self.curtains_moving.is_empty() {
                    self.deferred_checks.insert(id);
                } else {
                    self.verify(id, queue);
                }
            }
            // **Hidden only under its picture**: hidden at once, the window left a frame of bare
            // desktop before its thumbnail was composed (recording of 2026-12-04).
            PlacementIntent::DragOpacity { id, level: DragLevel::Hidden } if !curtain::picture_shown(id) => {
                if !self.pending_hides.iter().any(|(w, _)| *w == id) {
                    self.pending_hides.push((id, std::time::Instant::now()));
                }
            }
            PlacementIntent::DragOpacity { id, level } => {
                self.pending_hides.retain(|(w, _)| *w != id);
                self.opacity(id, level);
            }
            PlacementIntent::Adopt { id } => {
                self.log.line(&format!("adopt   {}", self.name(id)));
            }
            PlacementIntent::Opacity { id, percent } => {
                let ok = place::window_opacity(id, percent);
                self.log.line(&format!("opacity {} {percent}% ok={ok}", self.name(id)));
            }
            PlacementIntent::Release { id } => {
                place::forget_opacity(id);
                self.log.line(&format!("release {}", self.name(id)));
            }
            // **The one write of the always-on-top bit** (ticket 34), and the model emits
            // it only for the user's own gesture. It lands, unlike the shell's own two
            // requests to reality, but it is recorded nowhere either: the pin comes back
            // as the ordinary style bit on the next observation, exactly as the
            // application's own pin does.
            PlacementIntent::PinWindow { id, pinned } => {
                let ok = place::pin(id, pinned);
                self.log.line(&format!(
                    "pin     {} {} ok={ok}",
                    self.name(id),
                    if pinned { "on" } else { "off" }
                ));
            }
            // Every one of the eleven consumers ends here or in `config_io`, and both go
            // through `log::diagnostic_line`, so the "first word is the key" law has one
            // place to hold. All the shell adds is the identity string the model has
            // never seen. Escalation is a second audience, not a second line: whoever
            // grows a surface for `Diagnostic::escalates` reads the same value (ticket 39).
            PlacementIntent::Corners { id, shape } => {
                if let Some(line) = crate::shell::corners::apply(win::hwnd_of(id), shape) {
                    self.log.line(line);
                }
            }
            PlacementIntent::Diagnostic(d) => {
                let who = match &d {
                    Diagnostic::Refused { id, .. }
                    | Diagnostic::StruckOut { id, .. }
                    | Diagnostic::RuleApplied { id, .. } => self.name(*id),
                    _ => String::new(),
                };
                let line = log::diagnostic_line(&d, &who);
                self.log.line(&line);
                // **The first consumer of `escalates`** (ticket 39), and it reads the
                // predicate rather than widening it. The tray sorts the audience into
                // the two shapes it has surfaces for: dormancy *lasts* and becomes the
                // standing tip, everything else *happened* and gets the one balloon.
                if let Diagnostic::Dormant { ours } = d {
                    tray::set_dormant(!ours);
                }
                tray::announce(&d, &mut self.log);
            }
            PlacementIntent::ForegroundToDesktop => {
                let ok = place::foreground_to_desktop();
                self.log.line(&format!("desktop foreground ok={ok}"));
            }
            PlacementIntent::Focus { id } => {
                let ok = place::focus(id);
                self.log.line(&format!("focus   {} ok={ok}", self.name(id)));
                // **Refused: reality is told back.** The model set `focused` when it asked;
                // when Windows keeps the foreground elsewhere no foreground event comes, so
                // the ring would stand on a window the keyboard does not reach (audit
                // F-LIFE-5). The window that really holds it is reported, as its own
                // activation would have been.
                if !ok {
                    let fg = unsafe { GetForegroundWindow() };
                    if !fg.is_invalid() && fg != win::hwnd_of(id) {
                        if let Some((monitor, has_owner, _, _)) = self.observed(fg, now_ms()) {
                            self.foreground = Some(win::window_id(fg));
                            queue.push_back(DomainEvent::FocusObserved {
                                id: win::window_id(fg),
                                monitor,
                                has_owner,
                                at_ms: now_ms(),
                            });
                        }
                    }
                }
            }
            // The ordinary exit. It ends inside this handler for the same reason the
            // session-end handler does (ticket 26): returning to the message loop would
            // let the pending 1 s rescan re-park everything the cascade just brought
            // back, because `WM_QUIT` is the lowest-priority message there is.
            PlacementIntent::Exit => {
                self.log.line("exit requested by chord");
                tray::remove_icon();
                lifecycle::clean_exit("chord");
                std::process::exit(0);
            }
            // The curtain: a monitor state, applied by the renderer thread. The work
            // area is read here rather than carried through the seam because it is a
            // Win32 fact, not a decision.
            PlacementIntent::RaiseCurtain {
                monitor,
                participants,
                focused,
                motion,
            } => match self.curtain_rect(monitor) {
                // **"Off" is the shell's whole answer** (ticket 36), and the switch is
                // read here rather than at topology because it costs one `SystemParameters
                // Info` per episode and no hook at all. Neither window nor swap chain is
                // made, and the settle goes into this very queue in this very turn - so
                // the model does not branch, and the frame-bounds verification that hangs
                // off the lowering still runs exactly as it does behind a real curtain.
                _ if !motion::animates(motion) => {
                    self.log
                        .line(&format!("curtain off on {monitor}; settled in the same turn"));
                    queue.push_back(DomainEvent::CurtainSettled {
                        monitor,
                        at_ms: now_ms(),
                    });
                }
                Some(work) => {
                    self.log.line(&format!(
                        "curtain up on {monitor}; {} participant(s), {} moving",
                        participants.len(),
                        participants.iter().filter(|p| p.from != p.to).count()
                    ));
                    self.curtains_up.insert(monitor);
                    self.curtains_moving.insert(monitor);
                    curtain::raise(monitor, work, participants, focused, motion)
                }
                None => self.log.line("curtain: no work area for that monitor"),
            },
            PlacementIntent::LowerCurtain { monitor } => {
                self.curtains_up.remove(&monitor);
                self.curtains_moving.remove(&monitor);
                self.verify_deferred(queue);
                if self.curtains_up.is_empty() {
                    for b in self.held.release_all() {
                        self.place(&b, queue);
                    }
                }
                curtain::lower(monitor);
                // Read before the renderer has applied the release, so the pair lags one
                // cycle: what matters is that the difference stays the live participant
                // count instead of growing.
                let (reg, unreg, pushed, failed) = curtain::thumbnail_counters();
                self.log.line(&format!(
                    "curtain down; thumbs reg {reg} unreg {unreg} live {} frames {pushed} refused {failed}",
                    reg - unreg
                ));
                self.log.line(&curtain::beat_report());
            }
            // The overlay family, in two windows and one list. The ring and the seam ride
            // the curtain's family; the tab strip is its own popup, because it catches
            // the mouse and they must not. Neither is handed a filtered copy: the list is
            // the whole of what the monitor draws, and each tenant takes its own out of
            // it - which is also how a tenant absent from the list is a tenant hidden.
            PlacementIntent::Overlay { monitor, hints } => {
                tab_strip::show(monitor, &hints);
                curtain::hints(monitor, hints);
            }
            // The top bar's content, pushed. It is **not** of the overlay family above:
            // the hint list is put out while overview is up and the bar has to survive
            // overview, and the bar's window takes space from the desktop rather than
            // covering it. Not logged - it is republished on every workspace change, and
            // a log line per keystroke is not a log.
            PlacementIntent::Bar(snapshot) => bar::show(snapshot),
            PlacementIntent::ShelfPanel(view) => shelf_panel::show_view(view),
            // The press is still down on the panel's thread; the OLE drag shares its input
            // queue and takes the button over.
            PlacementIntent::CarryOut(items, from_history) => carry::start(&items, from_history, ui_thread::id()),
            PlacementIntent::PutOnClipboard(load) => {
                clipboard::put(std::slice::from_ref(&load));
            }
            // Onto the clipboard, then the user's own Ctrl+V into the window that has the
            // keyboard: the panel never took it.
            PlacementIntent::Paste(loads) => {
                if clipboard::put(&loads) {
                    keyboard::paste();
                }
            }
            PlacementIntent::ClipboardKept(paths) => picture::sweep(&paths),
            PlacementIntent::Lender { id, forget } => rustauncher::ask(id, forget),
            // The floating layer's place in the stack. The list never holds a foreign
            // topmost window: the model keeps those out, because the bit is not ours.
            PlacementIntent::FloatingLayer {
                monitor,
                floats,
                sunken,
            } => {
                let moved = zorder::apply(&floats, sunken);
                // Silent when the layer was already where it belongs: the model
                // re-asserts it on every tick, and a log line per tick is not a log.
                if moved > 0 {
                    self.log.line(&format!(
                        "floating layer on {monitor} {} ({} window(s), {moved} moved)",
                        if sunken { "sunken" } else { "raised" },
                        floats.len()
                    ));
                }
            }
            // Overview: the monitor's other state, and the one overlay that catches the
            // mouse. The picture is the model's own `overview_rows`, so nothing about
            // what it shows is decided here.
            PlacementIntent::Overview { monitor, up } => {
                // The hook's copy of "is a session open" - it may ask the model nothing,
                // and `Esc` is the one chord that is not in its table (ticket 38).
                keyboard::set_overview_open(self.layout.overview_open());
                self.sheet_silence();
                self.log.line(&format!(
                    "overview {} on {monitor}",
                    if up { "up" } else { "down" }
                ));
                match up {
                    true => {
                        overview_ui::raise(monitor, self.layout.overview_standing_pictures());
                        self.overview_foreground(monitor);
                    }
                    false => {
                        overview_ui::give_back_foreground();
                        // The renderer logs `overview down; thumbs …` once it has released the set.
                        overview_ui::lower(monitor);
                    }
                }
            }
            // The camera move, going in or coming out: the same move in two directions. Going in the
            // surface carries it and the model says when it is down; coming out it runs backwards,
            // from the strip as it stands to the session's camera.
            PlacementIntent::OverviewClose { monitor, camera } => self.overview_move(monitor, camera, false),
            PlacementIntent::OverviewOpen { monitor, camera } => self.overview_move(monitor, camera, true),
            PlacementIntent::OverviewCamera { monitor, camera, anchor, follow } => overview_ui::camera(monitor, camera, anchor, follow),
            PlacementIntent::OverviewThrow { monitor, throw } => overview_ui::throw(monitor, throw),
            PlacementIntent::OverviewLanding(view) => overview_ui::land(view),
            PlacementIntent::OverviewMotion(motion) => overview_ui::next_motion(motion),
            PlacementIntent::CornerFlash { monitor, bounds, corner, effects } => curtain::corner_flash(monitor, bounds, corner, effects),
        }
    }

    /// The curtain is sized to the **work area**, never to the monitor: the taskbar is
    /// outside it and therefore cannot blink during a scroll.
    fn curtain_rect(&self, monitor: MonitorId) -> Option<(i32, i32, i32, i32)> {
        let m = self.topology.iter().find(|m| m.id == monitor)?;
        Some((
            m.work_area.x as i32,
            m.work_area.y as i32,
            m.work_area.w as i32,
            m.work_area.h as i32,
        ))
    }

    /// **The two requests to reality, and the whole of them.** They address the window
    /// the person is looking at - Windows' foreground, read at the moment the chord
    /// arrives, and never the model's focus. The two disagree constantly and are
    /// entitled to: a full-screen game holds the foreground while the ring stands on a
    /// column on the other monitor, and the model answering from its own focus closed
    /// that column instead of the game. Managed, floating, excluded or never heard of -
    /// the foreground is the target.
    ///
    /// `true` means the chord is spent and never reaches the model. Nothing is told to
    /// the model either: the window leaves the layout when reality reports it gone and
    /// is minimized when reality reports it minimized, through the very door a click on
    /// the title bar comes through - so an application that puts up "save your work?"
    /// and stays leaves the desktop exactly as it was.
    ///
    /// Two windows are never struck: the shell's own desktop window, and any window of
    /// this process - neither is a thing the person meant to close.
    fn request(&mut self, chord: Chord) -> bool {
        let action = match self.layout.bindings().action(chord) {
            Some(a @ (Action::CloseWindow | Action::MinimizeWindow)) => a,
            _ => return false,
        };
        // Inside overview the foreground is overview's own window: the framed window is the
        // one the person means, and with nothing framed the chord is spent on nothing.
        let hwnd = match (self.layout.overview_open(), self.layout.overview_target()) {
            (true, Some(id)) => win::hwnd_of(id),
            (true, None) => return true,
            (false, _) => unsafe { GetForegroundWindow() },
        };
        if !win::is_a_stranger(hwnd) {
            return false;
        }
        let id = win::window_id(hwnd);
        let line = match action {
            Action::CloseWindow => format!("close   {} ok={}", self.name(id), place::close(id)),
            _ => format!("minimize {} ok={}", self.name(id), place::minimize(id)),
        };
        self.log.line(&line);
        true
    }

    /// **The Frame shell's share of a chord** (ADR 0009): its four drawer verbs are answered
    /// here, by the shell, and never reach the model.
    fn frame_chord(&mut self, chord: Chord) -> bool {
        use crate::model::drawers::Kind;
        let kind = match self.layout.bindings().action(chord) {
            Some(Action::ToggleLauncher) => Kind::Launcher,
            Some(Action::ToggleDashboard) => Kind::Dashboard,
            Some(Action::ToggleSession) => Kind::Session,
            Some(Action::ToggleUtilities) => Kind::Utilities,
            Some(a @ (Action::ToggleNightLight | Action::MediaPlayPause | Action::MediaNext | Action::MediaPrevious)) => {
                crate::shell::frame::system_verb(a);
                return true;
            }
            _ => return false,
        };
        crate::shell::frame::toggle(kind);
        true
    }

    /// **The system levels' share of a chord**: volume, mute and brightness are the shell's, and
    /// never reach the model.
    fn levels_chord(&mut self, chord: Chord) -> bool {
        match self.layout.bindings().action(chord) {
            Some(a) => levels::run(a, self.config.frame.step),
            None => false,
        }
    }

    /// **KeyTip mode's share of a chord.** `true` means it is spent: a key the mode kept,
    /// or `keytip-click` itself. A key the mode did not keep ends it and goes on to be
    /// whatever it was going to be.
    fn keytip_chord(&mut self, chord: Chord, now: u64) -> bool {
        if self.keytips.mode.active() {
            let k = self.keytips.mode.key(chord);
            self.keytip_out(k.out, now);
            if k.consumed {
                return true;
            }
        }
        if self.layout.bindings().action(chord) != Some(Action::KeytipClick) {
            return false;
        }
        self.keytip_start(now);
        true
    }

    /// **The chord** (R6): the live foreground, refused when it is ours, a shell surface or
    /// out of our reach (elevated while we are not - `SendInput` could not click it), and
    /// otherwise scanned off this thread under a deadline.
    fn keytip_start(&mut self, now: u64) {
        let fg = unsafe { GetForegroundWindow() };
        let a = self.reader.read(fg);
        let shell = matches!(
            a.identity.class.as_deref(),
            Some("Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW")
        );
        if !win::is_a_stranger(fg) || a.is_shell_window || shell || (a.target_elevated && !a.self_elevated) {
            self.log.line(&format!("keytips refused on {}", self.name(win::window_id(fg))));
            return;
        }
        let alphabet = keytip::alphabet(&self.config.keytip_alphabet)
            .or_else(|| keytip::alphabet(keytip::DEFAULT_ALPHABET))
            .unwrap_or_default();
        self.keytips.mode.set_alphabet(alphabet);
        let id = self.keytips.mode.start();
        // An end left over from a mode that already ended must not end this one.
        keyboard::keytips_ended();
        let roots = keytips::roots(fg);
        self.keytips.window = roots[0].1;
        self.keytips.deadline = Some((id, now + KEYTIP_DEADLINE_MS));
        self.log.line(&format!("keytips scan {id} on {} roots={}", self.name(win::window_id(fg)), roots.len()));
        keytips::scan(id, roots);
        keytips::ring_in(KEYTIP_DEADLINE_MS + TICK_SLACK_MS);
        keyboard::set_keytips(self.keytips.mode.gate_keys());
    }

    /// **Everything that reaches the mode by the doorbell**: finished scans, the deadline,
    /// the notice's second, and the hooks' word that it ends (a mouse button, a key not its
    /// own). Run before the chords are drained, so a chord of ours that ended the mode
    /// then runs with the mode already down.
    fn keytip_wake(&mut self, now: u64) {
        for scan in keytips::drain() {
            let out = self.keytips.mode.scanned(scan.id, &scan.targets);
            self.log.line(&format!(
                "keytips scan {} took {} ms, {} target(s){}",
                scan.id,
                scan.ms,
                scan.targets.len(),
                if out == keytip::Out::Nothing { ", dropped (late)" } else { "" }
            ));
            if out != keytip::Out::Nothing {
                self.keytips.targets = scan.targets;
                self.keytips.deadline = None;
                self.keytip_out(out, now);
            }
        }
        if let Some((id, at)) = self.keytips.deadline {
            if now >= at {
                self.keytips.deadline = None;
                if self.keytips.mode.expire(id) {
                    self.log.line(&format!("keytips scan {id} timed out"));
                    self.keytip_out(keytip::Out::Empty, now);
                }
            }
        }
        if self.keytips.notice_until.is_some_and(|until| now >= until) {
            self.keytips.notice_until = None;
            keytips::hide();
        }
        if keyboard::keytips_ended() && self.keytips.mode.interrupt() {
            self.keytip_out(keytip::Out::Ended, now);
        }
    }

    /// The hook's held set and the clock, into the chord sheet's machine.
    fn sheet_wake(&mut self, now: u64) {
        self.sheet_silence();
        // Switched off: nothing is ever held as far as the machine knows, so it idles (and
        // hides a sheet that was up when the switch went off).
        let held = if self.config.chord_sheet { keyboard::held() } else { 0 };
        // The held set and any key press go in before the clock: a release or a press that
        // landed near the deadline must beat it, or the sheet flashes and a mask stays owed.
        let out = self.sheet.held(self.layout.bindings(), held, now);
        if let Some(at) = self.sheet.deadline() {
            keytips::ring_in(at.saturating_sub(now) + TICK_SLACK_MS);
        }
        self.sheet_out(out);
        if keyboard::take_key_pressed() {
            let out = self.sheet.pressed();
            self.sheet_out(out);
        }
        let out = self.sheet.tick(self.layout.bindings(), now);
        self.sheet_out(out);
    }

    /// The silencing facts into the machine. A silence is not a press: a sheet it hides
    /// still owes its release mask.
    fn sheet_silence(&mut self) {
        let out = self.sheet.silenced(keyboard::silence());
        self.sheet_out(out);
    }

    /// Carry out one machine step, then mirror its mask answer to the hook (the one place).
    fn sheet_out(&mut self, out: SheetOut) {
        keyboard::set_sheet_shown(self.sheet.shown());
        match out {
            SheetOut::Nothing => {}
            SheetOut::Show(s) => {
                match self.layout.action_monitor_bounds() {
                    Some(mon) => chord_sheet::show(&s, mon, &self.config.desk_palette()),
                    None => chord_sheet::hide(),
                }
            }
            SheetOut::Hide => chord_sheet::hide(),
        }
    }

    /// Carry out one step of the mode, and keep the hook's copy of its keys in step.
    fn keytip_out(&mut self, out: keytip::Out, now: u64) {
        match out {
            keytip::Out::Nothing => {}
            keytip::Out::Redraw => {
                let prefix = self.keytips.mode.prefix();
                let badges = self
                    .keytips
                    .targets
                    .iter()
                    .zip(self.keytips.mode.labels())
                    .filter(|(_, l)| l.starts_with(prefix))
                    .map(|(r, l)| keytips::Badge { at: *r, text: l.clone(), typed: prefix.len(), centred: false })
                    .collect();
                self.keytips.notice_until = None;
                keytips::show(badges, &self.config.desk_palette());
            }
            keytip::Out::Click { target, right } => {
                keytips::hide();
                if let Some(r) = self.keytips.targets.get(target) {
                    self.log.line(&format!("keytips click {target} right={right} at {r:?}"));
                    keytips::click(*r, right);
                }
            }
            keytip::Out::Empty => {
                keytips::notice(self.keytips.window, &self.config.desk_palette());
                self.keytips.notice_until = Some(now + KEYTIP_NOTICE_MS);
                keytips::ring_in(KEYTIP_NOTICE_MS + TICK_SLACK_MS);
            }
            keytip::Out::Ended => keytips::hide(),
        }
        keyboard::set_keytips(self.keytips.mode.gate_keys());
    }

    fn name(&self, id: WindowId) -> String {
        match self.identities.get(&id) {
            Some(s) => s.clone(),
            None => format!("{id}"),
        }
    }

    fn dump_if_asked(&mut self) {
        let sentinel = self.dir.join(DUMP_SENTINEL);
        if !sentinel.exists() {
            return;
        }
        let _ = std::fs::remove_file(&sentinel);
        match self.log.dump_refusals(
            self.layout.refusals(),
            &format!("{}{}", crate::shell::gpu::rest_census(), crate::shell::widgets::preset::paint_census()),
        ) {
            // Opened, not merely written: the tray item that asked promises a file the
            // user can read without going looking for it (issue 10).
            Some(p) => {
                let ok = tray::open_with_shell(&p);
                self.log
                    .line(&format!("refusals dumped to {} opened={ok}", p.display()));
            }
            None => self.log.line("refusals dump failed"),
        }
    }
}

fn now_ms() -> u64 {
    unsafe { GetTickCount64() }
}

fn monitor_of(hwnd: HWND) -> MonitorId {
    MonitorId(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as usize as u64)
}

fn pointer_monitor() -> MonitorId {
    let (x, y) = cursor();
    let p = POINT { x: x as i32, y: y as i32 };
    MonitorId(unsafe { MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST) }.0 as usize as u64)
}

/// Where the pointer let go. The cursor is clipped to the desktop by the OS, so a drop
/// "off screen" is not a case that exists (issue 18).
fn cursor() -> (f64, f64) {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_err() {
        return (0.0, 0.0);
    }
    (p.x as f64, p.y as f64)
}

/// The accent of the palette the desktop picture makes, for the bar alone - any thread.
fn bar_accent_from_wallpaper() {
    let palette = settings::palette_from_pixels(&config_ui::wallpaper_pixels());
    crate::shell::bar::set_wallpaper_accent(Some(palette.accent));
}

/// The palette the desktop picture makes, posted to the configurator's queue - any thread.
fn palette_from_wallpaper(say: fn(crate::model::config::Palette) -> configurator::Intent) {
    let palette = settings::palette_from_pixels(&config_ui::wallpaper_pixels());
    config_ui::post(say(palette));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_calm_desk_is_scanned_one_second_in_three_and_a_touched_one_every_second() {
        assert!((0..=CALM_AFTER).all(rescan_due), "calm is not believed at once");
        let hour = (CALM_AFTER + 1..3600).filter(|c| rescan_due(*c)).count();
        assert_eq!(hour, 1198);
        assert!((6..3600).all(|c| (c..c + CALM_EVERY).any(rescan_due)), "never more than three seconds blind");
    }

    #[test]
    fn a_title_and_a_strangers_place_stir_nothing() {
        assert!(!stirs(EVENT_OBJECT_NAMECHANGE, false) && !stirs(EVENT_OBJECT_LOCATIONCHANGE, true));
        assert!(stirs(EVENT_OBJECT_LOCATIONCHANGE, false) && stirs(EVENT_SYSTEM_FOREGROUND, true));
    }

    #[test]
    fn every_window_has_its_turn_and_no_rescan_has_them_all() {
        let ids: Vec<WindowId> = (0..800).map(|i| WindowId(0x1_0000 + 2 * i)).collect();
        for id in &ids {
            assert_eq!((0..FULL_EVERY).filter(|r| full_read_due(*id, *r)).count(), 1);
        }
        for round in 0..FULL_EVERY {
            assert_eq!(ids.iter().filter(|i| full_read_due(**i, round)).count(), 100);
        }
    }
}
