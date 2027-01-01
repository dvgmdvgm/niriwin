//! The inbound half of the seam: **domain events**.
//!
//! There is exactly one seam, and this is the side of it the shell speaks. The model
//! is pure, synchronous and single-threaded: time arrives only as a payload here,
//! window handles are opaque ids, and nothing below `src/model/` ever reads a clock
//! or a `HWND`.
//!
//! Later tickets extend these enums; adding a variant is the whole cost.

use crate::model::attrs::WindowAttrs;
use crate::model::config::Config;
use crate::model::geom::Rect;
use crate::model::ids::{MonitorId, WindowId};

/// What the shell learned about one monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct MonitorDesc {
    pub id: MonitorId,
    /// The monitor's EDID key (CONTEXT.md **Monitor key**), when one could be read.
    pub key: Option<String>,
    /// Full monitor bounds in virtual-desktop logical coordinates.
    pub bounds: Rect,
    /// Taskbar-free usable extent. Every width fraction is taken of this.
    pub work_area: Rect,
    /// Device pixels per logical pixel: 1.0 at 100 %, 1.5 at 150 %. The rectangles
    /// above arrive from Win32 already in this monitor's device pixels; the **config
    /// file's distances do not**, and this is what turns them, in the layout's
    /// `device` - the model's one conversion site.
    pub scale: f64,
    pub primary: bool,
}

/// A full chord, exactly as the low-level keyboard hook saw it. There is deliberately
/// no modifier concept in the config: every binding is one flat chord, and matching is
/// equality on the whole of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub vk: u32,
    /// Which of Win / Ctrl / Alt / Shift were held. The bits are named in
    /// [`crate::model::input`]: the default table has to be able to spell "Win", and a
    /// packing only the shell understood could not be written down in the model.
    pub modifiers: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// What the low-level mouse hook swallowed while the `Mod` role was held. Mod
/// released means the event was never ours and never reaches the model.
///
/// **This is the hook's vocabulary and nothing else.** A pointer message caught by a
/// window *of ours* - the bar, the tab strip, overview - is not this: no modifier is
/// held for it, no hook saw it, and it names the surface it landed on. That is
/// [`OverlayEvent`], the sibling below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerInput {
    /// A notched wheel sends 120, a precision touchpad sends 1: the magnitude is the
    /// only thing that distinguishes continuous from discrete scrolling, so both
    /// numbers travel unrounded. `shift` is Shift held with the wheel: on the vertical
    /// axis it carries the focused column along instead of only switching.
    Wheel { horizontal: bool, delta: i32, shift: bool },
    /// The vertical wheel with `Ctrl` held - which is also how Windows delivers a
    /// precision touchpad's pinch. Overview's canvas zoom: positive is in.
    Zoom { delta: i32 },
    Button { button: MouseButton, down: bool },
    Moved { x: f64, y: f64 },
    /// `Mod` came up. Reported by the keyboard hook, which is the one that sees it; ends
    /// the wheel gesture's hold on its monitor.
    ModUp,
}

/// Which spot on the top bar was clicked. **The one surface that names instead of
/// pointing**: the model publishes the bar's *content* and not its rectangles
/// ([`crate::model::intents::PlacementIntent::Bar`]), so the bar is the only pointing
/// surface whose pixels the model could not resolve if it were handed them.
///
/// The other two are handed a position, because the model published the very
/// rectangles they were drawn from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarSpot {
    /// A pill's label, a column's icon or a float's icon. `window` is `None` for the
    /// label - the workspace itself, whatever it was last looking at.
    Land {
        workspace: usize,
        window: Option<WindowId>,
    },
    /// A Tasks widget's task: land on this window wherever it stands, restoring it if minimized.
    Window(WindowId),
    /// A Tasks widget's menu: move this window to workspace `workspace` of the surface's monitor.
    MoveWindow { window: WindowId, workspace: usize },
    /// The floating-layer indicator.
    Layer,
    /// The shelf's count: a click opens or closes the list.
    Shelf,
    /// **A widget's input bound to an action** (ADR 0008): the bar names the verb, and the
    /// model answers it through the door a chord uses.
    Act(crate::model::actions::Action),
}

/// What a press on the shelf panel took hold of, named like [`BarSpot`]: the panel is
/// published as content and the shell resolves its own pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfSpot {
    /// An item's card, by the item's id.
    Card(u64),
    /// The × on an item's card.
    Remove(u64),
    /// The + on an item's card: insert that item into the active window.
    Paste(u64),
    /// The action bar's *Insert*: insert the selected items into the active window.
    PasteSelected,
    /// A press that is neither on the panel nor on the bar's shelf count (the shell
    /// resolves the pixels; the mouse hook is where it heard the press).
    Outside,
}

