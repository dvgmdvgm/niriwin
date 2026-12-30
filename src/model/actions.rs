//! What a chord means: the whole command vocabulary of the keyboard in one enum, and
//! the dictionary the config names it by.
//!
//! Deliberately flat and deliberately small: an action is a verb the layout knows how
//! to perform, never a description of how it is spelled. The spelling lives in
//! [`crate::model::input`], and the config replaces that table line by line without
//! this file changing at all.
//!
//! Two rules carry the dictionary, and neither may be simplified away:
//!
//! * **The name dictionary is read from [`ALL`], never from the rows of the chord
//!   table.** A verb with no default chord is still a verb; reading the names off the
//!   table is exactly what made such a verb unnameable, and the Alt convention leaves
//!   nine of them with no default spelling at all.
//! * **A verb that takes an argument takes one small index and nothing else.** The
//!   argument rides in the binding key - `"focus-workspace 3" = "Alt+3"` - so the TOML
//!   shape does not change and two spellings of the same verb with different indices
//!   are two ordinary keys. It is a number rather than a name so that [`Action`] stays
//!   `Copy`: a name-shaped argument would drag an allocation onto the hook path, which
//!   has a ~300 ms budget before Windows removes the hook without saying so.
//!
//! **The index form is `Verb(u8)`, and the index inside it is 0-based.** The config
//! counts from one, because the user does; [`Action::from_name`] is the single place
//! the two meet, and nothing downstream has to remember which of the two it is holding.

