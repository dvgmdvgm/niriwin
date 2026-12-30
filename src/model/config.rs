//! The one config file, parsed. **Text in, overrides out** - and nothing else: this
//! module reads no file, knows no path, and is as pure as the rest of `model/`.
//!
//! Settled by the spec's *Config* section. Five things carry the file and none of them
//! may be simplified away:
//!
//! * **The v0 read policy is tolerant by design.** An unknown key produces a
//!   diagnostic and is ignored; it never stops the rest of the file being read. A
//!   missing file is not an error at all - it means defaults, and the shell says so in
//!   the log. Only a file that is not TOML at all loses its content, because there is
//!   no rest of the file left to read.
//! * **Bindings are overridden line by line.** The table is the one built by
//!   [`Bindings::new`]; a config line replaces the chords of *one* action and every
//!   other default stays live. The action vocabulary is read from the **action list**
//!   ([`crate::model::actions::ALL`]) rather than from the rows of that table, so a
//!   verb that ships with no default chord is still nameable - and three of them do.
//! * **A verb that takes an index is named with the index in the binding key**, and
//!   the index is 1-based there. `"focus-workspace 3" = "Alt+3"` is one line of
//!   ordinary TOML: the shape of the file does not change at all.
//! * **A named workspace labels the slot it names** (`slot = N`, 1..10, since
//!   `.scratch/workspace-slots/spec.md`); one without a `slot` takes the first slot of its
//!   monitor nobody named, in config order - the older contract, kept for files that
//!   predate the key. Since `docs/decisions/0003-ten-workspaces-to-a-monitor.md` a name **labels**
//!   one of the monitor's ten slots rather than buying a workspace its existence - all
//!   ten are there whether anything names them or not - so `normalize` no longer has a
//!   named workspace to refuse to delete among them, and no longer keeps an unnamed
//!   empty one at the bottom. Declaring more than ten names for one monitor is allowed
//!   and puts the eleventh onwards past the reach of `Alt+1`..`Alt+0`.
//! * **`open-on-output` is honoured when the names are dealt**: at startup, and again on
//!   an Apply that changes the `[[workspace]]` records (`Layout::configure` re-deals every
//!   label then, and only then). Between those it never speaks - a workspace that migrated
//!   because its monitor was unplugged keeps its name and must not snap back. A re-deal
//!   moves labels only, never windows.
//! * **Fractions are not pixels.** The reserved default-width hook speaks the cycle's
//!   own vocabulary (a preset) or a bare fraction of the viewport, never a pixel
//!   count, for the reason issue 17 gives: a "third" that left a 4K monitor would
//!   arrive on 1080p as an arbitrary number.
//!
//! **The schema is append-only, and that is law rather than habit** (ticket 42). A key
//! is never renamed and never re-meant: a new name is a new key, and a changed meaning
//! is a new key. Migration, aliases and an explicit `schema = N` are all rejected -
//! under append-only there is nothing to branch on, and a version key nobody reads
//! invites the very gate append-only forbids. Provenance for a diagnostic is carried by
//! the program's version in the log header and not by anything in this file.
//!
//! The one channel an append-only schema still has for "do it this way now" is a
//! **retired key** - a key that once had meaning and no longer does, reported separately
//! from a key this version simply never knew, and naming its replacement. The table is
//! [`RETIRED`], and it is empty: v1 renamed nothing and re-meant nothing. (Three keys of
//! an overview draft that never shipped - `zoomed-view`, `arrows`, `zoom` - are read and
//! ignored silently in `[content-drag]`; they are not in the table because they name no
//! replacement and warn nobody.)
//!
//! The boundary with the persistent file, in one sentence: *tolerance is for text a
//! human wrote; a whole-file version gate is for text the program wrote to itself.*
//! Everything above is the first half; the persistent strip file carries the second, and
//! neither may borrow the other's rule.
//!
//! The whole grammar, which is also the whole of what v0 lets a user configure:
//!
//! ```toml
//! [bindings]                          # action name -> one full chord
//! focus-column-left  = "Alt+H"        # every default not named here stays live
//! workspace-down     = "none"         # give the chord back to Windows
//! "focus-workspace 3" = "Alt+3"       # a verb that takes an index carries it here;
//!                                     # 1..10 are already bound to Alt+1..Alt+0
//!
//! [keyboard]
//! mask-vk = 0xE8                      # the Start-menu masking key
//! keytip-alphabet = "asdghklqwertyuiopzxcvbnmfj"  # letters/digits KeyTips are spelled with
//! chord-sheet = true                  # false: holding a modifier shows no chord sheet
//!
//! [[workspace]]                       # a name labels one of the monitor's ten slots.
//! name = "web"                        # The slot exists either way; the name is what
//! slot = 3                            # a rule can aim at. 1..10; absent: the first
//! open-on-output = "\\\\.\\DISPLAY1"  # slot nobody named. open-on-output is first
//!                                     # launch only; a Monitor key ("SAM LC27G7xT
//!                                     # H4ZNB02126") or a device name
//!
//! [[column]]                          # named columns: a name a rule can send a window
//! name    = "work"                    # into, and the mode the column is born showing
//! display = "tabbed"                  # tabbed | normal; applied at birth, never after
//!
//! [mouse]
//! mod = "win"                         # win | ctrl | alt | shift | none
//! px-per-unit = 1.0                   # pixels of strip per continuous wheel unit
//!
//! [experimental]
//! native-resize = false               # true: a border drag resizes the column
//!
//! [window]
//! default-width = "1/3"               # a preset, or a fraction like "0.4"
//! width-cycle   = ["1/3", "1/2", "full"]   # the rungs width-wider walks; full is last
//! full-width-when-alone = false       # true: a workspace's only column fills the strip
//! corners       = "round"             # round | small | square (Windows 11; a rule may override)
//! active-opacity   = 100              # % the focused window shows at, 20..100
//! inactive-opacity = 100              # % every other managed window shows at, 20..100
//!
//! [layout]
//! gap    = 8                          # between columns, whole logical pixels
//! margin = 8                          # around the layout area, whole logical pixels;
//!                                     # or { left = 8, right = 8, top = 8, bottom = 8 }
//! center-focused-column = "never"     # never | always | on-overflow (niri's three)
//! floating-width  = 1280              # the size the float toggle gives a resizable
//! floating-height = 800               # window, logical pixels; fixed-size keep theirs
//! stay-on-empty-workspace = true    # closing the last window keeps you on its workspace (niri)
//! open-on-pointer-monitor = false   # a new window opens on the monitor under the pointer, not focus's
//! drag-thumbnail-scale = 0.4          # a dragged window's live thumbnail, a fraction in (0, 1]
//!
//! [[window-rule]]                     # a standing instruction about a window
//! exclude       = true                # never manage it; not even observed into the layout
//! floating      = true                # always in the floating layer, never a column
//! inhibit-binds = true                # while it is in front, every chord is its own
//! sticky        = true                # floats, and follows the workspace on screen
//! hold-focus    = true                # only the person takes the foreground from it
//! match = { class-equals = "UnrealWindow", exe-not-ends-with = "launcher.exe" }
//!
//! [[window-rule]]                     # the seeding properties: read once, at birth
//! open-on-workspace = "web"           # a name from [[workspace]], never an index
//! # open-on-workspace-slot = 3        # or a slot 1..10 of open-on-output's monitor
//!                                     # (the primary when none); a name outranks it
//! default-width     = "1/2"           # the key above, per window; the global is the default
//! open-in-column    = "work"          # a name from [[column]]; two rules, one name, one column
//! match = { exe-ends-with = "chrome.exe", title-ends-with = " - YouTube" }
//!
//! [[window-rule]]                     # a floated window's birth rectangle
//! floating           = true
//! open-on-output     = "\\\\.\\DISPLAY1"   # a device name, never a name from [[workspace]]
//!                                     # or a Monitor key: "SAM LC27G7xT H4ZNB02126" (make,
//!                                     # model, serial; exact, any case, trimmed) - the same
//!                                     # on [[workspace]]; it survives sleep and re-plug
//! floating-size      = "1200x800"     # logical pixels
//! floating-position  = "100,80"       # logical pixels, relative to the work area
//! relative-to        = "bottom-right" # what the position counts from: a corner, or the middle of a side
//! match = { class-equals = "MediaPlayerPip" }
//!
//! [appearance]                        # five colour roles, no alpha, and two sizes
//! background = "#100E0C"
//! foreground = "#C0C0C0"
//! accent     = "#E0A020"              # "this is what is active right now"
//! muted      = "#708090"
//! alarm      = "#E04848"              # a state the user did not ask for
//! ring       = 4                      # focus-ring thickness; 0 turns the ring off
//! floating-ring = "#40A0E0"           # the ring's colour on a floating window
//! sticky-ring   = "#C060E0"           # the ring's colour on a sticky float
//! tab-strip  = 24                     # tab-strip height; 0 turns the strip off
//! follow-wallpaper = false            # true: the five colours are re-made whenever the wallpaper changes
//!
//! # `[bar]` and `[frame]` are OLD sections (ADR 0012): read, never written. A save puts the tokens
//! # under `[shell.tokens]`, the frame's keys under `[shell]` (model::frame_config), a widget's own
//! # settings (`workspaces`, `tray-mode`) on its entry, the weather and the avatar at
//! # `shell.dashboard-*`, and the widget list at `[shell.<side>] widgets`.
//! [bar]                               # the top bar, one per monitor along the top edge
//! # `enabled` and `height` are old keys, read as `[shell.top] state = "off"` and `thickness`
//! preset  = "amber"                  # amber | islands | glass | mono | rail (or A-E): the
//!                                     # starting style tokens; any token below overrides one
//! shape   = "plank"                   # plank | floating | islands | rail
//! material = "solid"                  # solid | acrylic (opaque where the system has none)
//! opacity = 100                       # percent, for acrylic
//! theme   = "dark"                    # dark | light (glass has a light palette)
//! accent  = "palette"                 # palette | wallpaper | "#RRGGBB" (and background,
//!                                     # foreground, muted, surface); see bar_style::TOKENS
//! widgets = [                         # left / center / right, in this order
//!   { kind = "workspaces", zone = "left" },
//!   { kind = "clock", zone = "right", right = "toggle-overview" },
//! ]                                   # absent: the bar as it was
//!
//! [animations]                        # three movements, two knobs each, in user units
//! respect-system-animation-setting = true   # the accessibility switch, honoured for free
//! scale     = 1.0                     # the program's one animation scale; 0 = none (old: [frame] anim-scale)
//! strip     = { speed = 1.0, bounce = 0.0, enabled = true }   # along the strip
//! workspace = { speed = 1.0, bounce = 0.0, enabled = true }   # between workspaces
//! overview  = { speed = 1.0, bounce = 0.0, enabled = true }   # opening and closing overview
//!
//! [shell]
//! # kind = "bar"                      # retired: read, never written; [frame]'s keys: model::frame_config
//! ```

use toml_edit::{DocumentMut, Item, TableLike};

use crate::model::actions::Action;
use crate::model::edge_scroll::{self, Edge};
use crate::model::events::Chord;
use crate::model::geom::Rect;
use crate::model::ids::MonitorId;
use crate::model::input::{Bindings, ALT, CTRL, DEFAULT_MASK_VK, SHIFT, WIN};
use crate::model::intents::Diagnostic;
use crate::model::keytip;
use crate::model::pointer::{DEFAULT_MOD, PX_PER_UNIT};
use crate::model::rules::{self, Anchor, Rule};
use crate::model::spring::{BOUNCE, SPEED};
use crate::model::width::{ColumnWidth, WidthPreset, CYCLE};
use crate::model::workspace::SLOTS;

/// The file's name inside `.\data\`. Named here rather than in the shell so the one
/// string the user has to type lives next to the grammar it opens.
pub const FILE: &str = "niriwin.toml";

/// **The rules file's name inside `.\data\`.** Unlike [`FILE`], nobody is expected to
/// type this one by hand: it is written whole by [`crate::shell::config_io::save`] and
/// read whole at startup, in the same `[[window-rule]]` grammar `FILE` itself declares.
/// Its existence is what decides which of the two documents [`Rule`]s come from - see
/// `config_io::apply`.
pub const RULES_FILE: &str = "rules.toml";

/// A mouse `Mod` role of "nothing". Not one of the four modifier bits, which is
/// exactly how [`crate::shell::mouse`] reads "the mouse layer takes nothing at all" -
/// a legal choice, and the mouse's spelling of "NiriWin took nothing from me".
pub const NO_MOD: u32 = 0;

/// A size difference smaller than this is not a resize. One **device** pixel: both
/// rectangles it separates are Win32's own, so there is nothing here to convert and
/// this is not a fifth distance for [`crate::model::layout::Layout::device`].
const SIZE_EPS: f64 = 1.0;

/// The reserved "width for a new window" hook.
///
/// A preset, or a bare fraction of the viewport's usable extent - the cycle's own
/// vocabulary either way, and never a pixel count.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DefaultWidth {
    Preset(WidthPreset),
    Fraction(f64),
}

impl Default for DefaultWidth {
    fn default() -> Self {
        DefaultWidth::Preset(WidthPreset::OneThird)
    }
}