/// Which zone of the bar a carried load is over (**content drag**, ADR 0006). Named like
/// [`BarSpot`], and for the same reason: the bar publishes content, not rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneSpot {
    Shelf,
}

/// One thing a load carried, as a value: the model never sees an OLE object (*Shelf*).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadItem {
    /// Paths, kept as paths and never copied, and their total size in bytes as the shell
    /// read it when the load was taken (0 = unknown), and whether any of them is a folder.
    Files(Vec<std::path::PathBuf>, u64, bool),
    Text(String),
    Link(String),
}

/// An item on the shelf: a kept load with its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfItem {
    pub id: u64,
    pub load: LoadItem,
}

/// How a carry-out ended, read off the drag's result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CarryEnd {
    Moved,
    Copied,
    Nothing,
}

impl CarryEnd {
    /// `done` is `DoDragDrop`'s effect (DROPEFFECT bits: 1 copy, 2 move); `performed` is what
    /// the target wrote into our data object. An optimized move (Explorer, same volume)
    /// returns NONE as `done` and tells the truth only there, so `performed` wins.
    pub fn of(dropped: bool, done: u32, performed: Option<u32>) -> Self {
        match (dropped, performed.unwrap_or(done)) {
            (true, 2) => CarryEnd::Moved,
            (true, 1) => CarryEnd::Copied,
            _ => CarryEnd::Nothing,
        }
    }
}

/// What the bar's OLE drop target heard about a carried load. The bar answers
/// `DROPEFFECT_NONE` everywhere but on the *Shelf* zone with a shelvable load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentDragEvent {
    /// The load entered this monitor's bar. `shelvable`: it carries files, text or a link.
    Enter { monitor: MonitorId, shelvable: bool },
    /// The load moved over the bar; `spot` is the zone under it, if any.
    Over {
        monitor: MonitorId,
        spot: Option<ZoneSpot>,
    },
    /// The load left the bar. The drag is not over: the hooks end it.
    Leave { monitor: MonitorId },
    /// The load entered overview's window, which only witnesses it: the drag is *known*.
    Witness { monitor: MonitorId },
    /// The load was released over the *Shelf* zone, with what it carried.
    Drop { monitor: MonitorId, items: Vec<LoadItem> },
}

/// Which of the program's **own** windows caught the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlaySurface {
    Bar { monitor: MonitorId, spot: BarSpot },
    TabStrip,
    Overview,
    /// The shelf panel.
    Shelf(ShelfSpot),
}

/// Down, moved, up. The whole of a gesture, and the shell's whole part in one: telling
/// a click from a drag is a **decision**, so it happens on the far side of the seam
/// (`docs/decisions/0001-overlay-gestures-cross-the-seam.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Moved,
    Up,
}

/// One pointer message on one of our own overlay surfaces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayEvent {
    pub surface: OverlaySurface,
    pub phase: PointerPhase,
    /// Screen coordinates, in the same space the model published the surface's
    /// rectangles in. Carried for the bar too, where it is unread: a bar click is
    /// resolved by name.
    pub at: (f64, f64),
}

/// Why a drag frame closed. The frame is a **latch**, not a pair of events: a frame
/// that never closed would freeze a window's geometry forever.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragEndCause {
    MoveSizeEnd,
    /// Mouse button up from the low-level hook.
    ButtonUp,
    /// `MOVESIZEEND` provably never arrives on window death.
    WindowGone,
    /// 10 s. The only closing condition left while the program is deaf.
    Timeout,
}