/// One thing the keyboard can ask the layout for.
///
/// The width verbs are *steps of the cycle*; the full-width verb is a **toggle**, not
/// a step (issue 17: the native maximize button already means "maximize / restore" to
/// the user and there is nothing to re-teach there).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// Focus the column to the left of the focused one, parked columns included. The
    /// viewport follows in the same keystroke - there is no separate scroll step.
    FocusColumnLeft,
    FocusColumnRight,
    /// Reorder the strip. Neighbours shift by their **actual** widths, because that is
    /// the only width the strip's geometry is ever laid out with (issue 17).
    MoveColumnLeft,
    MoveColumnRight,
    /// One rung up the preset cycle 1/3 -> 1/2 -> 2/3 -> full -> wrap. From a custom
    /// width it is the ladder: the nearest preset strictly wider than the column's
    /// actual width.
    WidthWider,
    /// The same ladder, walked the other way.
    WidthNarrower,
    /// Full viewport width <-> the width the column had before. A toggle.
    ///
    /// **No default chord under the Alt convention.** `Win+Up` was Snap-maximize
    /// reinterpreted and `Win+F` its second spelling; neither survives the move, and
    /// the width cycle walks a column up to full width on its own. The verb is named
    /// in the dictionary and one config line gives it back a spelling - which is the
    /// whole reason the dictionary stopped being the chord table's rows.
    ToggleFullWidth,
    /// Pull the neighbouring column's focused window into the focused column, where it
    /// shares that column's width and becomes its focused window. The neighbour ceases
    /// to exist when it loses its last window.
    ///
    /// **The hand is in the name**, here and in the three verbs it belongs with: which
    /// neighbour is emptied is the user's to say at the keyboard, not a convention to
    /// be remembered. [`Action::ConsumeWindowFromLeft`] is the same verb the other way.
    ConsumeWindowFromRight,
    /// The inverse: the focused window leaves its column and becomes its own column to
    /// the right, at the default width. A no-op on a column of one, which already is
    /// exactly that. [`Action::ExpelWindowToLeft`] throws the other way.
    ExpelWindowToRight,
    /// Walk the focus up the column. What moves on screen is the column's *derived*
    /// vertical offset - there is no vertical scroll gesture, and nothing to store.
    FocusWindowUp,
    FocusWindowDown,
    /// Show exactly one window of the focused column, the rest as tabs - and back.
    /// **A toggle asked for by the user and by nobody else**: the display mode never
    /// changes on its own, not on overflow and not on a window count.
    ///
    /// There is no separate switch-visible-tab verb. The visible tab is the column's
    /// own focused window, so the two verbs above already switch tabs, exactly as they
    /// walk a normal column - and focus follows the visible tab because they are the
    /// same thing said once.
    ToggleTabbed,
    /// The **vertical** axis: look at the workspace above or below this monitor's
    /// current one. Numbering is per monitor, so neither verb can reach a neighbour
    /// monitor's list, let alone renumber it.
    WorkspaceUp,
    WorkspaceDown,
    /// Take the focused column with you. The workspace it left may die on the spot -
    /// unnamed, empty and no longer looked at is exactly the three reasons all absent.
    MoveColumnToWorkspaceUp,
    MoveColumnToWorkspaceDown,
    /// The same one workspace over, but only the column's focused window. On a column
    /// of one this is the same act, with no special case anywhere.
    MoveWindowToWorkspaceUp,
    MoveWindowToWorkspaceDown,
    /// Across the seam, onto whatever workspace the neighbouring monitor is showing.
    /// Monitors are ordered by where they sit and by nothing else.
    MoveColumnToMonitorLeft,
    MoveColumnToMonitorRight,
    /// The window-sized pair of the two above. **No default chord under the Alt
    /// convention** - the table they came from has no analogue, and the dictionary
    /// keeps them reachable by name.
    MoveWindowToMonitorLeft,
    MoveWindowToMonitorRight,
    /// Move this window between the strip and the floating layer. **The user's override
    /// outranks every automatic** and lives until the window closes, so a hand-tiled
    /// dialog is not sent back to the layer by the next rescan.
    ToggleWindowFloating,
    /// Sink this monitor's floating layer under its columns, or raise it back. A state
    /// of the layer, never of a window, and one the program never changes on its own.
    ToggleFloatingLayer,
    /// **niri's `fullscreen-window`, as NiriWin's own geometric fullscreen**: the column
    /// covers its monitor by geometry alone, no style bit of the window is written. A
    /// float enters the strip fullscreen and floats again on the second press; a window
    /// in the application's own fullscreen is left alone.
    FullscreenWindow,
    /// **Pin this window above everything, or take the pin off.** One gesture, not a
    /// mode: the always-on-top bit belongs to reality, and this verb is the *only*
    /// explicit gesture allowed to write it - no automatic ever does, and a bit the
    /// program did not put there is never dropped except by the user saying so here.
    ///
    /// Nothing new enters the model. The predicate already sends a window carrying the
    /// bit to the floating layer, and the layer already keeps such a window out of
    /// every call it makes, so a pinned window falls out of the tiling dance through an
    /// existing mechanism rather than through a rule of its own. The verb is therefore
    /// an intent that changes the model by not one bit; the pin arrives back as the
    /// ordinary observation of a style bit, exactly as the application's own pin does.
    ///
    /// **Not a request to reality**, and that pair stays a pair: this is not something
    /// an application may decline, it is a write to
    /// observable reality that lands, and it addresses the same window
    /// [`Action::ToggleWindowFloating`] addresses.
    ToggleWindowPinned,
    /// **The keyboard's way into the floating layer, and back out of it.** Every other
    /// verb addresses the strip; until this one there was no keyboard entry into the
    /// layer at all and a float could only be reached with the mouse.
    ///
    /// Focus, and only focus: no window moves, and going in raises the layer for the
    /// same reason an activation does - there is no arrangement where one float is up
    /// while the rest of its layer is down.
    SwitchFocusBetweenFloatingAndTiling,
    /// Raise or lower **overview** - on every monitor at once, each showing its own
    /// workspaces. It is the monitor's other state, mutually exclusive with the
    /// curtain, and nothing it changes reaches the desktop until it comes down.
    ToggleOverview,
    /// **One zoom step of overview's canvas.** Out on the strip opens overview; in, far
    /// enough, lands back on the strip on what is framed. Not set-forms of the toggle:
    /// the canvas has a zoom, and these are the two directions it moves in.
    OverviewZoomIn,
    OverviewZoomOut,
    /// The ordinary exit. The *emergency* chord is a different thing entirely: it is a
    /// registered hotkey living in the watchdog process (ticket 26), because it has to
    /// survive this process being wedged.
    Exit,

    // ------------------------------------------------------- the sixteen nullary verbs
    /// Reorder the focused window inside its column. The real hole of v0: a column
    /// could be built and unbuilt but never rearranged.
    MoveWindowUp,
    MoveWindowDown,
    /// **Move the keyboard to the neighbouring monitor, carrying nothing.** The one
    /// verb that writes the active monitor by hand; every other writer of it is an
    /// external activation.
    FocusMonitorLeft,
    FocusMonitorRight,
    /// The left-hand half of the membership pair, and the right-hand half is
    /// [`Action::ConsumeWindowFromRight`] / [`Action::ExpelWindowToRight`]. All four
    /// name their hand: a plain `consume-window` that silently meant "from the right"
    /// made the user remember a convention instead of pressing a key.
    ConsumeWindowFromLeft,
    ExpelWindowToLeft,
    /// **niri's `consume-or-expel-window-left`**: the focused window, alone in its column,
    /// goes into the column on its left - at the bottom, and it keeps the focus (in a
    /// tabbed column it becomes the visible tab). In a column with others it is expelled
    /// to its own column on the left instead. On `Win+,` / `Win+.`; the pull verbs above
    /// are niri's `consume-window-into-column`, nameable and unbound.
    ConsumeOrExpelWindowLeft,
    ConsumeOrExpelWindowRight,
    /// Put the focused column in the middle of the viewport. A scroll, not a width:
    /// nothing about the column changes.
    CenterColumn,
    /// Grow the focused column into whatever the viewport is not already showing.
    ExpandColumnToAvailableWidth,
    /// The ends of the strip, absolutely rather than by steps.
    FocusColumnFirst,
    FocusColumnLast,
    MoveColumnToFirst,
    MoveColumnToLast,
    /// Back to the workspace this monitor was looking at before this one. A silent
    /// no-op until this monitor has been looked away from once.
    FocusWorkspacePrevious,
    /// The width a new column would be born at, given back to an old one.
    ResetColumnWidth,
    /// **A request to reality, and one of exactly two.** The model does not change by
    /// one bit: the window closes when reality says it closed, which is the same door a
    /// click on the title bar's cross comes through.
    ///
    /// Addresses **the window the person is looking at, managed or not** - Windows'
    /// foreground and never the model's focus, which is a different window as often as
    /// not. The model therefore does not answer this verb at all: the shell performs the
    /// request off the live foreground (`shell::pump::request`) and the model hears the
    /// outcome as the ordinary observation.
    CloseWindow,
    /// The other request to reality. Minimization is authored by reality throughout the
    /// program (CONTEXT.md); this verb is a polite ask, never a state we write down.
    MinimizeWindow,
    /// **KeyTip mode** (`.scratch/keytips/spec.md`): letter badges over the foreground
    /// program's controls, and typing one clicks it. Like the two requests above it
    /// addresses Windows' foreground and not the model's focus, so the shell answers it
    /// and the model never hears it.
    KeytipClick,
    /// Opens the shelf panel under the focused monitor's Shelf button, or closes it. No
    /// default chord (`.scratch/shelf-settings/spec.md`).
    ToggleShelfPanel,
    /// **The Frame shell's drawers** (ADR 0009): the launcher, the dashboard, the session
    /// menu, the utilities. The shell answers them and the model never hears them; with
    /// the top-bar shell they do nothing.
    ToggleLauncher,
    ToggleDashboard,
    ToggleSession,
    ToggleUtilities,
    /// **System verbs the shell answers** (`.scratch/shell-taskbar`): Windows' night light and
    /// the media session the Media widget shows. The model never hears them; no default chord.
    ToggleNightLight,
    MediaPlayPause,
    MediaNext,
    MediaPrevious,
    /// The shell's next skin (`model::skin`), round to the first; the shell answers it.
    NextSkin,
    /// **System levels, the shell's whole** (`.scratch/shell-taskbar/spec.md`): the shell
    /// changes the default output's volume and mute, and the brightness the OSD slider
    /// acts on, by the shell-wide `step` percent, and shows the OSD. The model never
    /// hears them.
    VolumeUp,
    VolumeDown,
    ToggleMute,
    BrightnessUp,
    BrightnessDown,

    // ------------------------------------------------- the five verbs taking an index
    /// The index inside every variant below is **0-based**; the config counts from one
    /// and [`Action::from_name`] is where the two meet. An index past the end of the
    /// list it names is a silent refusal - it never creates the thing it missed.
    FocusWorkspace(u8),
    FocusColumn(u8),
    FocusMonitor(u8),
    MoveWindowToWorkspace(u8),
    MoveColumnToWorkspace(u8),
}