impl DefaultWidth {
    /// The width a new column is born at on a viewport this wide.
    ///
    /// ponytail: a fraction is resolved once, at birth, into a custom width - the
    /// column then travels between monitors as a pixel count where a preset would
    /// travel as a fraction. The four presets are the monitor-independent vocabulary,
    /// and this hook exists for the window rules that do not have it yet.
    pub fn column(self, work_area_w: f64, gap: f64) -> ColumnWidth {
        match self {
            DefaultWidth::Preset(p) => ColumnWidth::preset(p),
            // Before the first topology there is no viewport to take a fraction of,
            // and a column one third of nothing is not what the user asked for.
            DefaultWidth::Fraction(_) if work_area_w <= 0.0 => ColumnWidth::new(),
            // Gap-aware like the presets, but never below zero: a fraction smaller than the
            // gap's own share came out negative (audit F-LAY-5); the plain share stands in.
            DefaultWidth::Fraction(f) => {
                let px = f * (work_area_w + gap) - gap;
                ColumnWidth::custom(if px > 0.0 { px } else { f * work_area_w })
            }
        }
    }
}

/// **A window's corner shape**: what DWM's per-window corner preference offers and
/// nothing more (no custom radius). `[window] corners` is the default; a rule's `corners`
/// overrides it for the windows it catches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CornerShape {
    #[default]
    Round,
    Small,
    Square,
}

impl CornerShape {
    pub const ALL: [CornerShape; 3] = [CornerShape::Round, CornerShape::Small, CornerShape::Square];

    pub fn word(self) -> &'static str {
        match self {
            CornerShape::Round => "round",
            CornerShape::Small => "small",
            CornerShape::Square => "square",
        }
    }

    pub fn parse(word: &str) -> Option<CornerShape> {
        Self::ALL.into_iter().find(|c| c.word().eq_ignore_ascii_case(word.trim()))
    }

    /// The radius a ring hugging this shape has, in DIP. `round` is the answer the shell
    /// sensed for the window (`sensed`; `0.0` when it is square on screen), `small` is
    /// DWM's 4 DIP, and `square` has none. A window filling its area keeps its radius:
    /// unlike niri's, a Windows window stays rounded there, and the ring follows the window.
    pub fn radius(self, sensed: f32) -> f32 {
        match self {
            CornerShape::Round => sensed,
            CornerShape::Small => sensed.min(4.0),
            CornerShape::Square => 0.0,
        }
    }
}

/// **The five named colour roles**, as `0xRRGGBB` - not a list of the colours in the
/// program but a list of the *jobs* a colour can have, so a surface is never asked what
/// colour it is, only what it means (CONTEXT.md).
///
/// There is no sixth role and there is no theme: light and dark are not states this
/// program has, they are five values whose defaults happen to be dark. Following the
/// system's preference is not merely unbuilt - that setting lives only in the registry,
/// and this program reads no registry.
///
/// Alpha is not here. It belongs to the window, not to the colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub background: u32,
    pub foreground: u32,
    /// **This is what is active right now**: the focus ring, the insertion seam, the
    /// current tab, the focused workspace's pill. One accent, because "decoration
    /// follows focus" is that principle said in colour and a scatter would break it.
    pub accent: u32,
    /// **Present, but not active** - a sunken layer, an inactive tab as a state. It
    /// carries no ink and no line work: text that is merely quiet is the `secondary`
    /// tone and a hairline is `stroke`, both derived (ticket 14). The role cannot be
    /// deleted - the schema is append-only and a file saying `muted` must keep parsing.
    pub muted: u32,
    /// A state the user did not ask for, which today means deafness and nothing else.
    pub alarm: u32,
}

impl Default for Palette {
    /// Four of the five are what the program already draws - overview's backdrop, its
    /// label text, the insertion seam's amber and its tile hairline - so that overview
    /// and everything v1 adds look like one program out of the box. Only `alarm` is new.
    fn default() -> Self {
        Palette {
            background: 0x10_0E_0C,
            foreground: 0xC0_C0_C0,
            accent: 0xE0_A0_20,
            muted: 0x70_80_90,
            alarm: 0xE0_48_48,
        }
    }
}

/// **Two colours walked into each other, channel by channel, in sRGB** - the one piece
/// of colour arithmetic this program has (ticket 14). It generalizes the overview's old
/// `halfway`, which was this with `t` nailed to a half.
///
/// The channels are masked apart and put back where they were, so `mix` never bleeds
/// one into its neighbour and never cares which byte order it was handed: `0x00RRGGBB`
/// as a person writes it and `0x00BBGGRR` as Win32 wants it mix to the same answer in
/// their own order. Truncating rather than rounding is `halfway`'s behaviour kept.
///
/// OkLab was rejected for the same job: two conversions a colour to move a five-percent
/// step nobody can see differently.
pub const fn mix(a: u32, b: u32, t: f32) -> u32 {
    let mut out = 0;
    let mut shift = 0;
    while shift < 24 {
        let x = ((a >> shift) & 0xFF) as f32;
        let y = ((b >> shift) & 0xFF) as f32;
        out |= (((x + (y - x) * t) as u32) & 0xFF) << shift;
        shift += 8;
    }
    out
}

/// **The six tones** (ticket 14). A role is meaning and is written by a person; a tone
/// is structure and is arithmetic. There is no key for any of these and there will not
/// be one: the schema stays at five roles, and a file holding five colours keeps
/// working.
///
/// **The anchor is a step toward `foreground`, never toward white.** On the shipped dark
/// palette that step is light, and a palette written light inverts it by itself - which
/// is why there is no threshold anywhere here, and no coin-flip for a mid-grey
/// background.
///
/// **Hover is relative.** It is a step from *what is actually underneath* toward
/// `foreground`, so the caller passes its own backing: a row hovers on its card, a tile
/// on the page. That is why it takes an argument the other tones do not, and it is why
/// an accent surface gets its hover out of the same call for free. **Pressed is
/// shallower than hover**, not deeper: pressed reads as withdrawal.
///
/// A degenerate palette - `background` and `foreground` two units apart - gets no
/// rescue here: the tones simply collapse, which is the file saying the two surfaces are
/// one colour. Saying so out loud is the contrast check's job, not this arithmetic's.
impl Palette {
    /// What a card, a pill or a plate stands on: 0.05 toward `foreground`.
    pub const fn surface(&self) -> u32 {
        mix(self.background, self.foreground, 0.05)
    }

    /// A hairline: a card's outline, the bar's bottom edge, a tile's frame - 0.10.
    pub const fn stroke(&self) -> u32 {
        mix(self.background, self.foreground, 0.10)
    }

    /// Text that is present but not the point - a second line, an inactive label: the
    /// quarter step back toward `background`. This is the ink `muted` used to carry.
    pub const fn secondary(&self) -> u32 {
        mix(self.foreground, self.background, 0.25)
    }

    /// A control that cannot be used right now: most of the way back to the page.
    pub const fn disabled(&self) -> u32 {
        mix(self.foreground, self.background, 0.60)
    }

    /// `under` is the surface the pointer is actually over, not the page.
    pub const fn hover(&self, under: u32) -> u32 {
        mix(under, self.foreground, 0.07)
    }

    /// The same step as [`Palette::hover`], shallower.
    pub const fn pressed(&self, under: u32) -> u32 {
        mix(under, self.foreground, 0.04)
    }
}

/// **One movement's two knobs, and its switch** (ticket 36).
///
/// Both knobs are in units a person can mean, and neither is the integrator's: a
/// duration in milliseconds is rejected because a spring has no duration, and a raw
/// damping ratio is rejected because it makes the one jamming value typable. The
/// mapping to stiffness and damping ratio is [`crate::model::spring::tuning`] and lives
/// nowhere else.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animation {
    /// `0.25`…`4.0`, mapping as `k = 900 · speed²`.
    pub speed: f64,
    /// `0`…`1`, mapping to a damping ratio of `1 − 0.4 · bounce`.
    pub bounce: f64,
    /// Off means the **shell** makes neither window nor swap chain and reports the
    /// settle in the same turn. The model does not branch on this and never sees it.
    pub enabled: bool,
}

impl Animation {
    /// One knob's worth of motion at the shipped stiffness, critically damped. `const`
    /// so the shell can hold the whole section in a static without a lock's worth of
    /// initialisation ceremony.
    pub const fn shipped() -> Self {
        Animation {
            speed: 1.0,
            bounce: 0.0,
            enabled: true,
        }
    }
}

impl Default for Animation {
    fn default() -> Self {
        Animation::shipped()
    }
}

/// **The three movements**, and the one switch that is not per movement.
///
/// Three and not one because they are three different distances travelled for three
/// different reasons, and three and not more because there is no fourth thing on this
/// desktop that moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Animations {
    /// Along the strip: a scroll, a width change, a column born or gone.
    pub strip: Animation,
    /// Between workspaces, where the picture travels a whole viewport.
    pub workspace: Animation,
    /// Opening and closing overview.
    pub overview: Animation,
    /// **Honour the system's "show animations" accessibility setting.** Implemented for
    /// free out of the already-defined "off": with it on and the system switch off,
    /// every movement answers "off", and the settings-change resync already in the
    /// program is what makes a change of it arrive.
    pub respect_system: bool,
    /// **The program's one animation scale**: multiplies every timed motion's duration
    /// (0 = none, 2 = twice as long). Read from `[animations] scale`, or from the old
    /// `[frame] anim-scale`.
    pub scale: f64,
}

impl Animations {
    pub const fn shipped() -> Self {
        Animations {
            strip: Animation::shipped(),
            workspace: Animation::shipped(),
            overview: Animation::shipped(),
            respect_system: true,
            scale: 1.0,
        }
    }
}

impl Default for Animations {
    fn default() -> Self {
        Animations::shipped()
    }
}

/// One workspace declared in config. The name is the first of the three reasons a
/// workspace lives, and the only one the model cannot discover for itself.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedWorkspace {
    pub name: String,
    /// Which monitor it starts on, by the device name the shell enumerates. `None`
    /// means the primary one.
    pub output: Option<String>,
    /// **Which of the monitor's ten slots the name labels**, 0-based here and 1-based in
    /// the file (`slot = 3`). `None` is the older spelling, which still means what it
    /// meant: the first slot of its monitor no slotted name claimed, in file order.
    pub slot: Option<usize>,
}

/// One column declared in config: a **name**, and the display mode the column is born
/// showing. Nothing else - and in particular no `width`, which would be a second place
/// to say what the rule's own `default-width` already says. The column is seeded by the
/// `default-width` of the window that *created* it, and inert for every window joining
/// afterwards, exactly as `default-width` is inert on a window a rule floated.
#[derive(Clone, Debug, PartialEq)]
pub struct NamedColumn {
    pub name: String,
    /// `display = "tabbed"`, as a flag rather than an enum of two: the model's display
    /// mode is [`crate::model::column::Column::tabbed`], one `bool`, and a second
    /// vocabulary for the same axis here would be a word to keep in step with it.
    ///
    /// **Read once, when the column is born.** Never re-asserted, or a column the user
    /// made normal by hand would flip back on every window that joined it - which is the
    /// invariant "the program never switches a display mode by itself", said in config.
    pub tabbed: bool,
}

/// One monitor, as config sees it. The shell supplies the names; deciding what to do
/// with them is this module's.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub name: String,
    pub id: MonitorId,
    pub primary: bool,
    /// The monitor's EDID key, when one could be read; `open-on-output` may name it.
    pub key: Option<String>,
    /// What the configurator calls it: the model, plus ` · left` / ` · right` / ` · 2nd from
    /// left` when the model repeats among the connected monitors.
    pub label: Option<String>,
}

/// **A set of the four screen corners** (`hot-corners`): bit 0 top-left, 1 top-right, 2
/// bottom-left, 3 bottom-right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corners(pub u8);

/// Config spellings of the four corners, in bit order.
pub const CORNER_WORDS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];

impl Corners {
    pub const TOP_LEFT: Corners = Corners(1);

    pub fn has(self, corner: usize) -> bool {
        self.0 >> corner & 1 == 1
    }

    pub fn with(self, corner: usize, on: bool) -> Corners {
        Corners(if on { self.0 | 1 << corner } else { self.0 & !(1 << corner) })
    }

    /// The file's spelling: a list, or `"off"` when empty.
    pub fn spelled(self) -> String {
        spell_words(self.0, &CORNER_WORDS)
    }

    /// `"off"`, or a list of corner words; anything else is `None`.
    fn read(item: &Item) -> Option<Corners> {
        read_words(item, &CORNER_WORDS).map(Corners)
    }
}

/// A bit set in the file's spelling: a list of `words` in bit order, or `"off"` when empty.
fn spell_words(bits: u8, words: &[&str]) -> String {
    if bits == 0 {
        return spell_string("off");
    }
    let on: Vec<String> = (0..words.len()).filter(|&i| bits >> i & 1 == 1).map(|i| spell_string(words[i])).collect();
    format!("[{}]", on.join(", "))
}

/// `"off"`, or a list of `words`; anything else is `None`.
fn read_words(item: &Item, words: &[&str]) -> Option<u8> {
    if let Some(s) = item.as_str() {
        return s.trim().eq_ignore_ascii_case("off").then_some(0);
    }
    let mut bits = 0;
    for v in item.as_array()?.iter() {
        let word = v.as_str()?.trim();
        bits |= 1 << words.iter().position(|w| w.eq_ignore_ascii_case(word))?;
    }
    Some(bits)
}

/// **What a firing hot corner shows** (`hot-corner-effects`), any number at once: bit 0
/// ripple, 1 glow, 2 sweep, 3 arc, 4 sparks, 5 wash. The ripple by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CornerEffects(pub u8);

/// Config spellings of the corner effects, in bit order.
pub const CORNER_EFFECT_WORDS: [&str; 6] = ["ripple", "glow", "sweep", "arc", "sparks", "wash"];

impl CornerEffects {
    pub const RIPPLE: CornerEffects = CornerEffects(1);

    pub fn has(self, effect: usize) -> bool {
        self.0 >> effect & 1 == 1
    }

    pub fn with(self, effect: usize, on: bool) -> CornerEffects {
        CornerEffects(if on { self.0 | 1 << effect } else { self.0 & !(1 << effect) })
    }