/// Everything the shell can tell the model. Every variant carries `at_ms`: the model
/// has no other source of time.
#[derive(Clone, Debug, PartialEq)]
pub enum DomainEvent {
    /// A window was seen - by event or by the 1 s rescan. The predicates re-run over
    /// this record in full every time; a "no" is never cached.
    WindowObserved {
        attrs: WindowAttrs,
        /// Extended frame bounds, in the monitor's device pixels - Win32's own units.
        /// Plain window rects lie by 7 px on three sides and are never read.
        frame: Rect,
        minimized: bool,
        /// The monitor the window is currently on, as the shell resolved it.
        monitor: MonitorId,
        at_ms: u64,
    },
    /// `EVENT_OBJECT_DESTROY`, or absence from a rescan.
    WindowVanished { id: WindowId, at_ms: u64 },
    /// A move or resize was observed. Whether it was ours or foreign is the model's
    /// decision, made against its own expectation map - the shell does not guess.
    WindowMoved {
        id: WindowId,
        frame: Rect,
        at_ms: u64,
    },
    /// The window's thread is not answering (Windows' own verdict, `IsHungAppWindow`):
    /// the shell's answer to a frame-bounds read in place of the frame. A hung window
    /// cannot move, so where it stands says nothing about whether it resists.
    WindowHung { id: WindowId, at_ms: u64 },
    /// Reality's authorship: the model never minimizes and never restores on its own.
    MinimizedChanged {
        id: WindowId,
        minimized: bool,
        at_ms: u64,
    },
    /// The user took the window by its title bar. Inside the frame the model forces
    /// no geometry.
    DragStarted { id: WindowId, at_ms: u64 },
    DragEnded {
        id: WindowId,
        cause: DragEndCause,
        /// Where the pointer let go, in virtual-desktop logical coordinates.
        drop_point: (f64, f64),
        at_ms: u64,
    },
    /// A chord the keyboard hook swallowed.
    Key { chord: Chord, at_ms: u64 },
    /// The foreground window changed by some other means than us - a click, `Alt+Tab`,
    /// an application raising itself. Focus is the model's, but reality authors who has
    /// the foreground, and the next "focus the column to the left" has to start from
    /// the column the user is actually looking at.
    ///
    /// Both extra fields are read off the observation that **already** immediately
    /// precedes this event in the shell, so carrying them costs no Win32 call: the
    /// model cannot derive either, because it does not remember foreign windows.
    FocusObserved {
        id: WindowId,
        /// Where the activated window is. This is what moves the **active monitor** -
        /// the monitor a keyboard verb naming no column is addressed to.
        monitor: MonitorId,
        /// `GetWindow(hwnd, GW_OWNER) != NULL`, as [`WindowAttrs::has_owner`] reports
        /// it. A dialog is not where the user is working, so it moves nothing.
        has_owner: bool,
        at_ms: u64,
    },
    /// A pointer message the **mouse hook** swallowed while `Mod` was held, and only
    /// that. Our own windows speak [`DomainEvent::Overlay`] instead.
    Pointer { input: PointerInput, at_ms: u64 },
    /// **Where the pointer is**, every move of it, whoever holds the foreground. Only the
    /// hot corner reads it. `fullscreen` is the shell's fact, not the model's to compute:
    /// the monitors a foreground window covers whole, taskbar included.
    Cursor { at: (f64, f64), fullscreen: Vec<MonitorId>, at_ms: u64 },
    /// A pointer message one of **our own surfaces** caught - the bar, the tab strip,
    /// overview. The surface reports what happened and decides nothing: whether a press
    /// that travelled is a drag, what it picked up and what a release means are all
    /// answered by [`crate::model::layout::Layout::handle`].
    Overlay { event: OverlayEvent, at_ms: u64 },
    /// The overview overlay's **right button**, or its **middle button with `Mod` held** (the
    /// shell checks `Mod`): a pan of the row under the press, or of the row or the workspace
    /// list once 8 px have said which. Never a click, never a lift.
    OverviewPan { button: MouseButton, phase: PointerPhase, at: (f64, f64), at_ms: u64 },
    /// A carried load (a **content drag**) reached a bar's OLE drop target.
    ContentDrag { event: ContentDragEvent, at_ms: u64 },
    /// A carry-out of shelf item `id` ended: the shell reports the drag's result.
    CarryOutEnded { id: u64, end: CarryEnd, at_ms: u64 },
    /// The shelf panel asks for this selection of its cards (a checkbox, a marquee, *Clear*,
    /// *Invert*): the whole set, which the model keeps while the panel is up.
    ShelfSelect { ids: Vec<u64>, at_ms: u64 },
    /// The clipboard changed to this text or set of files. Sent only while clipboard
    /// history is on, and never for content an application marked private.
    ClipboardChanged { load: LoadItem, at_ms: u64 },
    /// **The clipboard history of the launcher beside us**, whole, each time it changes ([`crate::model::lent`]):
    /// the shelf shows it in place of our own. `lead` of `items` come before what we kept while it was away.
    /// `None`: the launcher is gone; what was shown stays, and is ours from here on.
    ClipboardLent { lent: Option<(Vec<ShelfItem>, usize)>, at_ms: u64 },
    /// Monitor topology or DPI changed - and startup, which is the same event with
    /// nothing before it. Also covers sleep, RDP, user switch and scale changes: all
    /// of them are a resync, never an exit.
    Topology {
        monitors: Vec<MonitorDesc>,
        /// Bounding box of the virtual desktop.
        desktop: Rect,
        at_ms: u64,
    },
    /// The user moved to another native (Windows) virtual desktop, or came back.
    /// While dormant the model emits nothing; waking is a full rescan, never a replay.
    DesktopChanged { ours: bool, at_ms: u64 },
    /// The only clock the model has. Episode checks, the drag-frame timeout and the
    /// rescan all hang off it.
    Tick { at_ms: u64 },
    /// **The drag's own clock**, and the only thing that needs one. A pointer held
    /// still against a row's edge produces no more moves, so nothing else would ever
    /// tell the model to keep scrolling - and `Tick` cannot do it: it is a 400 ms
    /// cadence that also runs the episode checks, the strike pass and a relayout, none
    /// of which wants to happen a hundred times a second. Armed and disarmed by
    /// `overview_ui::cadence` (whatever is moving or carried over the picture), so the model still
    /// decides what a frame means.
    PanTick { at_ms: u64 },
    /// **A press, grab or scroll took the picture over mid-glide**: the camera the shell was
    /// drawing at that moment, which the model adopts so nothing jumps.
    OverviewCaught { monitor: MonitorId, camera: crate::model::overview::Camera, at_ms: u64 },
    /// Our own cross-process move was acknowledged (1-3 ms, duplicates possible - the
    /// contract is arrival, not count). **Auxiliary**: it only accelerates, and
    /// correctness never depends on an event arriving.
    Ack {
        id: WindowId,
        generation: u64,
        at_ms: u64,
    },
    /// What a placement batch actually did. One dead handle or one out-of-range
    /// coordinate kills an entire batch **silently**, so every call's return is
    /// checked and reported back here.
    BatchOutcome {
        generation: u64,
        /// Windows the batch (or its per-window fallback) failed to place.
        failed: Vec<WindowId>,
        at_ms: u64,
    },
    /// The curtain's spring settled and the one-shot frame-bounds verification
    /// passed. Lowering is driven by the real windows having arrived, not by time.
    CurtainSettled { monitor: MonitorId, at_ms: u64 },
    /// The drag thumbnail's flight into the slot of a drop came to rest (or had nothing to fly):
    /// the real window, kept hidden till now, is made normal.
    DragFlightSettled { id: WindowId, at_ms: u64 },
    /// The overview surface's closing camera move reached its end camera. The surface
    /// hides only once the placement has arrived too, and the model decides that.
    OverviewArrived { monitor: MonitorId, at_ms: u64 },
    /// **The whole config, applied as one event** (ticket 41) - the same value the shell
    /// reads at startup, arriving again because the user moved a knob in the
    /// configurator.
    ///
    /// The configurator's live application is *this event and nothing else*. There is no
    /// second, per-key settings vocabulary running alongside the schema: a key the model
    /// holds is re-read by [`crate::model::layout::Layout::configure`] like every other,
    /// and a key it does not hold - a colour, a spring, the bar's height - produces
    /// nothing here at all, because that call never wrote it.
    ///
    /// Boxed: the value is three hundred bytes and this variant fires when a person
    /// types, while `WindowObserved` fires a thousand times a second.
    Configured { config: Box<Config>, at_ms: u64 },
}