/// **Six things this dictionary deliberately does not have.** Each is a decision, not
/// an omission, and each is recorded here so it is not rediscovered as a gap:
///
/// * **windowed-fullscreen toggling** - stripping `WS_CAPTION | WS_THICKFRAME` off a
///   foreign window is *written state* that would have to be undone on every exit path
///   including a crash. That is the argument that buried corner rounding, and two
///   different answers to one argument cannot both stand.
/// * **input modes** (`enter-resize-mode` and its family) - a modal keyboard is a
///   mechanism the core does not have in any form. If one is ever wanted it is its own
///   decision, not a row in a table of verbs. KeyTip mode was exactly that decision
///   (`.scratch/keytips/spec.md`), and it lives in the shell, not in the layout.
/// * **or-combos and set-forms** (`open-overview` beside `toggle-overview`) - they exist
///   in niri because its config cannot express a condition. Here they buy nothing and
///   double the dictionary, and the set-forms of a live toggle are only useful to a
///   script, over an IPC channel this program does not have.
/// * **names as arguments** (a workspace or a monitor by name) - the price is [`Action`]
///   losing `Copy`, which puts an allocation on the hook path. An index is enough.
/// * **height verbs** (`set-window-height` and a height preset cycle) - the model's half
///   already exists as `AssignedHeight::Share`; there is no cycle of height presets and
///   nobody asked for one.
/// * **a bind-inhibit toggle** - the window rule's `inhibit-binds` covers the scenario
///   that was actually named, and a verb whose own effect is to make the keyboard stop
///   answering has no keyboard way back out of itself.
///
/// Also absent by choice: a hand-less `consume-window` / `expel-window`. They were the
/// v0 spelling, they meant "from the right" without saying so, and they are retired in
/// favour of the four verbs that name their hand (`config::RETIRED`).
///
/// **The dictionary**: every verb this version can perform, whether or not it ships
/// with a default chord.
///
/// An index-taking verb stands here as a sample carrying index `0` - the entry is read
/// for its name and its arity, never for its argument, and [`Action::with_index`] puts
/// the user's index into it.
///
/// A verb missing from this list is a verb nobody can name, which is the one mistake
/// worth remembering when adding one.
pub const ALL: &[Action] = &[
    Action::FocusColumnLeft,
    Action::FocusColumnRight,
    Action::MoveColumnLeft,
    Action::MoveColumnRight,
    Action::WidthWider,
    Action::WidthNarrower,
    Action::ToggleFullWidth,
    Action::ConsumeWindowFromLeft,
    Action::ConsumeWindowFromRight,
    Action::ExpelWindowToLeft,
    Action::ExpelWindowToRight,
    Action::ConsumeOrExpelWindowLeft,
    Action::ConsumeOrExpelWindowRight,
    Action::FocusWindowUp,
    Action::FocusWindowDown,
    Action::ToggleTabbed,
    Action::WorkspaceUp,
    Action::WorkspaceDown,
    Action::MoveColumnToWorkspaceUp,
    Action::MoveColumnToWorkspaceDown,
    Action::MoveWindowToWorkspaceUp,
    Action::MoveWindowToWorkspaceDown,
    Action::MoveColumnToMonitorLeft,
    Action::MoveColumnToMonitorRight,
    Action::MoveWindowToMonitorLeft,
    Action::MoveWindowToMonitorRight,
    Action::ToggleWindowFloating,
    Action::ToggleFloatingLayer,
    Action::ToggleWindowPinned,
    Action::FullscreenWindow,
    Action::SwitchFocusBetweenFloatingAndTiling,
    Action::ToggleOverview,
    Action::OverviewZoomIn,
    Action::OverviewZoomOut,
    Action::Exit,
    Action::MoveWindowUp,
    Action::MoveWindowDown,
    Action::FocusMonitorLeft,
    Action::FocusMonitorRight,
    Action::CenterColumn,
    Action::ExpandColumnToAvailableWidth,
    Action::FocusColumnFirst,
    Action::FocusColumnLast,
    Action::MoveColumnToFirst,
    Action::MoveColumnToLast,
    Action::FocusWorkspacePrevious,
    Action::ResetColumnWidth,
    Action::CloseWindow,
    Action::MinimizeWindow,
    Action::KeytipClick,
    Action::ToggleShelfPanel,
    Action::ToggleLauncher,
    Action::ToggleDashboard,
    Action::ToggleSession,
    Action::ToggleUtilities,
    Action::ToggleNightLight,
    Action::MediaPlayPause,
    Action::MediaNext,
    Action::MediaPrevious,
    Action::NextSkin,
    Action::VolumeUp,
    Action::VolumeDown,
    Action::ToggleMute,
    Action::BrightnessUp,
    Action::BrightnessDown,
    // The five samples. Read for their name and their arity, never for the `0`.
    Action::FocusWorkspace(0),
    Action::FocusColumn(0),
    Action::FocusMonitor(0),
    Action::MoveWindowToWorkspace(0),
    Action::MoveColumnToWorkspace(0),
];