    pub fn spelled(self) -> String {
        spell_words(self.0, &CORNER_EFFECT_WORDS)
    }

    fn read(item: &Item) -> Option<CornerEffects> {
        read_words(item, &CORNER_EFFECT_WORDS).map(CornerEffects)
    }
}

/// One `[[monitor]]`: the corners that monitor, named by its key, answers to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MonitorCorners {
    pub key: String,
    pub corners: Corners,
}

/// Everything one config file says, resolved.
/// **The content-drag helpers' switches and numbers** (`[content-drag]`). The first four
/// switches work through the top bar; `keyboard` and `guess` do not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentDrag {
    pub shelf: bool,
    pub keyboard: bool,
    /// Whether a button held and moved 8 px counts as a known load (ADR 0006: the guess).
    pub guess: bool,
    /// Milliseconds a load is held over a target before it acts.
    pub hold_ms: u32,
}

/// Legal `hold-ms`, inclusive.
pub const HOLD_MS: (f32, f32) = (150.0, 2000.0);
/// Legal `[layout] overview-zoom`, inclusive: niri stops at 75 %; the floor is below any
/// monitor's lowest zoom (`overview::zoom_min`), which the model clamps up to, silently.
pub const OVERVIEW_ZOOM: (f32, f32) = (1.0, 75.0);

/// The range of a window's opacity in whole percent: 20 is the floor so no window can be lost.
pub const OPACITY: (u8, u8) = (20, 100);

impl Default for ContentDrag {
    fn default() -> Self {
        ContentDrag {
            shelf: false,
            keyboard: true,
            guess: false,
            hold_ms: 400,
        }
    }
}

/// One two-way overview mouse choice: its enum, its config words (the first is the default).
macro_rules! overview_choice {
    ($(#[$doc:meta])* $name:ident, $words:ident, $a:ident = $aw:literal, $b:ident = $bw:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
        pub enum $name {
            #[default]
            $a,
            $b,
        }
        pub const $words: [&str; 2] = [$aw, $bw];
        impl $name {
            pub fn word(self) -> &'static str {
                $words[self as usize]
            }
            pub fn parse(word: &str) -> Option<$name> {
                [$name::$a, $name::$b].into_iter().find(|c| c.word().eq_ignore_ascii_case(word.trim()))
            }
        }
    };
}

/// **Where the strip scrolls when a column takes focus** (`[layout]
/// center-focused-column`), niri's option of the same name: `never` moves as little as
/// shows it, `always` centres it, `on-overflow` centres only when it and the column focus
/// came from do not fit on screen together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CenterFocusedColumn {
    #[default]
    Never,
    Always,
    OnOverflow,
}

pub const CENTER_FOCUSED: [&str; 3] = ["never", "always", "on-overflow"];

impl CenterFocusedColumn {
    pub fn word(self) -> &'static str {
        CENTER_FOCUSED[self as usize]
    }

    pub fn parse(word: &str) -> Option<CenterFocusedColumn> {
        [Self::Never, Self::Always, Self::OnOverflow].into_iter().find(|c| c.word().eq_ignore_ascii_case(word.trim()))
    }
}

overview_choice!(
    /// Left-drag on empty space in overview: our axis-locked pan, or niri's none.
    LeftDrag, LEFT_DRAGS, Ours = "ours", Niri = "niri"
);
overview_choice!(
    /// Shift + wheel in overview: focus the neighbouring column (niri), or carry the column.
    ShiftWheel, SHIFT_WHEELS, Focus = "focus", Carry = "carry"
);
overview_choice!(
    /// A load held over a tile in overview: our ring and blinks, or niri's plain 750 ms.
    LoadHold, LOAD_HOLDS, Ring = "ring", Niri = "niri"
);

/// Where the Shelf button sits on the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShelfButton {
    Workspaces,
    Centre,
    Right,
}

/// Config spellings of [`ShelfButton`], in the order the configurator offers them.
pub const SHELF_BUTTONS: [&str; 3] = ["workspaces", "centre", "right"];