impl DomainEvent {
    /// The timestamp every event carries - the model's only clock.
    pub fn at_ms(&self) -> u64 {
        match self {
            DomainEvent::WindowObserved { at_ms, .. }
            | DomainEvent::WindowVanished { at_ms, .. }
            | DomainEvent::WindowMoved { at_ms, .. }
            | DomainEvent::WindowHung { at_ms, .. }
            | DomainEvent::MinimizedChanged { at_ms, .. }
            | DomainEvent::DragStarted { at_ms, .. }
            | DomainEvent::DragEnded { at_ms, .. }
            | DomainEvent::Key { at_ms, .. }
            | DomainEvent::FocusObserved { at_ms, .. }
            | DomainEvent::Pointer { at_ms, .. }
            | DomainEvent::Cursor { at_ms, .. }
            | DomainEvent::Overlay { at_ms, .. }
            | DomainEvent::OverviewPan { at_ms, .. }
            | DomainEvent::ContentDrag { at_ms, .. }
            | DomainEvent::CarryOutEnded { at_ms, .. }
            | DomainEvent::ShelfSelect { at_ms, .. }
            | DomainEvent::ClipboardChanged { at_ms, .. }
            | DomainEvent::ClipboardLent { at_ms, .. }
            | DomainEvent::Topology { at_ms, .. }
            | DomainEvent::DesktopChanged { at_ms, .. }
            | DomainEvent::Tick { at_ms }
            | DomainEvent::PanTick { at_ms }
            | DomainEvent::OverviewCaught { at_ms, .. }
            | DomainEvent::Ack { at_ms, .. }
            | DomainEvent::BatchOutcome { at_ms, .. }
            | DomainEvent::CurtainSettled { at_ms, .. }
            | DomainEvent::DragFlightSettled { at_ms, .. }
            | DomainEvent::OverviewArrived { at_ms, .. }
            | DomainEvent::Configured { at_ms, .. } => *at_ms,
        }
    }
}