/// The dictionary as `(name, arity)` - what the config may write on the left of a
/// binding line, and what the configurator shows a human choosing one.
pub fn vocabulary() -> impl Iterator<Item = (&'static str, u8)> {
    ALL.iter().map(|a| (a.as_str(), a.arity()))
}

impl Action {
    /// For log lines, and for the config to name bindings by.
    pub fn as_str(self) -> &'static str {
        match self {
            Action::FocusColumnLeft => "focus-column-left",
            Action::FocusColumnRight => "focus-column-right",
            Action::MoveColumnLeft => "move-column-left",
            Action::MoveColumnRight => "move-column-right",
            Action::WidthWider => "width-wider",
            Action::WidthNarrower => "width-narrower",
            Action::ToggleFullWidth => "toggle-full-width",
            Action::ConsumeWindowFromRight => "consume-window-from-right",
            Action::ExpelWindowToRight => "expel-window-to-right",
            Action::FocusWindowUp => "focus-window-up",
            Action::FocusWindowDown => "focus-window-down",
            Action::ToggleTabbed => "toggle-tabbed-mode",
            Action::WorkspaceUp => "workspace-up",
            Action::WorkspaceDown => "workspace-down",
            Action::MoveColumnToWorkspaceUp => "move-column-to-workspace-up",
            Action::MoveColumnToWorkspaceDown => "move-column-to-workspace-down",
            Action::MoveWindowToWorkspaceUp => "move-window-to-workspace-up",
            Action::MoveWindowToWorkspaceDown => "move-window-to-workspace-down",
            Action::MoveColumnToMonitorLeft => "move-column-to-monitor-left",
            Action::MoveColumnToMonitorRight => "move-column-to-monitor-right",
            Action::MoveWindowToMonitorLeft => "move-window-to-monitor-left",
            Action::MoveWindowToMonitorRight => "move-window-to-monitor-right",
            Action::ToggleWindowFloating => "toggle-window-floating",
            Action::ToggleFloatingLayer => "toggle-floating-layer",
            Action::ToggleWindowPinned => "toggle-window-pinned",
            Action::FullscreenWindow => "fullscreen-window",
            Action::SwitchFocusBetweenFloatingAndTiling => {
                "switch-focus-between-floating-and-tiling"
            }
            Action::ToggleOverview => "toggle-overview",
            Action::OverviewZoomIn => "overview-zoom-in",
            Action::OverviewZoomOut => "overview-zoom-out",
            Action::Exit => "exit",
            Action::MoveWindowUp => "move-window-up",
            Action::MoveWindowDown => "move-window-down",
            Action::FocusMonitorLeft => "focus-monitor-left",
            Action::FocusMonitorRight => "focus-monitor-right",
            Action::ConsumeWindowFromLeft => "consume-window-from-left",
            Action::ExpelWindowToLeft => "expel-window-to-left",
            Action::ConsumeOrExpelWindowLeft => "consume-or-expel-window-left",
            Action::ConsumeOrExpelWindowRight => "consume-or-expel-window-right",
            Action::CenterColumn => "center-column",
            Action::ExpandColumnToAvailableWidth => "expand-column-to-available-width",
            Action::FocusColumnFirst => "focus-column-first",
            Action::FocusColumnLast => "focus-column-last",
            Action::MoveColumnToFirst => "move-column-to-first",
            Action::MoveColumnToLast => "move-column-to-last",
            Action::FocusWorkspacePrevious => "focus-workspace-previous",
            Action::ResetColumnWidth => "reset-column-width",
            Action::CloseWindow => "close-window",
            Action::MinimizeWindow => "minimize-window",
            Action::KeytipClick => "keytip-click",
            Action::ToggleShelfPanel => "toggle-shelf-panel",
            Action::ToggleLauncher => "toggle-launcher",
            Action::ToggleDashboard => "toggle-dashboard",
            Action::ToggleSession => "toggle-session",
            Action::ToggleUtilities => "toggle-utilities",
            Action::ToggleNightLight => "toggle-night-light",
            Action::NextSkin => "next-skin",
            Action::MediaPlayPause => "media-play-pause",
            Action::MediaNext => "media-next",
            Action::MediaPrevious => "media-previous",
            Action::VolumeUp => "volume-up",
            Action::VolumeDown => "volume-down",
            Action::ToggleMute => "toggle-mute",
            Action::BrightnessUp => "brightness-up",
            Action::BrightnessDown => "brightness-down",
            // The name never carries the index: the index rides in the binding key.
            Action::FocusWorkspace(_) => "focus-workspace",
            Action::FocusColumn(_) => "focus-column",
            Action::FocusMonitor(_) => "focus-monitor",
            Action::MoveWindowToWorkspace(_) => "move-window-to-workspace",
            Action::MoveColumnToWorkspace(_) => "move-column-to-workspace",
        }
    }

    /// How many arguments the verb takes: `0`, or `1` for the index form.
    pub fn arity(self) -> u8 {
        match self {
            Action::FocusWorkspace(_)
            | Action::FocusColumn(_)
            | Action::FocusMonitor(_)
            | Action::MoveWindowToWorkspace(_)
            | Action::MoveColumnToWorkspace(_) => 1,
            _ => 0,
        }
    }

    /// The same verb carrying the index the config gave it, `None` when the two do not
    /// agree - a nullary verb handed an index, or an index-taking verb handed none.
    ///
    /// The index here is already 0-based; see [`Action::from_name`], which is where it
    /// stops being the number the user typed.
    pub fn with_index(self, index: Option<u8>) -> Option<Action> {
        match (self, index) {
            (Action::FocusWorkspace(_), Some(n)) => Some(Action::FocusWorkspace(n)),
            (Action::FocusColumn(_), Some(n)) => Some(Action::FocusColumn(n)),
            (Action::FocusMonitor(_), Some(n)) => Some(Action::FocusMonitor(n)),
            (Action::MoveWindowToWorkspace(_), Some(n)) => Some(Action::MoveWindowToWorkspace(n)),
            (Action::MoveColumnToWorkspace(_), Some(n)) => Some(Action::MoveColumnToWorkspace(n)),
            (verb, None) if verb.arity() == 0 => Some(verb),
            _ => None,
        }
    }

    /// **The dictionary lookup**: a name as the config spells it, and the index the
    /// binding key carried, if it carried one.
    ///
    /// `None` for a name this version has no verb for, and for a name whose arity the
    /// index disagrees with - the caller reports both the same way, because to the
    /// user they are the same mistake: this version cannot do what that line asks.
    pub fn from_name(name: &str, index: Option<u8>) -> Option<Action> {
        let verb = ALL.iter().copied().find(|a| a.as_str() == name)?;
        // The config counts from one and the list from zero. This is the only place
        // the two meet, and `0` is not an index the user can have meant.
        let index = match index {
            Some(0) => return None,
            Some(n) => Some(n - 1),
            None => None,
        };
        verb.with_index(index)
    }
}

impl std::fmt::Display for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}