impl ShelfButton {
    pub fn word(self) -> &'static str {
        SHELF_BUTTONS[self as usize]
    }

    pub fn parse(word: &str) -> Option<ShelfButton> {
        [ShelfButton::Workspaces, ShelfButton::Centre, ShelfButton::Right].into_iter().find(|b| b.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// **The shelf's own settings** (`[shelf]`). The master switch is `content-drag.shelf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub button: ShelfButton,
    pub open_on_hold: bool,
    pub clipboard_history: bool,
    pub clipboard_size: u32,
}

/// Legal `clipboard-size`, inclusive.
pub const CLIPBOARD_SIZE: (f32, f32) = (10.0, 100.0);

impl Default for Shelf {
    fn default() -> Self {
        Shelf {
            button: ShelfButton::Right,
            open_on_hold: true,
            clipboard_history: false,
            clipboard_size: 25,
        }
    }
}

/// The layout margin, whole logical pixels per side. A side margin is exactly how far
/// the neighbouring column peeks past the strip's area on that side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Margin {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Margin {
    pub const fn all(n: f64) -> Margin {
        Margin { left: n, right: n, top: n, bottom: n }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// The screen corners that toggle overview (`hot-corners`); top-left by default.
    pub hot_corners: Corners,
    /// What a firing hot corner shows (`hot-corner-effects`); the ripple by default.
    pub corner_effects: CornerEffects,
    /// `[[monitor]]` overrides of the set above, by monitor key.
    pub monitors: Vec<MonitorCorners>,
    /// The content-drag helpers (`[content-drag]`).
    pub content_drag: ContentDrag,
    /// Edge scroll at the left and right edge, and at the top and bottom (niri's
    /// `dnd-edge-view-scroll` and `dnd-edge-workspace-switch`, as TOML tables).
    pub dnd_edge_view_scroll: Edge,
    pub dnd_edge_workspace_switch: Edge,
    /// The shelf's settings (`[shelf]`).
    pub shelf: Shelf,
    /// Per-line binding overrides, in file order. `None` means "unbind this action":
    /// giving a key back to Windows has to be spellable.
    pub binds: Vec<(String, Option<Chord>)>,
    pub mask_vk: u32,
    /// The letters KeyTips are spelled with, as written - always one
    /// [`crate::model::keytip::alphabet`] accepts; a refused one leaves the default.
    pub keytip_alphabet: String,
    /// Whether holding a modifier brings the chord sheet up (`[keyboard] chord-sheet`).
    pub chord_sheet: bool,
    pub workspaces: Vec<NamedWorkspace>,
    /// The declared column names, in file order (ticket 23). A name a rule may send a
    /// window into, and the **only** source of one: an undeclared name cannot conjure a
    /// column, exactly as an undeclared workspace name cannot conjure a workspace.
    pub columns: Vec<NamedColumn>,
    /// One of the four modifier bits, or [`NO_MOD`].
    pub mouse_mod: u32,
    /// Pixels of strip per continuous wheel unit - the calibration knob of
    /// [`crate::model::pointer`], the one constant there that was never measured.
    ///
    /// **Device pixels, deliberately.** It is not a distance on the glass the user is
    /// describing; it is how far a notch of *their* wheel should carry the strip, and
    /// they set it by how the scroll feels on the desk they have. Scaling it per
    /// monitor would re-tune a knob the user tuned by hand, so it is spent as it is
    /// written and never passes through the layout's conversion.
    pub px_per_unit: f64,
    /// The zoom overview opens at, in percent (`[layout] overview-zoom`): how small a
    /// workspace is drawn. niri's `overview { zoom }`.
    pub overview_zoom: u32,
    /// The three overview mouse choices (`[layout] overview-left-drag`, `-shift-wheel`, `-load-hold`).
    pub overview_left_drag: LeftDrag,
    pub overview_shift_wheel: ShiftWheel,
    pub overview_load_hold: LoadHold,
    /// `[layout] center-focused-column`.
    pub center_focused_column: CenterFocusedColumn,
    /// `[layout] stay-on-empty-workspace`: closing a workspace's last window keeps the
    /// viewport on it, as niri does, instead of following Windows' pick of the next
    /// foreground onto a hidden workspace.
    pub stay_on_empty_workspace: bool,
    /// `[layout] open-on-pointer-monitor`: a new window opens on the monitor under the
    /// pointer instead of the one holding focus. Off is shipped - the niri rule.
    pub open_on_pointer_monitor: bool,
    /// `[layout] drag-thumbnail-scale`: a lifted window's thumbnail is its size times this,
    /// a fraction in (0, 1]. Config file only.
    pub drag_thumbnail_scale: f64,
    /// The experimental toggle: off, a native frame resize is resistance; on, it is a
    /// resize command carried by the drag frame.
    pub native_resize: bool,
    pub default_width: DefaultWidth,
    /// **The rungs `width-wider` and `width-narrower` walk**, in order, ending in full
    /// width. Never empty and always ending in [`WidthPreset::Full`], whatever the file
    /// said: the full-width verb is a toggle onto the top rung, and a cycle that never
    /// reaches it would leave that verb addressing nothing.
    ///
    /// Config **orders and subsets** the four named steps and cannot invent a fifth.
    /// An arbitrary fraction here would need a word of its own in the persistent file,
    /// which spells a column's width as a word and not as a number.
    pub width_cycle: Vec<WidthPreset>,
    /// **The lone-column rule**: with it on, the only column on a workspace is held at
    /// full width, and is given its own width back the moment a second column stands
    /// beside it. Off is shipped - it changes what every width the user set means, and
    /// a program does not take that on by itself.
    ///
    /// What is given back is what the rule took, and a width named while the column is
    /// alone ends the hold rather than being undone by it. A column born alone was born
    /// at `default-width` or at its rule's own, so there is no third answer to remember.
    pub full_width_when_alone: bool,
    /// `[window] corners`: the shape every window gets unless a rule says another.
    pub corners: CornerShape,
    /// `[window] active-opacity` / `inactive-opacity`: whole percent in [`OPACITY`], the
    /// model's focused window and every other managed window. 100 leaves a window untouched.
    pub active_opacity: u8,
    pub inactive_opacity: u8,
    /// The gap between columns, in whole logical pixels (issue 16). Global, never
    /// per monitor: it is the *same* air on every screen, turned into each monitor's
    /// device pixels at the moment of use - which is exactly why `default-width`
    /// beside it is a fraction and this is not.
    pub gap: f64,
    /// The margin between the strip and the edge of the work area, per side. Neither
    /// this nor the gap is validated against a monitor here - the file is global and
    /// the monitors are not, so the ceiling is a quarter of the dimension applied per
    /// monitor at the moment of use.
    pub margin: Margin,
    /// **The size the manual float toggle gives a resizable window**, in whole logical
    /// pixels, shrunk to fit the work area. A fixed-size window keeps its own.
    pub floating_width: f64,
    pub floating_height: f64,
    /// The five colour roles every surface the program draws takes its colour from.
    pub palette: Palette,
    /// **Keep the palette made from the desktop picture**: the shell re-reads the wallpaper
    /// whenever it changes and applies the result like the "From wallpaper" button. Off is
    /// shipped - it overwrites the five colours the user chose.
    pub follow_wallpaper: bool,
    /// The focus ring's thickness in whole logical pixels, outside the frame bounds.
    /// **Zero is how the ring is turned off** - there is no second switch, because a
    /// ring nobody can see and a ring that does not exist are the same picture.
    pub ring: f64,
    /// **The focus ring's colour on a floating window**, `0xRRGGBB`. A column's ring
    /// wears the accent; a float's wears this, so leaving the strip shows. Not a sixth
    /// palette role: it is one surface's colour, not a job every surface can have.
    pub floating_ring: u32,
    /// **The focus ring's colour on a sticky float**, `0xRRGGBB`: one that follows the
    /// screen is told apart from one that parks with its workspace.
    pub sticky_ring: u32,
    /// The tab strip's height in whole logical pixels. The band comes out of the tabbed
    /// column's own rectangle - the top margin's floor was its older reader and is gone -
    /// and one accessor in the layout serves both the column and the strip.
    /// Zero turns it off, for the ring's reason.
    pub tab_strip: f64,
    /// **The bar's preset** (ADR 0008): the starting set of style tokens. Kept because the
    /// file names it and a token is told apart from "the preset's own" by comparing with it.
    pub bar_preset: crate::model::bar_style::Preset,
    /// Every style token, the preset's values overridden by whatever the file wrote.
    pub bar_style: crate::model::bar_style::BarStyle,
    /// The widgets, in order. `None` is "the file never said", which is the bar as it was
    /// ([`crate::model::bar_widgets::default_widgets`]) - and follows `[shelf] button`.
    pub bar_widgets: Option<Vec<crate::model::bar_widgets::Widget>>,
    /// **The three movements' knobs** (ticket 36). Read by the shell alone: the model
    /// does not branch on `enabled` and a spring is not a decision this side of the
    /// seam, so [`crate::model::layout::Layout::configure`] never sees this field.
    pub animations: Animations,
    /// `[frame]`: the Frame shell's settings, each at its default unless the file said.
    pub frame: crate::model::frame_config::FrameConfig,
    /// What the new-shape `[shell]` keys said (`model::shell_config`); written back apart from the old keys.
    pub shell_file: crate::model::shell_config::ShellFile,
    /// The same of each shell with an anatomy of its own (`[shell.<skin>]`, by [`Skin`](crate::model::skin::Skin)),
    /// and each skin's window opacity: focused, not (ADR 0022).
    pub own_files: [crate::model::shell_config::ShellFile; crate::model::skin::SKINS.len()],
    pub own_opacity: [[Option<u8>; 2]; crate::model::skin::SKINS.len()],
    /// The retired `[shell] kind` and `[shell.layouts.*]`, held from the read to its end, where
    /// they are folded into `shell_file` ([`Config::settle_old_frame`]); empty after.
    pub shell_retired: crate::model::shell_config::Retired,
    /// The window rules, in file order (issue 20). Order matters only to the
    /// diagnostics: every matching rule contributes, and disjunction is a second rule.
    pub rules: Vec<Rule>,
    /// What the file said that this version has no word for. Reported and ignored.
    pub diagnostics: Vec<Diagnostic>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            hot_corners: Corners::TOP_LEFT,
            corner_effects: CornerEffects::RIPPLE,
            monitors: Vec::new(),
            content_drag: ContentDrag::default(),
            dnd_edge_view_scroll: edge_scroll::VIEW,
            dnd_edge_workspace_switch: edge_scroll::WORKSPACE,
            shelf: Shelf::default(),
            binds: Vec::new(),
            mask_vk: DEFAULT_MASK_VK,
            keytip_alphabet: crate::model::keytip::DEFAULT_ALPHABET.to_string(),
            chord_sheet: true,
            workspaces: Vec::new(),
            columns: Vec::new(),
            mouse_mod: DEFAULT_MOD,
            px_per_unit: PX_PER_UNIT,
            overview_zoom: 50,
            overview_left_drag: LeftDrag::default(),
            overview_shift_wheel: ShiftWheel::default(),
            overview_load_hold: LoadHold::default(),
            center_focused_column: CenterFocusedColumn::Never,
            stay_on_empty_workspace: true,
            open_on_pointer_monitor: false,
            drag_thumbnail_scale: 0.4,
            native_resize: false,
            default_width: DefaultWidth::default(),
            width_cycle: CYCLE.to_vec(),
            full_width_when_alone: false,
            corners: CornerShape::Round,
            active_opacity: 100,
            inactive_opacity: 100,
            // Air out of the box, and one number twice rather than the neighbouring
            // products' 8/16: our margin is a carrier - the focus ring and the tab
            // strip live in it - and the top edge is pulled up to the strip's height
            // anyway, so a drawn asymmetry on top of that would be noise (issue 16).
            gap: 8.0,
            margin: Margin::all(8.0),
            // 16:10 and roughly two thirds of a 1080p screen: big enough to work in,
            // small enough that the strip still shows round it.
            floating_width: 1280.0,
            floating_height: 800.0,
            palette: Palette::default(),
            follow_wallpaper: false,
            // The ring's own default, and the reason the margin above is not smaller:
            // a margin thinner than the ring clips it against the edge of the screen.
            ring: 4.0,
            // A cool blue against the amber accent: the other side of the wheel, so the
            // two rings are never mistaken for each other.
            floating_ring: 0x40_A0_E0,
            // Violet: apart from both the amber accent and the floating blue.
            sticky_ring: 0xC0_60_E0,
            tab_strip: 24.0,
            bar_preset: crate::model::bar_style::Preset::Amber,
            bar_style: crate::model::bar_style::BarStyle::default(),
            bar_widgets: None,
            animations: Animations::shipped(),
            frame: crate::model::frame_config::FrameConfig::default(),
            shell_file: Default::default(),
            own_files: Default::default(),
            own_opacity: Default::default(),
            shell_retired: Default::default(),
            rules: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
}

impl Config {
    /// The widgets the bar shows: the file's list, or the bar as it was.
    pub fn widgets(&self) -> Vec<crate::model::bar_widgets::Widget> {
        match &self.bar_widgets {
            Some(v) => v.clone(),
            None => crate::model::bar_widgets::default_widgets(self.shelf.button),
        }
    }

    /// One file's text, read by the v0 policy: everything understood is applied,
    /// everything else is reported and stepped over.
    pub fn parse(text: &str) -> Config {
        let mut cfg = Config::default();
        let doc = match text.parse::<DocumentMut>() {
            Ok(d) => d,
            // The one thing that cannot be tolerated key by key: there are no keys.
            Err(e) => {
                cfg.ignore(format!("{FILE} is not valid TOML: {e}"));
                return cfg;
            }
        };
        for (key, item) in doc.iter() {
            match key {
                "bindings" => cfg.read_bindings(key, item),
                "keyboard" => cfg.read_keyboard(key, item),
                "workspace" => cfg.read_workspaces(key, item),
                "column" => cfg.read_columns(key, item),
                "mouse" => cfg.read_mouse(key, item),
                "experimental" => cfg.read_experimental(key, item),
                "window" => cfg.read_window(key, item),
                "layout" => cfg.read_layout(key, item),
                "window-rule" => cfg.read_window_rules(key, item),
                "appearance" => cfg.read_appearance(key, item),
                "bar" => cfg.read_bar(key, item, true),
                "content-drag" => cfg.read_content_drag(key, item),
                "dnd-edge-view-scroll" => {
                    cfg.dnd_edge_view_scroll = cfg.read_edge(key, item, "trigger-width", cfg.dnd_edge_view_scroll)
                }
                "dnd-edge-workspace-switch" => {
                    cfg.dnd_edge_workspace_switch = cfg.read_edge(key, item, "trigger-height", cfg.dnd_edge_workspace_switch)
                }
                "shelf" => cfg.read_shelf(key, item),
                "hot-corners" => match Corners::read(item) {
                    Some(c) => cfg.hot_corners = c,
                    None => cfg.ignore(key.to_string()),
                },
                "hot-corner-effects" => match CornerEffects::read(item) {
                    Some(e) => cfg.corner_effects = e,
                    None => cfg.ignore(key.to_string()),
                },
                "monitor" => cfg.read_monitors(key, item),
                "animations" => cfg.read_animations(key, item),
                "shell" => cfg.read_shell(key, item),
                "frame" => cfg.read_frame(key, item),
                other => cfg.ignore(other.to_string()),
            }
        }
        cfg.settle_old_frame();
        cfg
    }

    /// **A key this version does nothing with, named and stepped over** - and the one
    /// funnel every such verdict in the file passes through, which is why the retired
    /// table is consulted here and in no second place.
    ///
    /// Two diagnostics leave this door and they say different things. "This means
    /// nothing here" is all an unknown key can say. "It used to mean something; write
    /// *that* instead" is what a retired key says, and under an append-only schema it is
    /// the only sentence left that can say it - which is why the two are not one variant
    /// with a flag.
    pub(crate) fn ignore(&mut self, key: String) {
        self.diagnostics.push(match retired(&key) {
            Some(replacement) => Diagnostic::ConfigRetired {
                key,
                replacement: replacement.to_string(),
            },
            None => Diagnostic::ConfigIgnored { key },
        });
    }

    /// An opacity percent clamped into [`OPACITY`] (said when it moved); `None` for a non-integer.
    pub(crate) fn read_opacity(&mut self, at: &str, key: &str, value: &Item) -> Option<u8> {
        let Some(n) = value.as_integer() else {
            self.ignore(format!("{at}.{key}"));
            return None;
        };
        let p = n.clamp(i64::from(OPACITY.0), i64::from(OPACITY.1)) as u8;
        if i64::from(p) != n {
            self.ignore(format!("{at}.{key} clamped to {p}"));
        }
        Some(p)
    }

    /// The **inverted** half of the read policy: this rule is gone entirely, and the
    /// key that killed it is named. See [`Config::read_window_rules`].
    fn drop_rule(&mut self, key: String) {
        self.diagnostics.push(Diagnostic::RuleDropped { key });
    }

    /// **Window rules, and the one place in the file where tolerance inverts.**
    ///
    /// Everywhere else an unknown key is named and stepped over, because ignoring it
    /// *weakens* what the file says and the rest of the file still speaks. Inside a
    /// `match` section the same tolerance would *widen* what the rule catches - a rule
    /// meant to name one program would silently catch every window - and that is the one
    /// failure a tolerant reader cannot survive. So an unknown key inside `match` drops
    /// the whole rule with a diagnostic, and an unknown key beside `match` is named and
    /// the rule lives. The inversion is deliberate; both halves are below.
    ///
    /// A value of the wrong shape inside `match` is dropped by the same door and for the
    /// same reason: a criterion nobody can read is a criterion that catches everything.
    fn read_window_rules(&mut self, at: &str, item: &Item) {
        let Some(list) = item.as_array_of_tables() else {
            return self.ignore(at.to_string());
        };
        for t in list.iter() {
            let rule = self.read_rule(at, t, false);
            self.rules.extend(rule);
        }
    }

    /// One `[[window-rule]]` (or one `[[window-rule.except]]`, `nested`), or `None` when it is dropped.
    fn read_rule(&mut self, at: &str, t: &toml_edit::Table, nested: bool) -> Option<rules::Rule> {
        let mut criteria = Vec::new();
        let mut any_of = Vec::new();
        let mut properties = rules::Properties::default();
        let mut name = None;
        let mut exceptions = Vec::new();
        for (key, value) in t.iter() {
            match key {
                // **The rule's group name**, and the whole of what it does: it is
                // read by the configurator and by nothing else, and it decides
                // nothing about which windows are caught (CONTEXT.md, *Rule group*).
                // Nothing is checked against anything here - two rules carrying one
                // name are the grouping mechanism, not a collision.
                "name" if !nested => match value.as_str().map(str::trim) {
                    Some(n) if !n.is_empty() => name = Some(n.to_string()),
                    _ => self.ignore(format!("{at}.{key}")),
                },
                "match" => {
                    let Some(section) = table_of(value) else {
                        self.drop_rule(format!("{at}.{key}"));
                        return None;
                    };
                    for (k, v) in section.iter() {
                        match v.as_str().and_then(|s| rules::criterion(k, s)) {
                            Some(c) => criteria.push(c),
                            None => {
                                self.drop_rule(format!("{at}.match.{k}"));
                                return None;
                            }
                        }
                    }
                }
                // `match-any`: the same inverted tolerance, entry by entry. Each entry
                // holds exactly one criterion; an empty list is absent.
                "match-any" => {
                    let Some(entries) = value.as_array() else {
                        self.drop_rule(format!("{at}.{key}"));
                        return None;
                    };
                    for entry in entries.iter() {
                        let one = entry.as_inline_table().filter(|t| t.len() == 1).and_then(|t| {
                            let (k, v) = t.iter().next()?;
                            rules::criterion(k, v.as_str()?)
                        });
                        match one {
                            Some(c) => any_of.push(c),
                            None => {
                                self.drop_rule(format!("{at}.{key}"));
                                return None;
                            }
                        }
                    }
                }
                // **The predicate properties** (`exclude`, `floating`, `sticky`,
                // `inhibit-binds`, `hold-focus`), and the whole of them. Most are
                // flags: a rule either says the thing about a window or is silent
                // about it. `floating` is the one with an axis rather than a switch -
                // `true` is the layer, `false` is the strip, and absence is the rule
                // saying nothing - so it is kept as written instead of collapsing
                // `false` into silence, which is what it did until now.
                "exclude" => match value.as_bool() {
                    Some(b) => properties.exclude = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "floating" => match value.as_bool() {
                    Some(b) => properties.floating = Some(b),
                    None => self.ignore(format!("{at}.{key}")),
                },
                "inhibit-binds" => match value.as_bool() {
                    Some(b) => properties.inhibit_binds = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "sticky" => match value.as_bool() {
                    Some(b) => properties.sticky = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "hold-focus" => match value.as_bool() {
                    Some(b) => properties.hold_focus = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "open-fullscreen" => match value.as_bool() {
                    Some(b) => properties.fullscreen = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                // **The seeding properties that name a target.** Neither is resolved
                // here: this module knows no workspace and no monitor, and a name
                // that answers to nothing is a question only the layout can be asked.
                "open-on-workspace" => match value.as_str().map(str::trim) {
                    Some(name) if !name.is_empty() => {
                        properties.workspace = Some(name.to_string())
                    }
                    _ => self.ignore(format!("{at}.{key}")),
                },
                // One of the ten slots, spelled as `[[workspace]] slot` is and on the
                // monitor `open-on-output` names - the primary when it names none.
                "open-on-workspace-slot" => match read_slot(value) {
                    Some(n) => properties.slot = Some(n),
                    None => self.ignore(format!("{at}.{key}")),
                },
                // The same monitor spelling `[[workspace]] open-on-output` takes (a
                // Monitor key, or a device name), stored
                // as written: resolving it against the monitors the shell enumerates
                // is `model::classify`'s, not this reader's (`niriwin-rules/01`).
                "open-on-output" => match value.as_str().map(str::trim) {
                    Some(name) if !name.is_empty() => {
                        properties.output = Some(name.to_string())
                    }
                    _ => self.ignore(format!("{at}.{key}")),
                },
                // A floated window's birth rectangle, in logical pixels - size and
                // position independent of each other, so a rule may set either
                // alone. The ordinary tolerance: a value of the wrong shape is named
                // and stepped over, and the rest of the rule stands.
                "floating-size" => match value.as_str().and_then(|s| parse_pair(s, 'x')).filter(|&(w, h)| w > 0 && h > 0) {
                    Some(p) => properties.float_size = Some(p),
                    None => self.ignore(format!("{at}.{key}")),
                },
                "floating-position" => match value.as_str().and_then(|s| parse_pair(s, ',')) {
                    Some(p) => properties.float_pos = Some(p),
                    None => self.ignore(format!("{at}.{key}")),
                },
                "relative-to" => match value.as_str().and_then(Anchor::parse) {
                    Some(a) => properties.float_anchor = Some(a),
                    None => self.ignore(format!("{at}.{key}")),
                },
                // Not checked against `[[column]]` here either, and deliberately: the
                // rules and the declarations are two sections of one file, read in
                // whichever order the user wrote them. Both halves of the answer -
                // "no such name was declared" and "no column of that name is standing
                // on the target workspace" - are the layout's, and it gives them at
                // the one moment they can be given, adoption.
                "open-in-column" => match value.as_str().map(str::trim) {
                    Some(n) if !n.is_empty() => properties.column = Some(n.to_string()),
                    _ => self.ignore(format!("{at}.{key}")),
                },
                // The same grammar as `[window] default-width` because it is the
                // same value: a preset or a bare fraction, never a pixel count. The
                // global key stays the default this one overrides, per window.
                "default-width" => match value
                    .as_str()
                    .and_then(parse_width)
                    .or_else(|| number(value).and_then(fraction))
                {
                    Some(w) => properties.width = Some(w),
                    None => self.ignore(format!("{at}.{key}")),
                },
                "corners" => match value.as_str().and_then(CornerShape::parse) {
                    Some(c) => properties.corners = Some(c),
                    None => self.ignore(format!("{at}.{key}")),
                },
                "active-opacity" => properties.active_opacity = self.read_opacity(at, key, value),
                "inactive-opacity" => properties.inactive_opacity = self.read_opacity(at, key, value),
                // **Exceptions**: one level. An `except` or a `name` inside an exception is
                // named and ignored, as any unknown key beside `match` is.
                "except" if !nested => match value.as_array_of_tables() {
                    Some(list) => {
                        let at = format!("{at}.except");
                        for t in list.iter() {
                            exceptions.extend(self.read_rule(&at, t, true));
                        }
                    }
                    None => self.ignore(format!("{at}.{key}")),
                },
                other => self.ignore(format!("{at}.{other}")),
            }
        }
        // A title rule's predicate properties are latched per window, not stepped over
        // (`Intake::latch`).
        // A block of one is a plain condition, so a file reads back as it is written.
        if any_of.len() == 1 {
            criteria.append(&mut any_of);
        }
        Some(rules::Rule {
            criteria,
            any_of,
            properties,
            exceptions,
            name,
            ..rules::Rule::default()
        })
    }

    /// The flat chord table: one line per action, the whole chord on the right.
    fn read_bindings(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (action, value) in t.iter() {
            let Some(spelling) = value.as_str() else {
                self.ignore(format!("{at}.{action}"));
                continue;
            };
            // An empty spelling is how a key is given back to Windows, and it has to
            // be spellable: "NiriWin took nothing from me", one line at a time.
            let trimmed = spelling.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
                self.binds.push((action.to_string(), None));
                continue;
            }
            match parse_chord(trimmed) {
                Some(c) => self.binds.push((action.to_string(), Some(c))),
                None => self.ignore(format!("{at}.{action} = \"{spelling}\"")),
            }
        }
    }

    fn read_keyboard(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            match key {
                // Never a constant: `0xE8` is unassigned today, and Microsoft gave
                // `0x07` a meaning in 1909 after years of it being safe.
                "mask-vk" => match value.as_integer() {
                    Some(n) if (0..=0xFF).contains(&n) => self.mask_vk = n as u32,
                    _ => self.ignore(format!("{at}.{key}")),
                },
                "keytip-alphabet" => match value.as_str().map(str::trim).filter(|s| keytip::alphabet(s).is_some()) {
                    Some(s) => self.keytip_alphabet = s.to_string(),
                    None => self.ignore(format!("{at}.{key}")),
                },
                "chord-sheet" => match value.as_bool() {
                    Some(b) => self.chord_sheet = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                other => self.ignore(format!("{at}.{other}")),
            }
        }
    }

    fn read_workspaces(&mut self, at: &str, item: &Item) {
        let Some(list) = item.as_array_of_tables() else {
            return self.ignore(at.to_string());
        };
        for t in list.iter() {
            let mut ws = NamedWorkspace {
                name: String::new(),
                output: None,
                slot: None,
            };
            for (key, value) in t.iter() {
                match (key, value.as_str()) {
                    ("name", Some(s)) => ws.name = s.trim().to_string(),
                    ("open-on-output", Some(s)) => ws.output = Some(s.trim().to_string()),
                    ("slot", None) => match read_slot(value) {
                        Some(n) => ws.slot = Some(n),
                        None => self.ignore(format!("{at}.{key}")),
                    },
                    _ => self.ignore(format!("{at}.{key}")),
                }
            }
            // A `[[workspace]]` with no name asks for nothing: the slot it would have
            // labelled is one of the ten and is already there, unnamed.
            if ws.name.is_empty() {
                self.ignore(format!("{at} with no name"));
                continue;
            }
            self.workspaces.push(ws);
        }
    }

    /// **Named columns**, declared exactly as named workspaces are and read by the same
    /// shape of loop - the same `as_array_of_tables`, the same "no name is not a
    /// declaration", the same ordinary tolerance for everything else.
    ///
    /// The one difference is what a name is *for*: a workspace's name is a place one can
    /// go to and lives while empty, and a column's exists only so that a rule can send a
    /// window into it. Nothing here creates a column; this list only says which names a
    /// rule is allowed to use.
    fn read_columns(&mut self, at: &str, item: &Item) {
        let Some(list) = item.as_array_of_tables() else {
            return self.ignore(at.to_string());
        };
        for t in list.iter() {
            let mut col = NamedColumn {
                name: String::new(),
                // Normal unless the file says otherwise, which is what a column with no
                // declaration at all is born as.
                tabbed: false,
            };
            for (key, value) in t.iter() {
                match (key, value.as_str().map(str::trim)) {
                    ("name", Some(s)) => col.name = s.to_string(),
                    // The two words of the glossary's display mode and no third: a value
                    // outside them is named and stepped over, leaving the normal mode.
                    ("display", Some(s)) if s.eq_ignore_ascii_case("tabbed") => col.tabbed = true,
                    ("display", Some(s)) if s.eq_ignore_ascii_case("normal") => col.tabbed = false,
                    _ => self.ignore(format!("{at}.{key}")),
                }
            }
            // A column with no name is not a named column, and an unnamed one is exactly
            // what every ordinary column already is.
            if col.name.is_empty() {
                self.ignore(format!("{at} with no name"));
                continue;
            }
            self.columns.push(col);
        }
    }

    fn read_mouse(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            match key {
                "mod" => match value.as_str().and_then(mod_bit) {
                    Some(bit) => self.mouse_mod = bit,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "px-per-unit" => match number(value) {
                    Some(n) if n > 0.0 => self.px_per_unit = n,
                    _ => self.ignore(format!("{at}.{key}")),
                },
                other => self.ignore(format!("{at}.{other}")),
            }
        }
    }

    fn read_experimental(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            match (key, value.as_bool()) {
                ("native-resize", Some(b)) => self.native_resize = b,
                _ => self.ignore(format!("{at}.{key}")),
            }
        }
    }

    fn read_window(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            match key {
                "default-width" => match value
                    .as_str()
                    .and_then(parse_width)
                    .or_else(|| number(value).and_then(fraction))
                {
                    Some(w) => self.default_width = w,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "width-cycle" => self.read_width_cycle(at, value),
                "full-width-when-alone" => match value.as_bool() {
                    Some(b) => self.full_width_when_alone = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "corners" => match value.as_str().and_then(CornerShape::parse) {
                    Some(c) => self.corners = c,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "active-opacity" | "inactive-opacity" => {
                    if let Some(p) = self.read_opacity(at, key, value) {
                        if key == "active-opacity" { self.active_opacity = p } else { self.inactive_opacity = p }
                    }
                }
                other => self.ignore(format!("{at}.{other}")),
            }
        }
    }

    /// **The preset cycle, ordered and subset by the file** - and corrected, out loud,
    /// when what it names would leave the full-width verb nothing to address.
    ///
    /// Three things are stepped over with a diagnostic and none of them costs the rest
    /// of the list: an entry that is not one of the four named steps (a bare fraction
    /// included - the cycle's vocabulary is words, not numbers), a rung written twice,
    /// and a list that does not end in full width. The last is not a refusal but a
    /// **repair**: full width is appended and the user is told it was.
    fn read_width_cycle(&mut self, at: &str, value: &Item) {
        let Some(list) = value.as_array() else {
            return self.ignore(format!("{at}.width-cycle"));
        };
        let mut cycle: Vec<WidthPreset> = Vec::new();
        for entry in list.iter() {
            match entry.as_str().and_then(parse_width) {
                Some(DefaultWidth::Preset(p)) if !cycle.contains(&p) => cycle.push(p),
                _ => self.ignore(format!(
                    "{at}.width-cycle \"{}\"",
                    entry.as_str().unwrap_or("?")
                )),
            }
        }
        if cycle.is_empty() {
            return self.ignore(format!("{at}.width-cycle names no step of the cycle"));
        }
        if cycle.last() != Some(&WidthPreset::Full) {
            cycle.retain(|p| *p != WidthPreset::Full);
            cycle.push(WidthPreset::Full);
            self.ignore(format!(
                "{at}.width-cycle must end in full width; \"full\" appended"
            ));
        }
        self.width_cycle = cycle;
    }

    /// The layout area's two distances (issue 16). **Whole logical pixels**, both of
    /// them: a fraction is what `default-width` needs because a workspace moves
    /// between monitors, and a distance is the same distance wherever it is spent - the
    /// layout multiplies it by the monitor's scale and nothing else. A fractional or
    /// negative value is the wrong shape and is reported like any other.
    ///
    /// No ceiling is applied here. The file is global, the monitors are not, and a
    /// quarter of *which* dimension is a question only the layout can answer.
    fn read_layout(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            let px = value.as_integer().filter(|n| *n >= 0).map(|n| n as f64);
            match (key, px) {
                ("gap", Some(n)) => self.gap = n,
                ("margin", Some(n)) => self.margin = Margin::all(n),
                ("margin", None) if table_of(value).is_some() => self.read_margin(at, value),
                ("floating-width", Some(n)) if n > 0.0 => self.floating_width = n,
                ("floating-height", Some(n)) if n > 0.0 => self.floating_height = n,
                // Out of range is named and stepped over, like the content drag's zoom.
                ("overview-zoom", Some(n)) if (OVERVIEW_ZOOM.0 as f64..=OVERVIEW_ZOOM.1 as f64).contains(&n) => {
                    self.overview_zoom = n as u32
                }
                ("overview-left-drag", _) => match value.as_str().and_then(LeftDrag::parse) {
                    Some(c) => self.overview_left_drag = c,
                    None => self.ignore(format!("{at}.{key}")),
                },
                ("overview-shift-wheel", _) => match value.as_str().and_then(ShiftWheel::parse) {
                    Some(c) => self.overview_shift_wheel = c,
                    None => self.ignore(format!("{at}.{key}")),
                },
                ("overview-load-hold", _) => match value.as_str().and_then(LoadHold::parse) {
                    Some(c) => self.overview_load_hold = c,
                    None => self.ignore(format!("{at}.{key}")),
                },
                ("drag-thumbnail-scale", _) => match number(value).filter(|n| *n > 0.0 && *n <= 1.0) {
                    Some(n) => self.drag_thumbnail_scale = n,
                    None => self.ignore(format!("{at}.{key}")),
                },
                ("center-focused-column", _) => match value.as_str().and_then(CenterFocusedColumn::parse) {
                    Some(c) => self.center_focused_column = c,
                    None => self.ignore(format!("{at}.{key}")),
                },
                ("stay-on-empty-workspace", _) => match value.as_bool() {
                    Some(b) => self.stay_on_empty_workspace = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                ("open-on-pointer-monitor", _) => match value.as_bool() {
                    Some(b) => self.open_on_pointer_monitor = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                _ => self.ignore(format!("{at}.{key}")),
            }
        }
    }

    /// `margin = { left, right, top, bottom }`: a side left out keeps its default, a bad
    /// one is named and stepped over.
    fn read_margin(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else { return };
        for (key, value) in t.iter() {
            let px = value.as_integer().filter(|n| *n >= 0).map(|n| n as f64);
            match (key, px) {
                ("left", Some(n)) => self.margin.left = n,
                ("right", Some(n)) => self.margin.right = n,
                ("top", Some(n)) => self.margin.top = n,
                ("bottom", Some(n)) => self.margin.bottom = n,
                _ => self.ignore(format!("{at}.margin.{key}")),
            }
        }
    }

    /// **The palette and the two sizes**, in the section that matches the configurator's
    /// appearance tab one for one.
    ///
    /// A malformed colour is named and stepped over, leaving the default - the same
    /// tolerance every other key gets, and the reason it matters here is that a colour
    /// is the one value a person types by eye rather than from a table.
    ///
    /// Sizes are whole logical pixels for the reason the gap and the margin are: one
    /// number is one distance on every screen, turned into that screen's device pixels
    /// where it is drawn. Zero is legal for both and means "off"; there is no second
    /// switch.
    fn read_appearance(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            let px = value.as_integer().filter(|n| *n >= 0).map(|n| n as f64);
            match key {
                "ring" => match px {
                    Some(n) => self.ring = n,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "tab-strip" => match px {
                    Some(n) => self.tab_strip = n,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "follow-wallpaper" => match value.as_bool() {
                    Some(b) => self.follow_wallpaper = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "floating-ring" => match value.as_str().and_then(parse_rgb) {
                    Some(rgb) => self.floating_ring = rgb,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "sticky-ring" => match value.as_str().and_then(parse_rgb) {
                    Some(rgb) => self.sticky_ring = rgb,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "background" | "foreground" | "accent" | "muted" | "alarm" => {
                    match value.as_str().and_then(parse_rgb) {
                        Some(rgb) => {
                            let p = &mut self.palette;
                            *match key {
                                "background" => &mut p.background,
                                "foreground" => &mut p.foreground,
                                "accent" => &mut p.accent,
                                "muted" => &mut p.muted,
                                _ => &mut p.alarm,
                            } = rgb;
                        }
                        None => self.ignore(format!("{at}.{key}")),
                    }
                }
                other => self.ignore(format!("{at}.{other}")),
            }
        }
    }

    /// **The top bar's two keys**, and the one place in the file where zero does not
    /// mean "off".
    ///
    /// `enabled` is the whole switch. A bar of zero height stays a **registered**
    /// application bar - the ring and the tab strip can be turned off by their thickness
    /// because a decoration nobody can see and one that does not exist are the same
    /// picture, and a bar is not a decoration: it holds a reservation the shell believes
    /// in, and every exit path has to take that back whether or not a pixel was drawn.
    pub(crate) fn read_bar(&mut self, at: &str, item: &Item, old: bool) {
        use crate::model::bar_style::{self, Preset, Theme};
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        // **The preset first, wherever the file wrote it** (ADR 0008): it is the starting
        // set, and every token below - before or after it in the file - overrides it.
        let preset = t.get("preset").and_then(|v| v.as_str()).and_then(Preset::parse);
        let theme = match t.get("theme").and_then(|v| v.as_str()).map(|s| s.trim().to_ascii_lowercase()) {
            Some(s) if s == "light" => Theme::Light,
            _ => Theme::Dark,
        };
        if let Some(p) = preset {
            self.bar_preset = p;
        }
        self.bar_style = bar_style::preset(self.bar_preset, theme);
        for (key, value) in t.iter() {
            match key {
                // `[shell.tokens]` is the new home of the preset and the tokens, and only of those.
                "enabled" | "height" | "widgets" if !old => self.ignore(format!("{at}.{key}")),
                // Old keys, read into the new form (`shell.top.state`, `shell.top.thickness`):
                // a key of the new form, wherever the file wrote it, wins.
                "enabled" => match value.as_bool() {
                    Some(b) => {
                        if !b {
                            self.shell_file.state[crate::model::shell_config::Side::Top as usize].get_or_insert(crate::model::shell_config::EdgeState::Off);
                        }
                    }
                    None => self.ignore(format!("{at}.{key}")),
                },
                "height" => match value.as_integer().filter(|n| *n >= 0) {
                    Some(n) => {
                        // The new key's range is 0..120: an old, taller bar is clamped, not refused on the next read.
                        let n = (n as f64).min(f64::from(crate::model::shell_config::THICKNESS.1));
                        if n != bar_style::preset_height(self.bar_preset) {
                            self.shell_file.thickness[crate::model::shell_config::Side::Top as usize].get_or_insert(n);
                        }
                    }
                    None => self.ignore(format!("{at}.{key}")),
                },
                "preset" => {
                    if preset.is_none() {
                        self.ignore(format!("{at}.{key}"));
                    }
                }
                "widgets" => self.read_widgets(at, value),
                name => match (bar_style::token(name), value.as_value()) {
                    (Some(tok), Some(v)) if bar_style::read_token(tok, &mut self.bar_style, v) => {}
                    _ => self.ignore(format!("{at}.{name}")),
                },
            }
        }
    }

    /// `[bar] widgets`: an array of inline tables (or of tables). A widget without a known
    /// `kind` is dropped and named; a field it cannot read is named and stepped over.
    fn read_widgets(&mut self, at: &str, item: &Item) {
        let tables: Vec<Option<&dyn TableLike>> = if let Some(arr) = item.as_array() {
            arr.iter().map(|v| v.as_inline_table().map(|t| t as &dyn TableLike)).collect()
        } else if let Some(arr) = item.as_array_of_tables() {
            arr.iter().map(|t| Some(t as &dyn TableLike)).collect()
        } else {
            return self.ignore(format!("{at}.widgets"));
        };
        let mut out = Vec::new();
        let mut bad = Vec::new();
        for (i, t) in tables.into_iter().enumerate() {
            let Some(t) = t else {
                bad.push(format!("{at}.widgets[{i}]"));
                continue;
            };
            let mut fields = Vec::new();
            if let Some(w) = crate::model::bar_widgets::read_widget(t, &mut fields) {
                out.push(w);
            }
            bad.extend(fields.into_iter().map(|f| format!("{at}.widgets[{i}].{f}")));
        }
        for b in bad {
            self.ignore(b);
        }
        self.bar_widgets = Some(out);
    }

    /// **The content-drag keys.** A number outside its range is named and stepped over,
    /// leaving the default - not clamped, like the animation knobs.
    fn read_content_drag(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            let d = &mut self.content_drag;
            let whole = |range: (f32, f32)| {
                value.as_integer().filter(|n| (range.0 as i64..=range.1 as i64).contains(n)).map(|n| n as u32)
            };
            let ok = match key {
                "shelf" | "keyboard" | "guess" => {
                    value.as_bool().map(|b| match key {
                        "shelf" => d.shelf = b,
                        "keyboard" => d.keyboard = b,
                        _ => d.guess = b,
                    })
                }
                // Retired: edge-dwell gave way to the edge scroll. An old file loads silently.
                "edge-dwell" => value.as_bool().map(|_| ()),
                "hold-ms" => whole(HOLD_MS).map(|n| d.hold_ms = n),
                "zoomed-view" | "arrows" | "zoom" | "overview" => Some(()), // retired keys: an old file loads silently
                _ => None,
            };
            if ok.is_none() {
                self.ignore(format!("{at}.{key}"));
            }
        }
    }

    /// **One edge-scroll table** (niri's `dnd-edge-*`): the band under `band_key`, `delay-ms`,
    /// `max-speed`. A bad value is named and keeps its default.
    fn read_edge(&mut self, at: &str, item: &Item, band_key: &str, mut e: Edge) -> Edge {
        let Some(t) = table_of(item) else {
            self.ignore(at.to_string());
            return e;
        };
        for (key, value) in t.iter() {
            let num = value.as_float().or_else(|| value.as_integer().map(|n| n as f64)).filter(|n| *n > 0.0);
            let ok = match key {
                k if k == band_key => num.map(|n| e.band = n),
                "delay-ms" => value.as_integer().filter(|n| *n >= 0).map(|n| e.delay_ms = n as u64),
                "max-speed" => num.map(|n| e.max_speed = n),
                _ => None,
            };
            if ok.is_none() {
                self.ignore(format!("{at}.{key}"));
            }
        }
        e
    }

    /// **`[[monitor]]`**: a monitor key and the corners that monitor answers to. An entry
    /// with no key asks for nothing.
    fn read_monitors(&mut self, at: &str, item: &Item) {
        let Some(list) = item.as_array_of_tables() else {
            return self.ignore(at.to_string());
        };
        for t in list.iter() {
            let (mut key, mut corners) = (None, None);
            for (k, value) in t.iter() {
                match (k, value.as_str()) {
                    ("key", Some(s)) => key = Some(s.trim().to_string()),
                    ("hot-corners", _) => match Corners::read(value) {
                        Some(c) => corners = Some(c),
                        None => self.ignore(format!("{at}.{k}")),
                    },
                    _ => self.ignore(format!("{at}.{k}")),
                }
            }
            match (key, corners) {
                (Some(key), Some(corners)) => self.monitors.push(MonitorCorners { key, corners }),
                (Some(_), None) => {}
                (None, _) => self.ignore(format!("{at} with no key")),
            }
        }
    }

    /// **The `[shelf]` keys**, refused like the content-drag ones: named, default kept.
    fn read_shelf(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            let d = &mut self.shelf;
            let whole = |range: (f32, f32)| {
                value.as_integer().filter(|n| (range.0 as i64..=range.1 as i64).contains(n)).map(|n| n as u32)
            };
            let ok = match key {
                "button" => value.as_str().and_then(ShelfButton::parse).map(|b| d.button = b),
                "open-on-hold" => value.as_bool().map(|b| d.open_on_hold = b),
                "clipboard-history" => value.as_bool().map(|b| d.clipboard_history = b),
                "columns" | "rows" => Some(()), // retired keys: an old file loads silently
                "clipboard-size" => whole(CLIPBOARD_SIZE).map(|n| d.clipboard_size = n),
                _ => None,
            };
            if ok.is_none() {
                self.ignore(format!("{at}.{key}"));
            }
        }
    }

    /// **The three movements**, one sub-table each, plus the accessibility switch that
    /// belongs to none of them.
    ///
    /// One section and not three, so the configurator's "one config section, one tab"
    /// invariant still holds with three movements on one tab. Both TOML spellings of a
    /// sub-table work (`[animations.strip]` and `strip = { ... }`), because
    /// [`table_of`] does not care which one was typed.
    ///
    /// A value outside its range is **reported and stepped over**, leaving the default,
    /// and is deliberately not clamped: clamping answers a number the user did not type
    /// and says nothing about the one they did. There is no range that has to be
    /// defended against, either - the mapping cannot produce an oscillation that never
    /// stops at any value, legal or not, so the range is a statement of what is useful
    /// rather than a guard on what is safe.
    fn read_animations(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            match key {
                "respect-system-animation-setting" => match value.as_bool() {
                    Some(b) => self.animations.respect_system = b,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "scale" => match number(value).filter(|n| in_range(*n, crate::model::frame_config::ANIM_SCALE)) {
                    Some(n) => self.animations.scale = n,
                    None => self.ignore(format!("{at}.{key}")),
                },
                "strip" | "workspace" | "overview" => {
                    let Some(section) = table_of(value) else {
                        self.ignore(format!("{at}.{key}"));
                        continue;
                    };
                    let mut movement = Animation::shipped();
                    let mut ignored = Vec::new();
                    for (k, v) in section.iter() {
                        match (k, number(v)) {
                            ("speed", Some(n)) if in_range(n, SPEED) => movement.speed = n,
                            ("bounce", Some(n)) if in_range(n, BOUNCE) => movement.bounce = n,
                            ("enabled", _) => match v.as_bool() {
                                Some(b) => movement.enabled = b,
                                None => ignored.push(format!("{at}.{key}.{k}")),
                            },
                            _ => ignored.push(format!("{at}.{key}.{k}")),
                        }
                    }
                    for k in ignored {
                        self.ignore(k);
                    }
                    *match key {
                        "strip" => &mut self.animations.strip,
                        "workspace" => &mut self.animations.workspace,
                        _ => &mut self.animations.overview,
                    } = movement;
                }
                other => self.ignore(format!("{at}.{other}")),
            }
        }
    }

    /// `[frame]`: a bad value keeps that key's default and is named; the rest is read.
    fn read_frame(&mut self, at: &str, item: &Item) {
        let Some(t) = table_of(item) else {
            return self.ignore(at.to_string());
        };
        for (key, value) in t.iter() {
            if let Some(ok) = self.read_old_frame_key(key, value) {
                if !ok {
                    self.ignore(format!("{at}.{key}"));
                }
            } else if !self.frame.read(key, value) {
                self.ignore(format!("{at}.{key}"));
            }
        }
    }

    /// **The override, applied line by line.** Rebinding one action moves that action
    /// and nothing else; every default the file did not mention stays exactly as
    /// [`Bindings::new`] left it.
    ///
    /// The names the file may use come from the **action list**, not from the rows of
    /// the table: a verb that ships with no default chord is nameable too, and the Alt
    /// convention leaves three of them unbound. What the table is asked for is only the
    /// spellings the verb already has, so that rebinding it takes them all away.
    pub fn apply_bindings(&self, bindings: &mut Bindings) -> Vec<Diagnostic> {
        bindings.mask_vk = self.mask_vk;
        let mut out = Vec::new();
        for (key, chord) in &self.binds {
            let Some(action) = parse_action(key) else {
                // The same funnel every ignored key goes through, and for the same
                // reason: a name that used to work says so and names its replacement,
                // a name that never worked can only say it means nothing here.
                let key = format!("bindings.{key}");
                out.push(match retired(&key) {
                    Some(replacement) => Diagnostic::ConfigRetired {
                        key,
                        replacement: replacement.to_string(),
                    },
                    None => Diagnostic::ConfigIgnored { key },
                });
                continue;
            };
            // One (verb, index) pair holds one chord, so every spelling it had goes.
            let had: Vec<Chord> = bindings
                .rows()
                .filter(|(_, a)| *a == action)
                .map(|(c, _)| c)
                .collect();
            for c in had {
                bindings.unbind(c);
            }
            if let Some(c) = chord {
                bindings.bind(*c, action);
            }
        }
        out
    }
}

/// **The left-hand side of a binding line**: a verb, and after a space the index it
/// takes, if it takes one - `focus-workspace 3`.
///
/// A pure function, and the only reader of the argument in the program. `None` for a
/// name this version has no verb for, for an index this verb does not take, and for an
/// index that is not a small counting number: all three are one thing to the user, and
/// the caller reports them as one.
pub fn parse_action(key: &str) -> Option<Action> {
    match key.trim().split_once(char::is_whitespace) {
        Some((name, index)) => Action::from_name(name, Some(index.trim().parse().ok()?)),
        None => Action::from_name(key.trim(), None),
    }
}

/// **Where every named workspace starts**, answered in config order: a name with a
/// `slot` on that slot of its monitor, a name without one on the first slot of its
/// monitor nobody claimed (`.scratch/workspace-slots/spec.md` D-1). Two names on one
/// slot leave it to the first and name the second (D-2).
///
/// `open-on-output` naming a monitor that is not there is not an error worth refusing
/// the workspace over: the workspace still exists, on the primary monitor, and the
/// diagnostic says which name went unanswered.
pub fn place_workspaces(
    workspaces: &[NamedWorkspace],
    outputs: &[Output],
) -> (Vec<(MonitorId, usize, String)>, Vec<Diagnostic>) {
    let mut out = Vec::new();
    let mut diagnostics = Vec::new();
    let Some(primary) = outputs
        .iter()
        .find(|o| o.primary)
        .or_else(|| outputs.first())
    else {
        return (out, diagnostics);
    };
    let mut monitors = Vec::with_capacity(workspaces.len());
    for ws in workspaces {
        let monitor = match &ws.output {
            None => primary.id,
            Some(name) => match outputs.iter().find(|o| matches_output(o, name)) {
                Some(o) => o.id,
                None => {
                    diagnostics.push(Diagnostic::ConfigIgnored {
                        key: format!(
                            "workspace \"{}\": open-on-output \"{name}\" is not a monitor here; \
                             starting on the primary",
                            ws.name
                        ),
                    });
                    primary.id
                }
            },
        };
        monitors.push(monitor);
    }
    // Two passes, because a slot the user chose outranks file order: every slotted name
    // is seated first, and only then do the unslotted ones take what is left.
    let mut seat: Vec<Option<usize>> = vec![None; workspaces.len()];
    let holder = |seat: &[Option<usize>], m: MonitorId, s: usize| {
        (0..seat.len()).find(|&j| monitors[j] == m && seat[j] == Some(s))
    };
    for (i, ws) in workspaces.iter().enumerate() {
        let Some(s) = ws.slot else { continue };
        match holder(&seat, monitors[i], s) {
            Some(j) => diagnostics.push(Diagnostic::ConfigIgnored {
                key: format!(
                    "workspace \"{}\": slot {} already carries \"{}\"",
                    ws.name,
                    s + 1,
                    workspaces[j].name
                ),
            }),
            None => seat[i] = Some(s),
        }
    }
    for (i, ws) in workspaces.iter().enumerate() {
        if ws.slot.is_none() {
            seat[i] = (0..).find(|&s| holder(&seat, monitors[i], s).is_none());
        }
    }
    for (i, ws) in workspaces.iter().enumerate() {
        if let Some(s) = seat[i] {
            out.push((monitors[i], s, ws.name.clone()));
        }
    }
    (out, diagnostics)
}

/// **The ten slots of one monitor, by the name each carries** - what a list of that
/// monitor's workspaces shows (`.scratch/workspace-slots/spec.md` D-4, D-5). `device` is
/// `None` for the primary. A monitor that is not connected still answers with the names
/// declared for it, placed as they will be when it is.
pub fn slot_names(
    workspaces: &[NamedWorkspace],
    outputs: &[Output],
    device: Option<&str>,
) -> Vec<Option<String>> {
    let mut outputs = outputs.to_vec();
    let target = match device.map(str::trim).filter(|d| !d.is_empty()) {
        None => outputs.iter().find(|o| o.primary).or(outputs.first()).map(|o| o.id),
        Some(d) => match outputs.iter().find(|o| matches_output(o, d)) {
            Some(o) => Some(o.id),
            None => {
                let away = MonitorId(u64::MAX);
                outputs.push(Output { name: d.to_string(), id: away, primary: false, key: None, label: None });
                Some(away)
            }
        },
    };
    let mut names = vec![None; SLOTS];
    for (m, s, name) in place_workspaces(workspaces, &outputs).0 {
        if Some(m) == target && s < SLOTS {
            names[s] = Some(name);
        }
    }
    names
}

/// **A slot as the file spells it** - a whole number `1..=10` - turned into the model's
/// 0-based index. `None` for anything else, which the caller names and steps over.
fn read_slot(value: &Item) -> Option<usize> {
    let n = value.as_integer()?;
    (1..=SLOTS as i64).contains(&n).then(|| n as usize - 1)
}

/// **The experimental toggle's whole arithmetic.** What a closed drag frame asked for,
/// when the frame was a border drag rather than a title-bar drag.
///
/// `None` when the size did not change - which is exactly what a move looks like, and
/// the one thing that tells the two gestures apart without a second event to listen
/// for. The answer is a column width and, when the height moved too, the window's
/// fixed share of the viewport.
pub fn native_resize(landed: Rect, asked: Rect, viewport_h: f64) -> Option<(f64, Option<f64>)> {
    let wider = (landed.w - asked.w).abs() > SIZE_EPS;
    let taller = (landed.h - asked.h).abs() > SIZE_EPS;
    if !wider && !taller {
        return None;
    }
    // A share is a fraction of the viewport's height and never a pixel count, so it
    // survives the workspace moving to a monitor of another height (CONTEXT.md).
    let share = (taller && viewport_h > 0.0).then(|| (landed.h / viewport_h).clamp(0.0, 1.0));
    Some((landed.w.max(1.0), share))
}

/// Does this monitor answer to that name - its Monitor key (exact, case-insensitive,
/// trimmed) or its device name?
///
/// The shell enumerates `\\.\DISPLAY1`, and in TOML that has to be typed with four
/// backslashes - so the bare `DISPLAY1` answers too. Nothing is guessed beyond
/// dropping that one prefix.
pub(crate) fn matches_output(output: &Output, asked: &str) -> bool {
    let asked = asked.trim();
    !asked.is_empty()
        && (output.name.eq_ignore_ascii_case(asked)
            || output
                .name
                .trim_start_matches(r"\\.\")
                .eq_ignore_ascii_case(asked)
            || output.key.as_deref().is_some_and(|k| same_key(k, asked)))
}

/// **The one Monitor-key compare**: exact, case-insensitive, trimmed on both sides.
pub(crate) fn same_key(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

// ------------------------------------------------------- retired keys, and the writer

/// **Every key that once had meaning and no longer does, with what to write instead.**
/// Full dotted paths, exactly as [`Config::ignore`] spells them.
///
/// Two lines, and both are the same retirement: `consume-window` and `expel-window`
/// meant "from the right" without saying so, and the four verbs that name their hand
/// replaced them. An append-only schema has exactly this one channel for saying "write
/// *that* instead", and the replacement each line names must be a key some reader above
/// actually answers to.
///
/// What is deliberately **not** here: an alias table. An alias would keep the retired key
/// working, which is exactly the migration append-only refuses - the user has to be told,
/// once, in their own file's vocabulary.
pub const RETIRED: &[(&str, &str)] = &[
    ("bindings.consume-window", "bindings.consume-window-from-right"),
    ("bindings.expel-window", "bindings.expel-window-to-right"),
];

/// The replacement for a retired key, or `None` for every key that never had a meaning
/// to lose. Pure, and the whole of what separates the two diagnostics.
pub fn retired(key: &str) -> Option<&'static str> {
    RETIRED
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, replacement)| *replacement)
}

/// **One key replaced, surgically** - a document and a key path and a value in, a
/// document out, and everything the user wrote around that value byte-identical.
///
/// The whole of the program's writing contract lives in this signature. It takes text
/// rather than a `Config` because a config value cannot say where in a file it belongs;
/// it returns text rather than writing, because a pure function is the only thing the
/// spec agreed to test here; and it returns `None` for a file that is not TOML, which is
/// how "writing must never destroy text that was never read" is enforced rather than
/// promised - there is no path through this function that produces output from input it
/// could not parse.
///
/// `value` is the value's own TOML source (`8`, `"#E0A020"`, `true`, `["1/3", "full"]`),
/// not a Rust value: the file's grammar is the only grammar, and a second one spelled in
/// types would be the per-key vocabulary the whole configurator was built without.
///
/// The decoration - the spaces around the `=`, the comment trailing the line - belongs to
/// the *old* value and is carried onto the new one. That is the whole of how a comment
/// survives an edit. A path whose parent is present but is not a table stops the write
/// with `None`; a path whose parent is missing has it created, because saving a key the
/// file never held is an addition and not a rewrite.
///
/// ponytail: parses the whole document per key, so a save of two dozen keys parses two
/// dozen times. The file is a few hundred bytes and a save is a button press; batching
/// goes in the day a config is big enough to notice.
pub fn write_key(text: &str, path: &str, value: &str) -> Option<String> {
    let mut doc = text.parse::<DocumentMut>().ok()?;
    let (leaf, parents) = split_path(path)?;
    let mut node: &mut dyn TableLike = doc.as_table_mut();
    for part in parents {
        // A table made on the way holds no header of its own until a key lands in it.
        node = node
            .entry(part)
            .or_insert_with(|| {
                let mut t = toml_edit::Table::new();
                t.set_implicit(true);
                Item::Table(t)
            })
            .as_table_like_mut()?;
    }
    set_value(node, leaf, value)?;
    Some(doc.to_string())
}

/// One value into one slot of one table, carrying the decoration across. Shared by
/// [`write_key`] and [`write_tables`] so that the two writers cannot drift on the one
/// thing they both exist to protect: the spaces before the `=` and the comment after the
/// value belong to the *old* line, and are worn by the new one.
fn set_value(node: &mut dyn TableLike, key: &str, value: &str) -> Option<()> {
    let mut value: toml_edit::Value = value.parse().ok()?;
    match node.get_mut(key).and_then(Item::as_value_mut) {
        Some(old) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        // A key the file never held, and a key whose slot holds a whole table rather
        // than a value - the second is replaced, because a `[layout]` where `gap` is
        // expected is not decoration to preserve, it is a different file.
        _ => {
            node.insert(key, Item::Value(value));
        }
    }
    Some(())
}

/// What a save has to say about **one key of one entry**, which is not the same question
/// as what value that key holds. Three answers, and the file reads differently for each.
#[derive(Clone, Debug, PartialEq)]
pub enum Written {
    /// This TOML source, whatever the file said before.
    Value(String),
    /// The section's own default, carried so that the key can be spelled if it needs to
    /// be. Written **only when the file already names the key** - so a line the user wrote
    /// keeps its place, its alignment and its comment, and a file that never mentioned the
    /// key does not grow it on a save that changed nothing.
    Default(String),
    /// Not set at all. The key is removed, because absence is its only spelling: a named
    /// workspace with no `open-on-output` is one the file does not say it about.
    Absent,
}

/// **One array of tables replaced entry by entry, matched on `name`.**
///
/// The companion to [`write_key`] for the sections a key path cannot reach.
/// `[[workspace]]`, `[[column]]` and `[[window-rule]]` are all arrays of tables, and
/// ticket `42` put all three outside the surgical write for the same reason: an array
/// entry has no path to a single value, only a position, and a position drifts the moment
/// an entry is added or removed.
///
/// Two of the three have something a position does not: a **`name`**, declared by the
/// user, unique in its section and the very word a rule addresses the entry by. That is
/// the grip ticket `42` looked for and did not find, and it is why this function can exist
/// for those two while `[[window-rule]]` - whose entries are told apart by their criteria
/// and nothing else - still cannot be written here and has `rules.toml` instead
/// (`look/33`).
///
/// So an entry the file already holds is **edited in place**: its comments, its alignment
/// and any key this version has no word for all survive, exactly as they do around a
/// scalar. An entry the file does not hold is appended. An entry the live value no longer
/// names is dropped, which is the only way "the user deleted this row" can be spelled -
/// and the one case that is *not* a deletion is an entry this version could not read at
/// all, which is kept, because writing may not destroy text that was never read.
///
/// `entries` are ordered as the file must show them, and each carries the keys this writer
/// owns with their values as **TOML source** - the same law [`write_key`] keeps, and the
/// reason [`spell_string`] exists.
///
/// Returns `None` on exactly the two refusals [`write_key`] already makes: text that is
/// not TOML, and a slot that is present but is not the shape being replaced.
pub fn write_tables(
    text: &str,
    section: &str,
    entries: &[Vec<(&str, Written)>],
) -> Option<String> {
    let mut doc = text.parse::<DocumentMut>().ok()?;
    let held = doc.as_table().contains_key(section);
    let mut old: Vec<toml_edit::Table> = match doc
        .get_mut(section)
        .and_then(Item::as_array_of_tables_mut)
    {
        Some(list) => std::mem::replace(list, toml_edit::ArrayOfTables::new())
            .into_iter()
            .collect(),
        // Present, and holding something else entirely: writing here would overwrite text
        // this program never read, which is the one thing the writer may not do.
        None if held => return None,
        None => Vec::new(),
    };
    // **No entry's position is ever touched, and that is the whole of the placement rule.**
    // A parsed table carries the position it was read at and the encoder orders the
    // document by that rather than by this array, so an entry the file already held stays
    // exactly where its author put it - which is what leaves a heading written *between*
    // two entries alone. `[[window-rule]]` standing in the middle of the `[[workspace]]`
    // blocks is legal TOML that both readers accept, and this writer promises not to move
    // it. A new entry carries no position and the encoder gives it the one it last wrote,
    // which is the entry above it: the end of the section, which is where it belongs.
    //
    // ponytail: an entry moved *within* the list would still come out in the file's own
    // order, because a position outranks the array. Nothing in the configurator can
    // reorder these rows - one is added, renamed, toggled or removed, never moved - so the
    // case cannot arise; the day a reorder control appears, the positions have to be
    // handed out by array index here instead of left alone.
    let mut fresh = toml_edit::ArrayOfTables::new();
    for entry in entries {
        let mut table = match entry_name(entry)
            .and_then(|name| old.iter().position(|t| declared_name(t) == Some(&*name)))
        {
            Some(i) => old.remove(i),
            None => toml_edit::Table::new(),
        };
        for (key, written) in entry {
            match written {
                Written::Value(v) => set_value(&mut table, key, v)?,
                Written::Default(v) if table.contains_key(key) => set_value(&mut table, key, v)?,
                Written::Default(_) => {}
                Written::Absent => {
                    table.remove(key);
                }
            }
        }
        fresh.push(table);
    }
    // **An entry this version never read is an entry it may not delete.** A block whose
    // `name` is missing or empty is not a declaration - the readers step over it, and it
    // reaches no live value - so it is not among `entries`, and dropping it would destroy a
    // person's text on the strength of a typo. Kept, and keeping its own position too, so
    // it stays at the point in the file where its author left it.
    for table in old.into_iter().filter(|t| declared_name(t).is_none()) {
        fresh.push(table);
    }
    // **A file that ends in comments keeps them at its end.** The text after the last key
    // belongs to no table at all, and the encoder writes it after everything - so a heading
    // appended here would slide in *above* it, and a comment its author wrote under
    // `[window]` would come to sit under `[[column]]`. Carried onto the first new entry
    // instead, which puts the heading below it where the file already had it.
    if !held {
        let trailing = doc.trailing().as_str().unwrap_or("").to_string();
        let comment = trailing.trim_end_matches(['\r', '\n']);
        if !comment.trim().is_empty() {
            if let Some(first) = fresh.get_mut(0) {
                let eol = if trailing.contains("\r\n") { "\r\n" } else { "\n" };
                first.decor_mut().set_prefix(format!("{comment}{eol}{eol}"));
                doc.set_trailing("");
            }
        }
    }
    match fresh.is_empty() {
        true => {
            doc.remove(section);
        }
        false => {
            doc.insert(section, Item::ArrayOfTables(fresh));
        }
    }
    Some(doc.to_string())
}

/// The `name` an entry of [`write_tables`] declares, unquoted - the identity two saves
/// match on. Read back out of the TOML source the caller wrote it as, so that the writer
/// and the file agree on what the name *is* rather than on how it was spelled.
fn entry_name(entry: &[(&str, Written)]) -> Option<String> {
    let raw = match &entry.iter().find(|(key, _)| *key == "name")?.1 {
        Written::Value(raw) | Written::Default(raw) => raw,
        Written::Absent => return None,
    };
    Some(raw.parse::<toml_edit::Value>().ok()?.as_str()?.to_string())
}

/// The `name` a table in the file declares, unquoted - and `None` for a block declaring
/// none, which is the same verdict the two readers reach when they step over an entry that
/// has no name and is therefore no declaration.
fn declared_name(table: &toml_edit::Table) -> Option<&str> {
    let name = table.get("name")?.as_str()?.trim();
    (!name.is_empty()).then_some(name)
}

/// **One string as its own TOML source**, escaped by the same library that will read it
/// back. Not a pair of quotes around the text: a monitor's device name is `\.\DISPLAY1`,
/// and quoting that by hand spells `\D`, which is not an escape TOML has - the file would
/// stop parsing and the whole config with it.
pub fn spell_string(s: &str) -> String {
    // `Value`'s own default decoration is a leading space, which belongs to the line
    // rather than to the value; the slot this lands in supplies its own.
    toml_edit::Value::from(s).to_string().trim().to_string()
}

/// Why the text is not TOML, as one line a person can act on; `None` when it is.
pub fn parse_error(text: &str) -> Option<String> {
    text.parse::<DocumentMut>().err().map(|e| {
        let first = e.to_string().lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        format!("{FILE} is not valid TOML: {first}")
    })
}

/// Whether the text is TOML at all. The one gate the whole write stands behind, asked
/// once by a save rather than key by key, so that "a file that does not parse is not
/// rewritten at all" is a single early return and not a property to be argued about.
pub fn parses(text: &str) -> bool {
    text.parse::<DocumentMut>().is_ok()
}

/// Whether the document already holds this path. The one question a save asks before it
/// decides to add a key: a value the user left at its default is written when the file
/// already names it and skipped when it does not, which is what keeps a three-line config
/// three lines long.
/// The key taken out, its table left in place. Text without it comes back as it was.
pub fn remove_key(text: &str, path: &str) -> Option<String> {
    if !holds_key(text, path) {
        return Some(text.to_string());
    }
    let mut doc = text.parse::<DocumentMut>().ok()?;
    let (leaf, parents) = split_path(path)?;
    let mut node: &mut dyn TableLike = doc.as_table_mut();
    for part in parents {
        node = node.get_mut(part)?.as_table_like_mut()?;
    }
    node.remove(leaf);
    Some(doc.to_string())
}

/// A table the file holds with nothing left in it, taken out; text without one comes back as it was.
pub fn remove_empty_table(text: &str, name: &str) -> Option<String> {
    let mut doc = text.parse::<DocumentMut>().ok()?;
    if !doc.get(name).and_then(Item::as_table_like).is_some_and(|t| t.is_empty()) {
        return Some(text.to_string());
    }
    // The comment above the header is the owner's text: it moves to what comes first now.
    let note = doc.get(name).and_then(Item::as_table).and_then(|t| t.decor().prefix()).and_then(|p| p.as_str()).unwrap_or("").to_string();
    doc.remove(name);
    if !note.trim().is_empty() && !place_note(doc.as_table_mut(), &note) {
        let trailing = doc.trailing().as_str().unwrap_or("").to_string();
        doc.set_trailing(format!("{trailing}{note}"));
    }
    Some(doc.to_string())
}

/// `note` put in front of the first table or key of `t`, into implicit tables too.
fn place_note(t: &mut toml_edit::Table, note: &str) -> bool {
    let put = |d: &mut toml_edit::Decor| {
        let old = d.prefix().and_then(|p| p.as_str()).unwrap_or("").to_string();
        d.set_prefix(format!("{note}{old}"));
    };
    for (mut key, item) in t.iter_mut() {
        match item {
            Item::Table(sub) if sub.is_implicit() => {
                if place_note(sub, note) {
                    return true;
                }
            }
            Item::Table(sub) => {
                put(sub.decor_mut());
                return true;
            }
            Item::Value(_) => {
                put(key.leaf_decor_mut());
                return true;
            }
            _ => {}
        }
    }
    false
}

pub fn holds_key(text: &str, path: &str) -> bool {
    let Ok(doc) = text.parse::<DocumentMut>() else {
        return false;
    };
    let Some((leaf, parents)) = split_path(path) else {
        return false;
    };
    let mut node: &dyn TableLike = doc.as_table();
    for part in parents {
        match node.get(part).and_then(Item::as_table_like) {
            Some(t) => node = t,
            None => return false,
        }
    }
    node.contains_key(leaf)
}

/// A dotted path as (last segment, the segments above it). `None` for an empty path or
/// one with an empty segment - neither names anything a file can hold.
fn split_path(path: &str) -> Option<(&str, Vec<&str>)> {
    let mut parts: Vec<&str> = path.split('.').collect();
    if parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let leaf = parts.pop()?;
    Some((leaf, parts))
}

// ------------------------------------------------------------------ the small parsers

/// Both spellings of a table: `[mouse]` and `mouse = { ... }`.
fn table_of(item: &Item) -> Option<&dyn TableLike> {
    item.as_table_like()
}

fn number(value: &Item) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|n| n as f64))
}

/// `"#RRGGBB"` and nothing else. Eight digits are **not** accepted: alpha belongs to the
/// window rather than to the colour, and silently dropping a channel the user typed
/// would be the one failure tolerance cannot catch.
pub(crate) fn parse_rgb(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

/// An animation knob's legal range, which the spring module owns because the mapping
/// does. Inclusive at both ends: the ends are useful values, not sentinels.
fn in_range(n: f64, range: (f32, f32)) -> bool {
    n >= range.0 as f64 && n <= range.1 as f64
}

fn fraction(n: f64) -> Option<DefaultWidth> {
    (n > 0.0 && n <= 1.0).then_some(DefaultWidth::Fraction(n))
}

/// The mouse `Mod` role. Anything outside the four is "no role", and that is the point
/// of naming it rather than rejecting it.
pub(crate) fn mod_bit(name: &str) -> Option<u32> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "win" | "super" | "meta" => WIN,
        "ctrl" | "control" => CTRL,
        "alt" => ALT,
        "shift" => SHIFT,
        "none" | "" => NO_MOD,
        _ => return None,
    })
}

/// The cycle's own vocabulary, plus a bare fraction. `"1/3"` and `"0.333"` are the
/// same thing said two ways, and both have to work: one is the preset's name and the
/// other is a number the user typed.
pub(crate) fn parse_width(text: &str) -> Option<DefaultWidth> {
    let t = text.trim().to_ascii_lowercase();
    Some(match t.as_str() {
        "1/3" | "one-third" | "third" => DefaultWidth::Preset(WidthPreset::OneThird),
        "1/2" | "half" => DefaultWidth::Preset(WidthPreset::Half),
        "2/3" | "two-thirds" => DefaultWidth::Preset(WidthPreset::TwoThirds),
        "1" | "1/1" | "full" => DefaultWidth::Preset(WidthPreset::Full),
        _ => {
            // `a/b` for anything not on the cycle, and a plain decimal.
            let n = match t.split_once('/') {
                Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
                None => t.parse::<f64>().ok()?,
            };
            return fraction(n);
        }
    })
}

/// `"1200x800"` and `"100,80"` - a rule's birth rectangle, one axis-separated integer
/// pair either way. Whitespace around either half is tolerated, exactly as every other
/// value in the file is trimmed before it is judged.
fn parse_pair(text: &str, sep: char) -> Option<(i32, i32)> {
    let (a, b) = text.split_once(sep)?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// **One full chord.** There is no modifier concept in the config: a chord is a
/// complete key combination, and `Win+Left` and `Win+Shift+Left` are two unrelated
/// rows (issue 02).
pub fn parse_chord(text: &str) -> Option<Chord> {
    let mut modifiers = 0u32;
    let mut vk = None;
    for part in text.split('+') {
        let p = part.trim().to_ascii_lowercase();
        if p.is_empty() {
            continue;
        }
        match p.as_str() {
            "win" | "super" | "meta" => modifiers |= WIN,
            "ctrl" | "control" => modifiers |= CTRL,
            "alt" => modifiers |= ALT,
            "shift" => modifiers |= SHIFT,
            // Two keys in one chord is not a chord this program can match: the hook
            // reports one key code and the modifiers held with it.
            _ if vk.is_some() => return None,
            other => vk = Some(vk_of(other)?),
        }
    }
    Some(Chord { vk: vk?, modifiers })
}

/// **The inverse of [`parse_chord`]**: one chord, written the way the config file writes
/// it (ticket 41).
///
/// It exists because the configurator's bindings tab has to *show* a person the chord an
/// action already carries, and until now the program could read that sentence and not
/// say it. The chord table is the only source of the pairing; the spelling had none.
///
/// Round-trips through [`parse_chord`] by construction: the modifier words and the key
/// names below are the ones that function accepts, and it lowercases what it is given,
/// so the capitalisation here is for the eye alone. A key this table has no word for is
/// spelled as the hexadecimal escape hatch `vk_of` already understands, which is why
/// there is no such thing as an unspellable chord.
pub fn spell_chord(c: Chord) -> String {
    let mut out = String::new();
    // Win, Ctrl, Alt, Shift, always in that order: two spellings of one chord would
    // read as two rows to a person comparing them.
    for (bit, name) in [(WIN, "Win"), (CTRL, "Ctrl"), (ALT, "Alt"), (SHIFT, "Shift")] {
        if c.modifiers & bit != 0 {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push_str(&key_name(c.vk));
    out
}

/// One key code as a word. The exact inverse of [`vk_of`]'s table, in the same order.
fn key_name(vk: u32) -> String {
    // A letter or a digit *is* its uppercase ASCII code in Windows' VK table, which is
    // the same sentence `vk_of` says in the other direction.
    if let Some(c) = char::from_u32(vk).filter(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
        return c.to_string();
    }
    if (0x70..=0x87).contains(&vk) {
        return format!("F{}", vk - 0x70 + 1);
    }
    match vk {
        0x25 => "Left",
        0x26 => "Up",
        0x27 => "Right",
        0x28 => "Down",
        0x20 => "Space",
        0x09 => "Tab",
        0x0D => "Enter",
        0x1B => "Esc",
        0x08 => "Backspace",
        0x2E => "Delete",
        0x2D => "Insert",
        0x24 => "Home",
        0x23 => "End",
        0x21 => "PageUp",
        0x22 => "PageDown",
        0xBC => "Comma",
        0xBE => "Period",
        0xBF => "Slash",
        0xBA => "Semicolon",
        0xDE => "Quote",
        0xC0 => "Grave",
        0xBD => "Minus",
        0xBB => "Equals",
        0xDB => "LBracket",
        0xDD => "RBracket",
        0xDC => "Backslash",
        // The escape hatch, spelled the way the file may type it back in.
        _ => return format!("0x{vk:02X}"),
    }
    .to_string()
}

/// A key name, as the OS's own number. The model may not `use windows::...`, so these
/// are spelled out - they are the OS's numbers, not ours.
fn vk_of(name: &str) -> Option<u32> {
    // The escape hatch for everything this table does not name, and the reason it does
    // not have to name everything: an OEM key on a keyboard nobody here owns.
    if let Some(hex) = name.strip_prefix("0x") {
        return u32::from_str_radix(hex, 16).ok().filter(|n| *n <= 0xFF);
    }
    let b = name.as_bytes();
    // A letter or a digit *is* its uppercase ASCII code in Windows' VK table.
    if b.len() == 1 && b[0].is_ascii_alphanumeric() {
        return Some(b[0].to_ascii_uppercase() as u32);
    }
    if let Some(n) = name.strip_prefix('f').and_then(|d| d.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x70 + n - 1);
        }
    }
    Some(match name {
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "space" => 0x20,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" | "ins" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "comma" => 0xBC,
        "period" | "dot" => 0xBE,
        "slash" => 0xBF,
        "semicolon" => 0xBA,
        "quote" | "apostrophe" => 0xDE,
        "grave" | "backtick" | "tilde" => 0xC0,
        "minus" | "dash" => 0xBD,
        "equals" | "equal" => 0xBB,
        "lbracket" => 0xDB,
        "rbracket" => 0xDD,
        "backslash" => 0xDC,
        _ => return None,
    })
}
