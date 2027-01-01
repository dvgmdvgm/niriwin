//! **The settings table** (`configurator-port/01`): every fact the configurator shows
//! about a setting - its card, label, note, control kind, slider bounds, choices, setter
//! and validation - declared once, here, below the Win32 line. The Slint window that draws
//! it (`crate::shell::config_ui`) is a projection of this table and owns none of it.
//!
//! * [`KEYS`] and the movement-by-knob product ([`MOVEMENTS`] x [`KNOBS`]) are the
//!   writable schema: [`edit`], [`value_of`], [`kind_of`], [`saved_keys`] and the surgical
//!   [`save`] are functions over them.
//! * [`entries`] is the walker: those keys **plus** the rows that are not config keys at
//!   all - the three preset axes, the named records, the Program rows and the contrast
//!   note - in card order, so nothing depends on walking one list and remembering the
//!   others (the inventory "trap", `research/02-inventory.md`).
//! * Presets ([`apply_preset`], [`detect_preset`], [`PresetUndo`]) and dirty tracking
//!   ([`Dirty`]) are pure state the window holds one of; no static lives here.
//!
//! * The Bindings rail ([`binding_lines`], [`filtered_bindings`], [`conflict_note`]) and
//!   the contrast note ([`contrast_lines`]) are pure functions here too
//!   (`configurator-port/02`).
//!
//! [`edit`] is the one edit door: `rule.*` ids are routed to
//! [`crate::model::rule_editor::edit`], where the rest of the Rules logic lives.

use std::collections::BTreeSet;
use std::sync::OnceLock;

use crate::model::config::{
    self, Animation, Animations, Config, DefaultWidth, Margin, NamedColumn, NamedWorkspace, Palette, Written,
};
use crate::model::actions::{self, Action};
use crate::model::events::Chord;
use crate::model::frame_config as fc;
use crate::model::automation;
use crate::model::tray_place;
use crate::model::input::{self, Bindings, Conflict};
use crate::model::rule_editor;
use crate::model::rules::{Field, Op, Rule};
use crate::model::spring::{tuning, Spring, BOUNCE, SPEED};
use crate::model::width::WidthPreset;
use crate::model::workspace::SLOTS;

/// What one act of the user changed. Consumed by [`edit`], which is the only reader.
/// Unchanged from ticket 41.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Flag(bool),
    Text(String),
    Chosen(&'static str),
    Selected(usize),
    Pressed,
    Bound { action: String, chord: String },
    Ruled { index: usize, inner: Box<Value> },
    /// **A rule's whole condition list, replacing whatever it held** (`spec.md` §6,
    /// ticket `28`): a list of rows rather than a patch to one field, because a
    /// condition row is not pinned to a field any more - adding, editing or removing one
    /// must never destroy a sibling, and a whole-list replace is how that promise is
    /// kept without inventing a second kind of edit for "one row of a list." Each tuple
    /// is (field, operator, negated, needle as written); a row whose needle is still
    /// empty is dropped before it ever reaches [`crate::model::rules::Criterion`], the same "empty
    /// names nothing to keep" rule a hand-typed field always obeyed.
    Conditions(Vec<(Field, Op, bool, String)>),
    /// A brand new rule, appended at the end of file order (`spec.md` §6, ticket `28`).
    /// Carries nothing: the shape is always the same empty rule, and the file grows by
    /// exactly one.
    NewRule,
    /// One rule gone, named by its index - the file shrinks by one.
    DeletedRule(usize),
    /// The one rule [`crate::model::rule_editor::RuleUndo`] was holding, put back at `index` -
    /// `spec.md` §6's one-level Undo, the second instance after the preset axes.
    RestoredRule { index: usize, rule: Rule },
    /// **The whole configuration, replaced** - Cancel, and nothing else
    /// (`niriwin-rules/spec.md` R-12). Every other variant names one key's new value;
    /// this one names the state to go back to, because "discard my unsaved edits" is not
    /// a statement about any single key and cannot be spelled as a sequence of them
    /// (a key edited from unset back to unset would have nothing to say).
    Whole(Box<Config>),
    /// **The whole named-workspace list, replaced** (`configurator-port/06`): records, not
    /// a spelled line, so a name may hold any character at all - a comma a hand-written
    /// file put there included - and survive an edit of its neighbour.
    Workspaces(Vec<NamedWorkspace>),
    /// The whole named-column list, replaced, for the same reason.
    Columns(Vec<NamedColumn>),
    /// **The bar's whole widget list, replaced** (ADR 0008): a drag, a switch or a field
    /// of one widget is a new list, the way a named record is.
    Widgets(Vec<crate::model::bar_widgets::Widget>),
    /// One widget-list edit (move, insert, remove, override, variant, reset), id
    /// [`crate::model::shell_config::WIDGETS`] (ADR 0012).
    Widget(crate::model::shell_config::WidgetEdit),
}

/// A slider's declared scale, stretched to hold a live value the file may legally have
/// written outside it - `gap = 200` against a scale that stops at 64, unchanged rather
/// than clamped. Never the other way: the scale grows, the value never shrinks to fit it.
pub fn contain_slider(declared: (f32, f32), live: f32) -> (f32, f32) {
    (declared.0.min(live), declared.1.max(live))
}

/// A list a value is chosen from, with the live value **kept** even when it names nothing
/// declared - appended in file order, marked so the drawing can say "unfamiliar" rather
/// than pretend it belongs. Pure and called fresh on every draw, which is what makes
/// "survives an edit of a neighbouring field" true by construction: there is no saved flag
/// to go stale, only this function re-run on the value as it stands right now.
pub fn contain_choice(declared: &[String], live: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = declared.iter().map(|d| (d.clone(), false)).collect();
    if !live.trim().is_empty() && !declared.iter().any(|d| config::same_key(d, live)) {
        out.push((live.to_string(), true));
    }
    out
}

/// The word a chip or a segment shows for one preset - the same vocabulary
/// [`spell_cycle`] and the segmented control's own options already spell.
pub fn width_word(p: WidthPreset) -> &'static str {
    match p {
        WidthPreset::OneThird => "1/3",
        WidthPreset::Half => "1/2",
        WidthPreset::TwoThirds => "2/3",
        WidthPreset::Full => "full",
    }
}

/// The slot a label names, 0-based: the number it starts with. `None` for anything that
/// does not start with one of the ten - a bare workspace name, or empty text.
pub fn label_slot(label: &str) -> Option<usize> {
    let digits: String = label.trim().chars().take_while(char::is_ascii_digit).collect();
    let n: usize = digits.parse().ok()?;
    (1..=SLOTS).contains(&n).then(|| n - 1)
}

// ------------------------------------------------------------------------ the key table
//
// Unchanged from ticket 41 in every respect but two: `tab` is `card` (a Settings card
// rather than one of seven top-level tabs), and every key carries a `note` - the row's
// second line (`spec.md` §4).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Pixels,
    Number,
    Colour,
    Choice(&'static [&'static str]),
    Line,
    /// A whole number on a slider, with the unit named after it.
    Whole(&'static str),
}

impl Kind {
    /// The words a choice offers, in order - empty for every other kind.
    pub fn choices(self) -> &'static [&'static str] {
        match self {
            Kind::Choice(names) => names,
            _ => &[],
        }
    }

    /// **How many decimals a slider of this kind shows and writes**: whole pixels, or a
    /// ratio to one decimal. [`Kind::spell_slid`] rounds by the same answer.
    pub fn decimals(self) -> i32 {
        match self {
            Kind::Pixels | Kind::Whole(_) => 0,
            _ => 1,
        }
    }

    /// The unit a slider of this kind names after its value.
    pub fn unit(self) -> &'static str {
        match self {
            Kind::Pixels => "px",
            Kind::Whole(unit) => unit,
            _ => "",
        }
    }

    /// A slider's value as the key's setter reads it, rounded to [`Kind::decimals`].
    pub fn spell_slid(self, v: f32) -> String {
        match self.decimals() {
            0 => (v.round() as i64).to_string(),
            _ => ((f64::from(v) * 10.0).round() / 10.0).to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    Flag(bool),
    Num(f64),
    Rgb(u32),
    Word(&'static str),
    Own { shown: String, spelled: String },
}

impl Val {
    pub fn shown(&self) -> String {
        match self {
            Val::Flag(b) => format!("{b}"),
            Val::Num(n) => format!("{n}"),
            Val::Rgb(c) => format!("#{c:06X}"),
            Val::Word(w) => (*w).to_string(),
            Val::Own { shown, .. } => shown.clone(),
        }
    }

    pub fn spelled(&self) -> String {
        match self {
            Val::Flag(b) => format!("{b}"),
            Val::Num(n) => format!("{n}"),
            Val::Rgb(c) => spell_rgb(*c),
            Val::Word(w) => config::spell_string(w),
            Val::Own { spelled, .. } => spelled.clone(),
        }
    }
}

struct Key {
    id: &'static str,
    /// The Settings card this key is drawn on.
    card: &'static str,
    label: &'static str,
    note: &'static str,
    kind: Kind,
    /// A slider's declared scale ([`slider_bounds`]); [`UNSCALED`] for a key drawn as none.
    scale: (f32, f32),
    get: fn(&Config) -> Val,
    set: fn(&mut Config, &Value) -> bool,
}

/// The scale a key carries when it is not drawn as a slider - and the answer for an id no
/// key or knob owns.
const UNSCALED: (f32, f32) = (0.0, 100.0);

/// One `[frame]` switch as a row of [`KEYS`].
macro_rules! frame_switch {
    ($name:literal, $card:expr, $label:literal, $note:literal, $field:ident) => {
        Key {
            id: concat!("frame.", $name),
            card: $card,
            label: $label,
            note: $note,
            kind: Kind::Switch,
            scale: UNSCALED,
            get: |c| Val::Flag(c.frame.$field),
            set: |c, v| flag(v, &mut c.frame.$field),
        }
    };
}

/// One `[frame]` number as a row of [`KEYS`]: whole pixels or a ratio, inside its range.
macro_rules! frame_number {
    ($name:literal, $card:expr, $label:literal, $note:literal, $field:ident, $kind:ident, $range:expr) => {
        Key {
            id: concat!("frame.", $name),
            card: $card,
            label: $label,
            note: $note,
            kind: Kind::$kind,
            scale: $range,
            get: |c| Val::Num(c.frame.$field),
            set: |c, v| ranged(v, Kind::$kind, $range).map(|n| c.frame.$field = n).is_some(),
        }
    };
}

/// One tray list (`[frame]`, `crate::model::tray_place`) as a row of [`KEYS`]: shown as a
/// comma-joined line, written as an array of names.
/// A list as its line shows it and as the file spells it.
fn own_list(list: &[String]) -> Val {
    Val::Own { shown: list.join(", "), spelled: format!("[{}]", list.iter().map(|n| config::spell_string(n)).collect::<Vec<_>>().join(", ")) }
}

macro_rules! hours {
    ($name:literal, $label:literal, $note:literal, $field:ident) => {
        Key {
            id: concat!("frame.", $name),
            card: BY_ITSELF,
            label: $label,
            note: $note,
            kind: Kind::Line,
            scale: UNSCALED,
            get: |c| {
                let s = c.frame.rules.$field.spelled();
                Val::Own { spelled: config::spell_string(&s), shown: s }
            },
            set: |c, v| typed(v).and_then(|t| automation::Hours::parse(&t)).map(|h| c.frame.rules.$field = h).is_some(),
        }
    };
}

macro_rules! power {
    ($name:literal, $label:literal, $note:literal, $field:ident) => {
        Key {
            id: concat!("frame.", $name),
            card: BY_ITSELF,
            label: $label,
            note: $note,
            kind: Kind::Choice(&automation::MODES),
            scale: UNSCALED,
            get: |c| Val::Word(automation::mode_word(c.frame.rules.$field)),
            set: |c, v| chosen(v).and_then(automation::mode).map(|m| c.frame.rules.$field = m).is_some(),
        }
    };
}

macro_rules! tray_list {
    ($name:literal, $label:literal, $note:literal, $field:ident) => {
        Key {
            id: concat!("frame.", $name),
            card: TRAY,
            label: $label,
            note: $note,
            kind: Kind::Line,
            scale: UNSCALED,
            get: |c| Val::Own {
                shown: tray_place::join(&c.frame.tray.$field),
                spelled: format!(
                    "[{}]",
                    c.frame.tray.$field.iter().map(|n| config::spell_string(n)).collect::<Vec<_>>().join(", ")
                ),
            },
            set: |c, v| typed(v).map(|t| c.frame.tray.$field = tray_place::split(&t)).is_some(),
        }
    };
}

const KEYS: &[Key] = &[
    Key {
        id: "mouse.mod",
        card: MOUSE,
        label: "Mouse modifier",
        note: "Held while dragging or resizing a window with the mouse.",
        kind: Kind::Choice(&MOD_NAMES),
        scale: UNSCALED,
        get: |c| {
            Val::Word(
                MOD_NAMES
                    .iter()
                    .copied()
                    .find(|n| config::mod_bit(n) == Some(c.mouse_mod))
                    .unwrap_or(MOD_NAMES[0]),
            )
        },
        set: |c, v| match v {
            Value::Chosen(name) => config::mod_bit(name).map(|b| c.mouse_mod = b).is_some(),
            _ => false,
        },
    },
    Key {
        id: "mouse.px-per-unit",
        card: MOUSE,
        label: "Pixels per scroll unit",
        note: "How far one notch of the wheel moves the strip.",
        kind: Kind::Number,
        scale: (0.1, 5.0),
        get: |c| Val::Num(c.px_per_unit),
        set: |c, v| match number(v) {
            Some(n) if n > 0.0 => {
                c.px_per_unit = n;
                true
            }
            _ => false,
        },
    },
    Key {
        id: "keyboard.keytip-alphabet",
        card: KEYBOARD,
        label: "KeyTip letters",
        note: "The letters KeyTips are spelled with, most comfortable first.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| Val::Own {
            shown: c.keytip_alphabet.clone(),
            spelled: config::spell_string(&c.keytip_alphabet),
        },
        set: |c, v| match v {
            Value::Text(t) if crate::model::keytip::alphabet(t.trim()).is_some() => {
                c.keytip_alphabet = t.trim().to_string();
                true
            }
            _ => false,
        },
    },
    Key {
        id: "keyboard.chord-sheet",
        card: KEYBOARD,
        label: "Show the chord sheet",
        note: "Hold a modifier and the keys it leads to appear on screen.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.chord_sheet),
        set: |c, v| flag(v, &mut c.chord_sheet),
    },
    Key {
        id: "keyboard.mask-vk",
        card: KEYBOARD,
        label: "Masking key",
        note: "Press a spare key NiriWin can hold to swallow a chord's own key.",
        kind: Kind::Number,
        scale: UNSCALED,
        get: |c| Val::Num(c.mask_vk as f64),
        set: |c, v| match number(v) {
            Some(n) if (0.0..=255.0).contains(&n) => {
                c.mask_vk = n as u32;
                true
            }
            _ => false,
        },
    },
    Key {
        id: "experimental.native-resize",
        card: MOUSE,
        label: "Native frame resize",
        note: "Resize through the window's own frame instead of NiriWin's.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.native_resize),
        set: |c, v| flag(v, &mut c.native_resize),
    },
    Key {
        id: "layout.gap",
        card: STRIP,
        label: "Gap between columns",
        note: "Space between two columns of the strip, in logical pixels.",
        kind: Kind::Pixels,
        scale: (0.0, 64.0),
        get: |c| Val::Num(c.gap),
        set: |c, v| whole(v).map(|n| c.gap = n).is_some(),
    },
    Key {
        id: "layout.margin-left",
        card: STRIP,
        label: "Left margin",
        note: "Space kept clear left of the strip: how far the left neighbour peeks.",
        kind: Kind::Pixels,
        scale: (0.0, 64.0),
        get: |c| Val::Num(c.margin.left),
        set: |c, v| whole(v).map(|n| c.margin.left = n).is_some(),
    },
    Key {
        id: "layout.margin-right",
        card: STRIP,
        label: "Right margin",
        note: "Space kept clear right of the strip: how far the right neighbour peeks.",
        kind: Kind::Pixels,
        scale: (0.0, 64.0),
        get: |c| Val::Num(c.margin.right),
        set: |c, v| whole(v).map(|n| c.margin.right = n).is_some(),
    },
    Key {
        id: "layout.margin-top",
        card: STRIP,
        label: "Top margin",
        note: "Space kept clear above the strip.",
        kind: Kind::Pixels,
        scale: (0.0, 64.0),
        get: |c| Val::Num(c.margin.top),
        set: |c, v| whole(v).map(|n| c.margin.top = n).is_some(),
    },
    Key {
        id: "layout.margin-bottom",
        card: STRIP,
        label: "Bottom margin",
        note: "Space kept clear below the strip.",
        kind: Kind::Pixels,
        scale: (0.0, 64.0),
        get: |c| Val::Num(c.margin.bottom),
        set: |c, v| whole(v).map(|n| c.margin.bottom = n).is_some(),
    },
    Key {
        id: "layout.center-focused-column",
        card: STRIP,
        label: "Center the focused column",
        note: "never scrolls only as far as shows it; always centres it; on-overflow centres it when it and the column you came from do not fit together.",
        kind: Kind::Choice(&config::CENTER_FOCUSED),
        scale: UNSCALED,
        get: |c| Val::Word(c.center_focused_column.word()),
        set: |c, v| match v {
            Value::Chosen(name) => config::CenterFocusedColumn::parse(name).map(|m| c.center_focused_column = m).is_some(),
            _ => false,
        },
    },
    Key {
        id: "layout.overview-zoom",
        card: OVERVIEW,
        label: "Overview zoom",
        note: "How small overview draws a workspace when it opens.",
        kind: Kind::Whole("%"),
        scale: config::OVERVIEW_ZOOM,
        get: |c| Val::Num(f64::from(c.overview_zoom)),
        set: |c, v| whole_in(v, config::OVERVIEW_ZOOM).map(|n| c.overview_zoom = n).is_some(),
    },
    Key {
        id: "layout.overview-left-drag",
        card: OVERVIEW_MOUSE,
        label: "Left-drag on empty space",
        note: "ours pans the picture along one axis; niri does not pan, and a click closes overview on that workspace.",
        kind: Kind::Choice(&config::LEFT_DRAGS),
        scale: UNSCALED,
        get: |c| Val::Word(c.overview_left_drag.word()),
        set: |c, v| match v {
            Value::Chosen(name) => config::LeftDrag::parse(name).map(|b| c.overview_left_drag = b).is_some(),
            _ => false,
        },
    },
    Key {
        id: "layout.overview-shift-wheel",
        card: OVERVIEW_MOUSE,
        label: "Shift and wheel",
        note: "focus moves to the neighbouring column (niri); carry takes the column to another workspace.",
        kind: Kind::Choice(&config::SHIFT_WHEELS),
        scale: UNSCALED,
        get: |c| Val::Word(c.overview_shift_wheel.word()),
        set: |c, v| match v {
            Value::Chosen(name) => config::ShiftWheel::parse(name).map(|b| c.overview_shift_wheel = b).is_some(),
            _ => false,
        },
    },
    Key {
        id: "layout.overview-load-hold",
        card: OVERVIEW_MOUSE,
        label: "Holding a load over a tile",
        note: "ring shows our ring and three blinks; niri lands after a plain 750 ms with no indicator.",
        kind: Kind::Choice(&config::LOAD_HOLDS),
        scale: UNSCALED,
        get: |c| Val::Word(c.overview_load_hold.word()),
        set: |c, v| match v {
            Value::Chosen(name) => config::LoadHold::parse(name).map(|b| c.overview_load_hold = b).is_some(),
            _ => false,
        },
    },
    Key {
        id: "layout.floating-width",
        card: FLOATING,
        label: "Floating window width",
        note: "The width a resizable window takes when floated; fixed-size windows keep theirs.",
        kind: Kind::Pixels,
        scale: (200.0, 3840.0),
        get: |c| Val::Num(c.floating_width),
        set: |c, v| whole(v).filter(|n| *n > 0.0).map(|n| c.floating_width = n).is_some(),
    },
    Key {
        id: "layout.floating-height",
        card: FLOATING,
        label: "Floating window height",
        note: "The height a resizable window takes when floated.",
        kind: Kind::Pixels,
        scale: (150.0, 2160.0),
        get: |c| Val::Num(c.floating_height),
        set: |c, v| whole(v).filter(|n| *n > 0.0).map(|n| c.floating_height = n).is_some(),
    },
    Key {
        id: "layout.stay-on-empty-workspace",
        card: WORKSPACES,
        label: "Stay on an emptied workspace",
        note: "Closing a workspace's last window keeps you there, as niri does, instead of following Windows to a window on another workspace.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.stay_on_empty_workspace),
        set: |c, v| flag(v, &mut c.stay_on_empty_workspace),
    },
    Key {
        id: "layout.open-on-pointer-monitor",
        card: WORKSPACES,
        label: "Open new windows under the pointer",
        note: "A new window opens on the monitor the pointer is on, so a program started from a menu on the second screen appears there. A rule's workspace slot with no monitor of its own follows the pointer too. Off: focus decides, and such a slot is the primary's.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.open_on_pointer_monitor),
        set: |c, v| flag(v, &mut c.open_on_pointer_monitor),
    },
    Key {
        id: "window.default-width",
        card: COLUMNS,
        label: "Default window width",
        note: "The width a newly placed window opens at.",
        kind: Kind::Choice(&WIDTHS),
        scale: UNSCALED,
        get: |c| match c.default_width {
            DefaultWidth::Fraction(f) => {
                let n = format!("{f}");
                Val::Own { shown: n.clone(), spelled: n }
            }
            preset => Val::Word(
                WIDTHS.iter().copied().find(|s| config::parse_width(s) == Some(preset)).unwrap_or(WIDTHS[0]),
            ),
        },
        set: |c, v| match v {
            Value::Chosen(w) => config::parse_width(w).map(|w| c.default_width = w).is_some(),
            _ => false,
        },
    },
    Key {
        id: "window.width-cycle",
        card: COLUMNS,
        label: "Width cycle",
        note: "The widths a repeated width-cycle key steps through.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| Val::Own {
            shown: spell_cycle(&c.width_cycle),
            spelled: format!(
                "[{}]",
                c.width_cycle.iter().map(|p| config::spell_string(&spell_width(DefaultWidth::Preset(*p)))).collect::<Vec<_>>().join(", ")
            ),
        },
        set: |c, v| match v {
            Value::Text(t) => read_cycle(t).map(|cycle| c.width_cycle = cycle).is_some(),
            _ => false,
        },
    },
    Key {
        id: "window.full-width-when-alone",
        card: COLUMNS,
        label: "Lone column fills the strip",
        note: "A workspace's only column takes the whole width until a second one appears.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.full_width_when_alone),
        set: |c, v| flag(v, &mut c.full_width_when_alone),
    },
    Key {
        id: "appearance.background",
        card: COLOURS,
        label: "Background",
        note: "The page behind every card and column.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.palette.background),
        set: |c, v| rgb_of(v).map(|x| c.palette.background = x).is_some(),
    },
    Key {
        id: "appearance.foreground",
        card: COLOURS,
        label: "Foreground",
        note: "Ordinary text and line work.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.palette.foreground),
        set: |c, v| rgb_of(v).map(|x| c.palette.foreground = x).is_some(),
    },
    Key {
        id: "appearance.accent",
        card: COLOURS,
        label: "Accent",
        note: "What is chosen right now: the focus ring, the active tab, the current workspace.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.palette.accent),
        set: |c, v| rgb_of(v).map(|x| c.palette.accent = x).is_some(),
    },
    Key {
        id: "appearance.muted",
        card: COLOURS,
        label: "Muted",
        note: "Present but not active - a sunken layer, an inactive tab.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.palette.muted),
        set: |c, v| rgb_of(v).map(|x| c.palette.muted = x).is_some(),
    },
    Key {
        id: "appearance.alarm",
        card: COLOURS,
        label: "Alarm",
        note: "A state you did not ask for - today, deafness.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.palette.alarm),
        set: |c, v| rgb_of(v).map(|x| c.palette.alarm = x).is_some(),
    },
    Key {
        id: "appearance.follow-wallpaper",
        card: COLOURS,
        label: "Follow the wallpaper",
        note: "Re-make the five colours from the desktop picture whenever it changes.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.follow_wallpaper),
        set: |c, v| flag(v, &mut c.follow_wallpaper),
    },
    Key {
        id: "appearance.ring",
        card: FOCUS,
        label: "Focus ring thickness",
        note: "Zero turns the ring off; there is no separate switch.",
        kind: Kind::Pixels,
        scale: (0.0, 16.0),
        get: |c| Val::Num(c.ring),
        set: |c, v| whole(v).map(|n| c.ring = n).is_some(),
    },
    Key {
        id: "appearance.floating-ring",
        card: FOCUS,
        label: "Floating focus ring",
        note: "The focus ring's colour around a floating window; a column's ring wears the accent.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.floating_ring),
        set: |c, v| rgb_of(v).map(|x| c.floating_ring = x).is_some(),
    },
    Key {
        id: "appearance.sticky-ring",
        card: FOCUS,
        label: "Sticky focus ring",
        note: "The focus ring's colour around a sticky float, one that follows every workspace.",
        kind: Kind::Colour,
        scale: UNSCALED,
        get: |c| Val::Rgb(c.sticky_ring),
        set: |c, v| rgb_of(v).map(|x| c.sticky_ring = x).is_some(),
    },
    Key {
        id: "window.active-opacity",
        card: OPACITY,
        label: "Focused window",
        note: "The window you are working in. 100 % leaves it exactly as it is. Each shell keeps its own.",
        kind: Kind::Whole("%"),
        scale: (config::OPACITY.0 as f32, config::OPACITY.1 as f32),
        get: |c| Val::Num(f64::from(c.opacity().0)),
        set: |c, v| whole_in(v, (config::OPACITY.0 as f32, config::OPACITY.1 as f32)).map(|n| c.set_opacity(0, n as u8)).is_some(),
    },
    Key {
        id: "window.inactive-opacity",
        card: OPACITY,
        label: "Other windows",
        note: "Every other window NiriWin arranges. Each shell keeps its own: Glass is seen through, Stickers are not.",
        kind: Kind::Whole("%"),
        scale: (config::OPACITY.0 as f32, config::OPACITY.1 as f32),
        get: |c| Val::Num(f64::from(c.opacity().1)),
        set: |c, v| whole_in(v, (config::OPACITY.0 as f32, config::OPACITY.1 as f32)).map(|n| c.set_opacity(1, n as u8)).is_some(),
    },
    Key {
        id: "appearance.tab-strip",
        card: CHROME,
        label: "Tab strip height",
        note: "Space reserved above a tabbed column for its own strip.",
        kind: Kind::Pixels,
        scale: (0.0, 48.0),
        get: |c| Val::Num(c.tab_strip),
        set: |c, v| whole(v).map(|n| c.tab_strip = n).is_some(),
    },
    Key {
        id: "window.corners",
        card: CHROME,
        label: "Window corners",
        note: "The corner shape of every window on Windows 11; a rule can give one program another.",
        kind: Kind::Choice(&CORNERS),
        scale: UNSCALED,
        get: |c| Val::Word(c.corners.word()),
        set: |c, v| match v {
            Value::Chosen(w) => config::CornerShape::parse(w).map(|s| c.corners = s).is_some(),
            _ => false,
        },
    },
    Key {
        id: "hot-corners.top-left",
        card: HOT_CORNERS,
        label: "Hot corner: top left",
        note: "Push the pointer into this corner to open or close overview.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.hot_corners.has(0)),
        set: |c, v| corner(v, &mut c.hot_corners, 0),
    },
    Key {
        id: "hot-corners.top-right",
        card: HOT_CORNERS,
        label: "Hot corner: top right",
        note: "Push the pointer into this corner to open or close overview.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.hot_corners.has(1)),
        set: |c, v| corner(v, &mut c.hot_corners, 1),
    },
    Key {
        id: "hot-corners.bottom-left",
        card: HOT_CORNERS,
        label: "Hot corner: bottom left",
        note: "Push the pointer into this corner to open or close overview.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.hot_corners.has(2)),
        set: |c, v| corner(v, &mut c.hot_corners, 2),
    },
    Key {
        id: "hot-corners.bottom-right",
        card: HOT_CORNERS,
        label: "Hot corner: bottom right",
        note: "Push the pointer into this corner to open or close overview.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.hot_corners.has(3)),
        set: |c, v| corner(v, &mut c.hot_corners, 3),
    },
    Key {
        id: "hot-corner-effects.ripple",
        card: CORNER_EFFECTS,
        label: "Corner effect: bloom ripple",
        note: "Glowing rings spread out of the corner.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.corner_effects.has(0)),
        set: |c, v| corner_effect(v, &mut c.corner_effects, 0),
    },
    Key {
        id: "hot-corner-effects.glow",
        card: CORNER_EFFECTS,
        label: "Corner effect: corner glow",
        note: "A soft bloom swells in the corner and fades.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.corner_effects.has(1)),
        set: |c, v| corner_effect(v, &mut c.corner_effects, 1),
    },
    Key {
        id: "hot-corner-effects.sweep",
        card: CORNER_EFFECTS,
        label: "Corner effect: edge sweep",
        note: "Light runs from the corner along both screen edges.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.corner_effects.has(2)),
        set: |c, v| corner_effect(v, &mut c.corner_effects, 2),
    },
    Key {
        id: "hot-corner-effects.arc",
        card: CORNER_EFFECTS,
        label: "Corner effect: charging arc",
        note: "A quarter ring fills at the corner and flashes.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.corner_effects.has(3)),
        set: |c, v| corner_effect(v, &mut c.corner_effects, 3),
    },
    Key {
        id: "hot-corner-effects.sparks",
        card: CORNER_EFFECTS,
        label: "Corner effect: sparks",
        note: "A short fan of sparks flies out of the corner.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.corner_effects.has(4)),
        set: |c, v| corner_effect(v, &mut c.corner_effects, 4),
    },
    Key {
        id: "hot-corner-effects.wash",
        card: CORNER_EFFECTS,
        label: "Corner effect: colour wash",
        note: "An accent tint spreads from the corner over the screen.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.corner_effects.has(5)),
        set: |c, v| corner_effect(v, &mut c.corner_effects, 5),
    },
    Key {
        id: "content-drag.keyboard",
        card: CONTENT_DRAG,
        label: "Keyboard",
        note: "The strip's keyboard verbs keep working during a content drag.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.content_drag.keyboard),
        set: |c, v| flag(v, &mut c.content_drag.keyboard),
    },
    Key {
        id: "content-drag.guess",
        card: CONTENT_DRAG,
        label: "Guess a carried load",
        note: "Treat any button held and moved 8 px as a load, so edge scroll works for it. May misfire while selecting or drawing.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.content_drag.guess),
        set: |c, v| flag(v, &mut c.content_drag.guess),
    },
    Key {
        id: "content-drag.hold-ms",
        card: CONTENT_DRAG,
        label: "Hold time",
        note: "How long a load is held over a target before it acts.",
        kind: Kind::Whole("ms"),
        scale: config::HOLD_MS,
        get: |c| Val::Num(f64::from(c.content_drag.hold_ms)),
        set: |c, v| whole_in(v, config::HOLD_MS).map(|n| c.content_drag.hold_ms = n).is_some(),
    },
    Key {
        id: "content-drag.shelf",
        card: SHELF,
        label: "Use the shelf",
        note: "Drop a load on the bar to set it aside and carry it out later.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.content_drag.shelf),
        set: |c, v| flag(v, &mut c.content_drag.shelf),
    },
    Key {
        id: "shelf.button",
        card: SHELF,
        label: "Shelf button",
        note: "Where the Shelf button sits on the bar.",
        kind: Kind::Choice(&config::SHELF_BUTTONS),
        scale: UNSCALED,
        get: |c| Val::Word(c.shelf.button.word()),
        set: |c, v| match v {
            Value::Chosen(name) => config::ShelfButton::parse(name).map(|b| c.shelf.button = b).is_some(),
            _ => false,
        },
    },
    Key {
        id: "shelf.open-on-hold",
        card: SHELF,
        label: "Open on hold",
        note: "Hold a load over the Shelf zone to open the panel.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.shelf.open_on_hold),
        set: |c, v| flag(v, &mut c.shelf.open_on_hold),
    },
    Key {
        id: "shelf.clipboard-history",
        card: SHELF,
        label: "Clipboard history",
        note: "Keeps what you copy on the panel's Clipboard tab. Entries live in memory only; private entries are skipped.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.shelf.clipboard_history),
        set: |c, v| flag(v, &mut c.shelf.clipboard_history),
    },
    Key {
        id: "shelf.clipboard-size",
        card: SHELF,
        label: "History size",
        note: "How many clipboard entries are kept; the oldest go first.",
        kind: Kind::Whole("entries"),
        scale: config::CLIPBOARD_SIZE,
        get: |c| Val::Num(f64::from(c.shelf.clipboard_size)),
        set: |c, v| whole_in(v, config::CLIPBOARD_SIZE).map(|n| c.shelf.clipboard_size = n).is_some(),
    },
    Key {
        id: "animations.respect-system-animation-setting",
        card: MOTION_SYSTEM,
        label: "Respect the system animation setting",
        note: "Switch every movement off when Windows says to reduce motion.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.animations.respect_system),
        set: |c, v| flag(v, &mut c.animations.respect_system),
    },
    Key {
        id: "animations.scale",
        card: MOTION_SYSTEM,
        label: "Animation scale",
        note: "Stretches every animation: 0 turns them off, 2 makes them twice as long.",
        kind: Kind::Number,
        scale: fc::ANIM_SCALE,
        get: |c| Val::Num(c.animations.scale),
        set: |c, v| ranged(v, Kind::Number, fc::ANIM_SCALE).map(|n| c.animations.scale = n).is_some(),
    },
    // ---- the Shell section (`.scratch/caelestia-shell/spec.md`): `[shell]` and `[frame]`
    Key {
        id: "frame.skin",
        card: SHELL,
        label: "Skin",
        note: "How the shell looks. What stands where stays as it is.",
        kind: Kind::Choice(&crate::model::skin::SKIN_WORDS),
        scale: UNSCALED,
        get: |c| Val::Word(c.frame.skin.word()),
        set: |c, v| chosen(v).and_then(crate::model::skin::Skin::parse).map(|k| c.frame.skin = k).is_some(),
    },
    frame_number!("scale", SHELL, "Shell scale",
        "Makes the whole shell smaller or larger: bands, bar, drawers, pop-ups and text. 1 is the normal size.", scale, Number, fc::SCALE),
    frame_number!("rounding", FRAME, "Frame corner rounding",
        "The radius of the desktop's corners and of every drawer and pop-up the shell slides out.", rounding, Pixels, fc::ROUNDING),
    frame_number!("smoothing", FRAME, "Frame corner smoothing",
        "How gently a rounded corner runs into the straight edge.", smoothing, Pixels, fc::SMOOTHING),
    frame_switch!("dashboard", DRAWERS, "Dashboard",
        "Slides down from the top edge: weather, calendar, media and performance.", dashboard),
    frame_switch!("launcher", DRAWERS, "Launcher",
        "Slides up from the bottom edge: every program, and actions after a >.", launcher),
    frame_switch!("session", DRAWERS, "Session menu",
        "Sign out, shut down, hibernate and restart, from the right edge.", session),
    frame_switch!("osd", DRAWERS, "Volume and brightness",
        "Sliders that slide in from the right edge when either changes.", osd),
    frame_switch!("notifications", DRAWERS, "Notifications",
        "Cards that slide into the top-right corner of the frame.", notifications),
    frame_switch!("utilities", DRAWERS, "Utilities",
        "Keep awake and quick toggles, from the bottom-right corner.", utilities),
    frame_switch!("win-opens-launcher", BEHAVIOUR, "Win key opens the launcher",
        "A tap of Win on its own opens the launcher instead of Start.", win_opens_launcher),
    frame_switch!("dangerous-actions", BEHAVIOUR, "Power actions in the launcher",
        "Lets the launcher shut down, restart and sign out. Off, a typo cannot end your session.", dangerous_actions),
    Key {
        id: "frame.step",
        card: BEHAVIOUR,
        label: "Volume and brightness step",
        note: "Percent that the volume and brightness keys and buttons move by.",
        kind: Kind::Whole("%"),
        scale: fc::STEP,
        get: |c| Val::Num(f64::from(c.frame.step)),
        set: |c, v| whole_in(v, fc::STEP).map(|n| c.frame.step = n).is_some(),
    },
    Key {
        id: "frame.hide-taskbar",
        card: BEHAVIOUR,
        label: "Hide the Windows taskbar",
        note: "It comes back when NiriWin exits, crashes or the shell is switched to the top bar.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |c| Val::Flag(c.frame.hide_taskbar),
        // An edit is the owner's word: the taskbar rule obeys it from now on.
        set: |c, v| flag(v, &mut c.frame.hide_taskbar) && {
            c.frame.hide_taskbar_set = true;
            true
        },
    },
    hours!("night-light-hours", "Night light by itself", "sunset, hours as 22:00-07:00, or empty: by hand only.", night),
    hours!("quiet-hours", "Do not disturb by itself", "Hours as 23:00-08:00, sunset, or empty: by hand only.", quiet),
    power!("power-plugged", "Power mode at the plug", "What the machine is switched to when it is plugged in.", plugged),
    power!("power-battery", "Power mode on the battery", "What the machine is switched to when it is unplugged.", battery),
    Key {
        id: "frame.power-programs",
        card: BY_ITSELF,
        label: "Power mode of programs",
        note: "The mode while a program runs, as game.exe=performance; several apart by commas. A task's own menu sets it too.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| own_list(&automation::spell_programs(&c.frame.rules.programs)),
        set: |c, v| typed(v).map(|t| c.frame.rules.programs = automation::read_programs(t.split(','))).is_some(),
    },
    Key {
        id: "frame.program-habits",
        card: BY_ITSELF,
        label: "How programs are held",
        note: "As chat.exe=quiet+hush, game.exe=focus: quiet, hush, focus, awake, eco. A task's own menu sets it too.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| own_list(&automation::spell_habits(&c.frame.rules.habits)),
        set: |c, v| typed(v).map(|t| c.frame.rules.habits = automation::read_habits(t.split(','))).is_some(),
    },
    Key {
        id: "frame.quick-tiles",
        card: BY_ITSELF,
        label: "Quick settings tiles",
        note: "The tiles, in order, apart by commas; the pencil in the panel sets them too.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| own_list(&crate::model::tiles::of(c.frame.tiles.as_deref())),
        set: |c, v| typed(v).map(|t| c.frame.tiles = Some(crate::model::tiles::known(t.split(',').map(String::from)))).is_some(),
    },
    Key {
        id: "frame.weather-location",
        card: DASHBOARD,
        label: "Weather location",
        note: "A city or a place; empty finds it automatically.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| Val::Own { shown: c.frame.weather_location.clone(), spelled: config::spell_string(&c.frame.weather_location) },
        set: |c, v| typed(v).map(|t| c.frame.weather_location = t).is_some(),
    },
    Key {
        id: "frame.avatar",
        card: DASHBOARD,
        label: "Avatar",
        note: "A picture file for the dashboard and the session menu; empty uses your Windows account picture.",
        kind: Kind::Line,
        scale: UNSCALED,
        get: |c| Val::Own { shown: c.frame.avatar.clone(), spelled: config::spell_string(&c.frame.avatar) },
        set: |c, v| typed(v).map(|t| c.frame.avatar = t).is_some(),
    },
    Key {
        id: "frame.units",
        card: DASHBOARD,
        label: "Units",
        note: "Metric or imperial, for the weather.",
        kind: Kind::Choice(&fc::UNITS),
        scale: UNSCALED,
        get: |c| Val::Word(fc::UNITS.iter().copied().find(|u| *u == c.frame.units).unwrap_or(fc::UNITS[0])),
        set: |c, v| match chosen(v).and_then(|w| fc::UNITS.iter().find(|u| u.eq_ignore_ascii_case(w.trim()))) {
            Some(u) => {
                c.frame.units = u.to_string();
                true
            }
            None => false,
        },
    },
    tray_list!("tray-pinned", "Pinned", "In the bar while only the pinned are shown.", pinned),
    tray_list!("tray-hidden", "Hidden", "Not shown at all while all but the hidden are.", hidden),
    tray_list!("tray-order", "Reset order", "The order the icons stand in, dragged in the tray's popout.", order),
];

// ---------------------------------------------------------------------- the presets
//
// **A preset is a button that writes live values along one axis** (`spec.md` §5) - not a
// stored setting, not a new key, and not a theme: the glossary denies that word, and the
// axis is called a palette. `apply_preset`/`detect_preset` are the pure functions the
// round-trip the spec calls "derived, never stored" is a property *of*: apply an axis,
// detect it, and get that preset back; touch one key afterwards and get `None` (drawn as
// "Custom"); touch it back and get the preset again. Tested directly below, the same
// pattern `contain_slider`/`contain_choice` already set - the far end of the input path,
// below the one seam there is.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PresetAxis {
    Palette,
    Density,
    Motion,
    /// The bar's boards (Top bar section): only ever previewed on hover, never a Presets-card axis.
    Bar,
}

impl PresetAxis {
    /// The three axes, in the order the Presets card shows them.
    pub const ALL: [PresetAxis; 3] = [PresetAxis::Palette, PresetAxis::Density, PresetAxis::Motion];
}

pub struct PalettePreset {
    pub name: &'static str,
    pub palette: Palette,
}

pub struct DensityPreset {
    pub name: &'static str,
    pub gap: f64,
    pub margin: Margin,
    pub ring: f64,
    pub tab_strip: f64,
    pub bar_height: f64,
}

pub struct MotionPreset {
    pub name: &'static str,
    pub strip: Animation,
    pub workspace: Animation,
    pub overview: Animation,
}

impl MotionPreset {
    /// One feel for all three movements - every preset but macOS.
    const fn same(name: &'static str, speed: f64, bounce: f64, enabled: bool) -> Self {
        let a = Animation { speed, bounce, enabled };
        MotionPreset { name, strip: a, workspace: a, overview: a }
    }

    fn applies_to(&self, a: &Animations) -> bool {
        a.strip == self.strip && a.workspace == self.workspace && a.overview == self.overview
    }
}

/// **Six tiles** (`spec.md` §5): the live defaults, four borrowed dark palettes and one
/// borrowed light one - "the borrowed names are kept for recognisability", and a light
/// palette is legal verbatim, since light and dark are not states this program has.
pub fn palette_presets() -> [PalettePreset; 6] {
    [
        PalettePreset { name: "Native", palette: Palette::default() },
        PalettePreset {
            name: "Nord",
            palette: Palette {
                background: 0x2E_34_40,
                foreground: 0xD8_DE_E9,
                accent: 0x88_C0_D0,
                muted: 0x4C_56_6A,
                alarm: 0xBF_61_6A,
            },
        },
        PalettePreset {
            name: "Gruvbox",
            palette: Palette {
                background: 0x28_28_28,
                foreground: 0xEB_DB_B2,
                accent: 0xFA_BD_2F,
                muted: 0x92_83_74,
                alarm: 0xFB_49_34,
            },
        },
        PalettePreset {
            name: "Catppuccin Mocha",
            palette: Palette {
                background: 0x1E_1E_2E,
                foreground: 0xCD_D6_F4,
                accent: 0xCB_A6_F7,
                muted: 0x6C_70_86,
                alarm: 0xF3_8B_A8,
            },
        },
        PalettePreset {
            name: "Tokyo Night",
            palette: Palette {
                background: 0x1A_1B_26,
                foreground: 0xC0_CA_F5,
                accent: 0x7A_A2_F7,
                muted: 0x56_5F_89,
                alarm: 0xF7_76_8E,
            },
        },
        PalettePreset {
            name: "Solarized Light",
            palette: Palette {
                background: 0xFD_F6_E3,
                foreground: 0x65_7B_83,
                accent: 0x26_8B_D2,
                muted: 0x93_A1_A1,
                alarm: 0xDC_32_2F,
            },
        },
    ]
}

/// **Three buttons, and `margin ≥ ring` by construction** (`spec.md` §5): Compact and
/// Spacious are the spec's own worked table, and **Normal is literally the shipped
/// defaults** - built from [`Config::default`] rather than transcribed, so a moved default
/// (bar height 28 → 32, ticket `19`) moves this row with it instead of leaving a stale
/// numeral beside it.
pub fn density_presets() -> [DensityPreset; 3] {
    let d = Config::default();
    [
        DensityPreset { name: "Compact", gap: 4.0, margin: Margin::all(4.0), ring: 2.0, tab_strip: 20.0, bar_height: 24.0 },
        DensityPreset {
            name: "Normal",
            gap: d.gap,
            margin: d.margin,
            ring: d.ring,
            tab_strip: d.tab_strip,
            bar_height: crate::model::bar_style::preset_height(d.bar_preset),
        },
        DensityPreset { name: "Spacious", gap: 16.0, margin: Margin::all(16.0), ring: 4.0, tab_strip: 28.0, bar_height: 36.0 },
    ]
}

/// **Five buttons, nine values apiece** (`spec.md` §5): every preset, including No motion,
/// writes all three movements' `enabled`/`speed`/`bounce` - a preset is a complete value
/// for its axis, the same shape a density or a palette preset already is, which is what
/// makes "derived, never stored" a round trip rather than a special case for this one axis.
/// No motion is Normal's own numbers with the switch off, not a fourth pair of numbers - the
/// pair is never seen, since nothing is animating to show it.
///
/// **macOS** is the one preset whose movements differ, because that is its look: Apple's
/// motion is unhurried (95% of a column hop in ~0.22 s against Normal's 0.16 s), the strip
/// lands with a couple of pixels' give the way a Spaces swipe does, the workspace slide is
/// calm and never passes its slot, and the overview zoom - Mission Control's - is the
/// quickest and the springiest of the three. Every settle stays far under the ~1 s
/// freeze threshold `spring::STIFFNESS` is measured against.
pub fn motion_presets() -> [MotionPreset; 5] {
    [
        MotionPreset::same("No motion", 1.0, 0.0, false),
        MotionPreset::same("Normal", 1.0, 0.0, true),
        MotionPreset::same("Fast", 2.0, 0.0, true),
        MotionPreset::same("Springy", 1.2, 0.6, true),
        MotionPreset {
            name: "macOS",
            strip: Animation { speed: 0.6, bounce: 0.3, enabled: true },
            workspace: Animation { speed: 0.5, bounce: 0.0, enabled: true },
            overview: Animation { speed: 0.7, bounce: 0.35, enabled: true },
        },
    ]
}

/// One frame of the Motion demo, in seconds - the rate its path is sampled at and played
/// back at.
pub const DEMO_FRAME: f32 = 1.0 / 60.0;
/// How far a demo block travels, in pixels: the spring's rest thresholds are sized for
/// pixels, so the path is computed over a real distance and handed out as a fraction.
pub const DEMO_TRAVEL: f32 = 56.0;

/// **The Motion demo's path for motion preset `index`** (story 31): the program's own spring,
/// tuned by the preset's speed and bounce, sampled once per [`DEMO_FRAME`] from the old slot
/// (`0`) to the new one (`1`) until it settles. `[1.0]` - a jump - under a preset that does
/// not move; empty for an index that is no preset.
pub fn motion_demo(index: usize) -> Vec<f32> {
    // The demo is a column hop, so a preset whose movements differ shows its strip.
    let Some(m) = motion_presets().get(index).map(|m| m.strip) else {
        return Vec::new();
    };
    demo_path(m.speed, m.bounce, m.enabled)
}

/// The demo's path for one speed and bounce - [`motion_demo`]'s body, for a slider too.
pub fn demo_path(speed: f64, bounce: f64, enabled: bool) -> Vec<f32> {
    if !enabled {
        return vec![1.0];
    }
    let mut spring = Spring::<1>::new([0.0], [DEMO_TRAVEL], tuning(speed as f32, bounce as f32));
    let mut path = Vec::new();
    // Ten seconds is far past any tuning `SPEED` and `BOUNCE` allow; the cap only keeps a
    // bug from looping.
    while !spring.settled() && path.len() < 600 {
        spring.step(DEMO_FRAME);
        path.push(spring.pos()[0] / DEMO_TRAVEL);
    }
    if let Some(last) = path.last_mut() {
        *last = 1.0;
    }
    path
}

/// What the demo says it is playing, for a screen reader: "speed 1.2, bounce 0.6".
pub fn demo_caption(speed: f64, bounce: f64) -> String {
    format!("speed {speed}, bounce {bounce}")
}

/// **The demo a speed or bounce slider's release plays**: that movement's speed and bounce
/// with the slider's new `value` in place of the shown one - its caption and its path.
/// `None` for any key that is not a movement's speed or bounce.
pub fn knob_demo(cfg: &Config, id: &str, value: f64) -> Option<(String, Vec<f32>)> {
    let (movement, knob) = knob_of(id)?;
    let a = (movement.get)(&cfg.animations);
    let (speed, bounce) = match knob.name {
        "speed" => (value, a.bounce),
        "bounce" => (a.speed, value),
        _ => return None,
    };
    Some((demo_caption(speed, bounce), demo_path(speed, bounce, a.enabled)))
}

pub fn preset_names(axis: PresetAxis) -> Vec<&'static str> {
    match axis {
        PresetAxis::Palette => palette_presets().iter().map(|p| p.name).collect(),
        PresetAxis::Density => density_presets().iter().map(|p| p.name).collect(),
        PresetAxis::Motion => motion_presets().iter().map(|p| p.name).collect(),
        PresetAxis::Bar => crate::model::bar_style::PRESET_WORDS.to_vec(),
    }
}

/// **The keys one axis owns** (`spec.md` §5) - palette is entirely Appearance's five
/// roles, density is smeared across Layout, Appearance and Top bar, motion is all nine
/// animation knobs. Every id here is one [`KEYS`] already declares or one
/// `animations.<movement>.<knob>` [`knob_of`] already parses - a preset is an edit like
/// any other, through the same per-key door, and never a second vocabulary.
pub fn preset_keys(axis: PresetAxis) -> &'static [&'static str] {
    match axis {
        PresetAxis::Palette => &[
            "appearance.background",
            "appearance.foreground",
            "appearance.accent",
            "appearance.muted",
            "appearance.alarm",
        ],
        PresetAxis::Density => {
            &[
                "layout.gap",
                "layout.margin-left",
                "layout.margin-right",
                "layout.margin-top",
                "layout.margin-bottom",
                "appearance.ring",
                "appearance.tab-strip",
                "shell.top.thickness",
            ]
        }
        PresetAxis::Motion => &[
            "animations.strip.enabled",
            "animations.strip.speed",
            "animations.strip.bounce",
            "animations.workspace.enabled",
            "animations.workspace.speed",
            "animations.workspace.bounce",
            "animations.overview.enabled",
            "animations.overview.speed",
            "animations.overview.bounce",
        ],
        PresetAxis::Bar => &[],
    }
}

/// **One axis, written** - the whole of what a preset does to a `Config`. Called with the
/// live config already cloned, so the caller decides what "before" and "after" mean; this
/// function only ever mutates its own axis.
pub fn apply_preset(axis: PresetAxis, index: usize, cfg: &mut Config) {
    match axis {
        PresetAxis::Palette => {
            if let Some(p) = palette_presets().get(index) {
                cfg.palette = p.palette;
            }
        }
        PresetAxis::Density => {
            if let Some(d) = density_presets().get(index) {
                cfg.gap = d.gap;
                cfg.margin = d.margin;
                cfg.ring = d.ring;
                cfg.tab_strip = d.tab_strip;
                cfg.shell_file.thickness[0] = Some(d.bar_height);
            }
        }
        PresetAxis::Motion => {
            if let Some(m) = motion_presets().get(index) {
                cfg.animations.strip = m.strip;
                cfg.animations.workspace = m.workspace;
                cfg.animations.overview = m.overview;
            }
        }
        PresetAxis::Bar => {
            if let Some(w) = crate::model::bar_style::PRESET_WORDS.get(index) {
                bar_edit(cfg, "bar.preset", &Value::Chosen(w));
            }
        }
    }
}

/// **The active preset, derived and never stored** (`spec.md` §5): `None` when nothing on
/// the axis matches completely, which the card reads as "Custom" - a tile that cannot be
/// clicked, because as a choice it means nothing.
pub fn detect_preset(axis: PresetAxis, cfg: &Config) -> Option<usize> {
    match axis {
        PresetAxis::Palette => palette_presets().iter().position(|p| p.palette == cfg.palette),
        PresetAxis::Density => density_presets().iter().position(|d| {
            d.gap == cfg.gap
                && d.margin == cfg.margin
                && d.ring == cfg.ring
                && d.tab_strip == cfg.tab_strip
                && d.bar_height == cfg.top_height()
        }),
        PresetAxis::Motion => motion_presets().iter().position(|m| m.applies_to(&cfg.animations)),
        PresetAxis::Bar => Some(cfg.bar_preset as usize),
    }
}

/// A `Val` read off the *new* config, turned into the same [`Value`] shape every other
/// control already produces for its own kind - [`Value::Flag`] for a switch,
/// [`Value::Text`] of the shown number or `"#RRGGBB"` for everything else - so a preset's
/// edit reaches [`edit`] through the one door a typed field or a dragged slider already
/// use, and no key's `set` function is any the wiser.
pub fn value_for_edit(kind: Kind, val: &Val) -> Value {
    match (kind, val) {
        (Kind::Switch, Val::Flag(b)) => Value::Flag(*b),
        _ => Value::Text(val.shown()),
    }
}

/// **Every key `axis` owns, as the ordinary edits that write `cfg`'s values for it** - a
/// preset or a Revert crosses the one per-key door exactly as a typed field does, "an edit
/// no different from typing", not a second seam.
pub fn preset_edits(axis: PresetAxis, cfg: &Config) -> Vec<(&'static str, Value)> {
    preset_keys(axis)
        .iter()
        .filter_map(|id| Some((*id, value_for_edit(kind_of(id)?, &value_of(cfg, id)?))))
        .collect()
}

/// **Undo, one level per axis** (`spec.md` §5): three independent single-level stacks,
/// because a palette press and a density press are two different mistakes with two
/// different ways back. `None` is "no Revert to show". A stash "lives until the next press
/// on the same axis or until Save" - [`PresetUndo::press`] overwrites it, and
/// [`PresetUndo::clear`] is Save's (and Cancel's) half.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PresetUndo {
    palette: Option<Palette>,
    density: Option<(f64, Margin, f64, f64, Option<f64>)>,
    motion: Option<[Animation; 3]>,
}

impl PresetUndo {
    pub const fn new() -> Self {
        PresetUndo { palette: None, density: None, motion: None }
    }

    pub fn available(&self, axis: PresetAxis) -> bool {
        match axis {
            PresetAxis::Palette => self.palette.is_some(),
            PresetAxis::Density => self.density.is_some(),
            PresetAxis::Motion => self.motion.is_some(),
            PresetAxis::Bar => false,
        }
    }

    /// One preset pressed: `cfg`'s own values for `axis` are stashed, discarding whatever
    /// this axis held, and then the preset is written into `cfg`.
    pub fn press(&mut self, axis: PresetAxis, index: usize, cfg: &mut Config) {
        match axis {
            PresetAxis::Palette => self.palette = Some(cfg.palette),
            PresetAxis::Density => {
                self.density = Some((cfg.gap, cfg.margin, cfg.ring, cfg.tab_strip, cfg.shell_file.thickness[0]))
            }
            PresetAxis::Motion => {
                self.motion = Some([cfg.animations.strip, cfg.animations.workspace, cfg.animations.overview])
            }
            PresetAxis::Bar => {}
        }
        apply_preset(axis, index, cfg);
    }

    /// A palette made on the spot (the wallpaper's), pressed like a palette tile: the same
    /// stash, so the palette axis's Revert puts back what was there.
    pub fn press_palette(&mut self, palette: Palette, cfg: &mut Config) {
        self.palette = Some(cfg.palette);
        cfg.palette = palette;
    }

    /// Revert pressed: `axis`'s stash is popped back into `cfg`. `false` when there was
    /// nothing to revert, and `cfg` is untouched.
    pub fn revert(&mut self, axis: PresetAxis, cfg: &mut Config) -> bool {
        match axis {
            PresetAxis::Palette => self.palette.take().map(|p| cfg.palette = p).is_some(),
            PresetAxis::Density => self
                .density
                .take()
                .map(|(g, m, r, t, b)| {
                    cfg.gap = g;
                    cfg.margin = m;
                    cfg.ring = r;
                    cfg.tab_strip = t;
                    cfg.shell_file.thickness[0] = b;
                })
                .is_some(),
            PresetAxis::Motion => self
                .motion
                .take()
                .map(|[s, w, o]| {
                    cfg.animations.strip = s;
                    cfg.animations.workspace = w;
                    cfg.animations.overview = o;
                })
                .is_some(),
            PresetAxis::Bar => false,
        }
    }

    pub fn clear(&mut self) {
        *self = PresetUndo::new();
    }
}

pub const PALETTE: &str = "Palette";
pub const COLOURS: &str = "Colours";
pub const FOCUS: &str = "Focus ring";
pub const OPACITY: &str = "Window opacity";
pub const CHROME: &str = "Window chrome";
pub const DENSITY: &str = "Density";
pub const STRIP: &str = "Strip";
pub const COLUMNS: &str = "Columns";
pub const FLOATING: &str = "Floating windows";
pub const WORKSPACES: &str = "Workspaces";
pub const NAMED_WORKSPACES: &str = "Named workspaces";
pub const NAMED_COLUMNS: &str = "Named columns";
pub const MOTION: &str = "Motion";
pub const MOTION_STRIP: &str = "Along the strip";
pub const MOTION_WORKSPACES: &str = "Between workspaces";
pub const MOTION_OVERVIEW: &str = "Opening overview";
pub const MOTION_SYSTEM: &str = "System and frame";
pub const OVERVIEW: &str = "Overview zoom";
pub const HOT_CORNERS: &str = "Hot corners";
pub const CORNER_EFFECTS: &str = "Hot corner effects";
pub const OVERVIEW_MOUSE: &str = "Mouse in overview";
pub const SHELF: &str = "Shelf";
pub const MOUSE: &str = "Mouse";
pub const KEYBOARD: &str = "Keyboard";
pub const CONTENT_DRAG: &str = "Content drag";
pub const PROGRAM: &str = "Program";
pub const BAR_PRESET: &str = "Bar preset";
pub const BAR_STYLE: &str = "Bar style";
pub const BAR_WIDGETS: &str = "Bar widgets";
/// The Top bar section's three cards (ADR 0008), after Program in [`CARDS`].
pub const BAR_CARDS: [&str; 3] = [BAR_PRESET, BAR_STYLE, BAR_WIDGETS];
/// The Top bar section's buttons that write: the board's arrangement, and every widget back to the
/// bar as it was.
pub const BAR_BOARD_LAYOUT: &str = "bar.board-layout";
pub const BAR_DEFAULT_LAYOUT: &str = "bar.default-layout";
pub const SHELL: &str = "Shell";
pub const FRAME: &str = "Frame";
pub const DRAWERS: &str = "Drawers";
pub const BEHAVIOUR: &str = "Behaviour";
/// What the machine is switched to without a hand.
pub const BY_ITSELF: &str = "By itself";
pub const DASHBOARD: &str = "Dashboard contents";
pub const TRAY: &str = "Tray icons";
/// The Shell section's seven cards, after the Top bar section's in [`CARDS`].
pub const SHELL_CARDS: [&str; 7] = [SHELL, FRAME, DRAWERS, BEHAVIOUR, BY_ITSELF, DASHBOARD, TRAY];

/// **The settings cards, in the order the window shows them** (ADR 0010's section map):
/// Appearance's five, Layout's four, Workspaces' three, Motion's five, Overview's four, then
/// Shelf, Input's three and Program - Rules and Bindings hold no cards. The Top bar section's three
/// cards follow, then the Shell section's.
///
/// **Each key has one card**; the keys kept their ids, so no config file moved.
pub const CARDS: [&str; 36] = [
    PALETTE, COLOURS, FOCUS, OPACITY, CHROME, DENSITY, STRIP, COLUMNS, FLOATING, WORKSPACES, NAMED_WORKSPACES, NAMED_COLUMNS,
    MOTION, MOTION_STRIP, MOTION_WORKSPACES, MOTION_OVERVIEW, MOTION_SYSTEM, OVERVIEW, HOT_CORNERS, CORNER_EFFECTS,
    OVERVIEW_MOUSE, SHELF, MOUSE, KEYBOARD, CONTENT_DRAG, PROGRAM, BAR_PRESET, BAR_STYLE, BAR_WIDGETS, SHELL,
    FRAME, DRAWERS, BEHAVIOUR, BY_ITSELF, DASHBOARD, TRAY,
];

/// The widget kind a setting needs placed (ADR 0012): the setting is greyed while no enabled one
/// stands on any edge. Nothing here depends on the layout.
pub fn needs_widget(id: &str) -> Option<crate::model::bar_widgets::Kind> {
    (id == "content-drag.shelf").then_some(crate::model::bar_widgets::Kind::Shelf)
}

pub const MOD_NAMES: [&str; 5] = ["win", "ctrl", "alt", "shift", "none"];
pub const CORNERS: [&str; 3] = ["round", "small", "square"];
pub const WIDTHS: [&str; 4] = ["1/3", "1/2", "2/3", "full"];

/// The id Cancel's whole-config restore crosses the edit door under ([`Value::Whole`]).
pub const CANCEL: &str = "strip.cancel";
/// The id a recorded or typed chord crosses the edit door under ([`Value::Bound`]).
pub const BINDINGS_CHORD: &str = "bindings.chord";

// ------------------------------------------------------------------------- the walker

/// What one row of a Settings card is - a writable key, or one of the rows the key table
/// never held (`research/02-inventory.md`'s "trap": presets, named records, Program rows,
/// the contrast note).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// A config key: [`edit`], [`value_of`], [`kind_of`] and [`save`] all answer for it.
    Key(Kind),
    /// One preset axis - it writes other keys through [`preset_edits`], never its own.
    Preset(PresetAxis),
    /// A named-record list (`workspace` or `column`), edited as one `Value::Text`.
    Records,
    /// A switch whose state lives outside the config (autostart: the Startup folder).
    Toggle,
    /// A button that does something now and writes nothing (Open log, Dump refusals).
    Button,
    /// A line of text the shell completes (the icon-font family chosen at startup).
    Label,
    /// The live WCAG warning, computed from the palette, never stored.
    ContrastNote,
    /// The bar's five preset tiles (`bar.preset`), each with a small picture of its board.
    BarPreset,
    /// The bar's widget editor (`bar.widgets`): zones, order, monitors, switches, clicks.
    BarWidgets,
}

/// One row of the settings table, as a card walks it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: &'static str,
    pub card: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub row: Row,
}

/// **Every row of every Settings card, in card order and in row order** - the one walk a
/// window needs. Built once: the nine animation rows are the movement-by-knob product, and
/// their ids and labels are made (and leaked) exactly once for the life of the process.
pub fn entries() -> &'static [Entry] {
    static TABLE: OnceLock<Vec<Entry>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let other = |id, card, label, note, row| Entry { id, card, label, note, row };
        let keys = |card: &'static str| {
            KEYS.iter()
                .filter(move |k| k.card == card)
                .map(|k| Entry { id: k.id, card: k.card, label: k.label, note: k.note, row: Row::Key(k.kind) })
        };
        let mut out: Vec<Entry> = Vec::new();
        // One movement's three knobs. Strip and workspace knobs are named by their movement,
        // as the Motion section lays them side by side; overview's need no naming on its card.
        let movement = |m: &Movement, card: &'static str| -> Vec<Entry> {
            KNOBS
                .iter()
                .map(|k| Entry {
                    id: leak(format!("animations.{}.{}", m.name, k.name)),
                    card,
                    label: leak(match (m.name == OVERVIEW_MOVEMENT, k.name) {
                        (false, _) => format!("{}: {}", m.label, k.label),
                        (true, "enabled") => "Animate".to_string(),
                        (true, _) => format!("Animation {}", k.label),
                    }),
                    note: k.note,
                    row: Row::Key(k.kind),
                })
                .collect()
        };
        let movement_of = |name: &str| MOVEMENTS.iter().find(|m| m.name == name).unwrap();
        out.push(other("presets.palette", PALETTE, "Palette",
            "Six tiles, five swatches each. Hover to preview; click to apply. From wallpaper picks all five from the desktop picture.", Row::Preset(PresetAxis::Palette)));
        out.extend(keys(COLOURS));
        out.push(other("appearance.contrast", COLOURS, "", "", Row::ContrastNote));
        out.extend(keys(FOCUS));
        out.extend(keys(OPACITY));
        out.extend(keys(CHROME));
        out.push(other("presets.density", DENSITY, "Density",
            "Gap, margin, ring, tab strip and bar height, together.", Row::Preset(PresetAxis::Density)));
        out.extend(keys(STRIP));
        out.extend(keys(COLUMNS));
        out.extend(keys(FLOATING));
        out.extend(keys(WORKSPACES));
        out.push(other("workspace", NAMED_WORKSPACES, "Named workspaces",
            "A name for one of a monitor's ten workspaces - applied at once; windows stay where they are.", Row::Records));
        out.push(other("column", NAMED_COLUMNS, "Named columns",
            "A name, and whether it opens already showing as a tab group.", Row::Records));
        out.push(other("presets.motion", MOTION, "Motion",
            "Speed and bounce for every movement at once.", Row::Preset(PresetAxis::Motion)));
        out.extend(movement(movement_of("strip"), MOTION_STRIP));
        out.extend(movement(movement_of("workspace"), MOTION_WORKSPACES));
        out.extend(movement(movement_of(OVERVIEW_MOVEMENT), MOTION_OVERVIEW));
        out.extend(keys(MOTION_SYSTEM));
        out.extend(keys(OVERVIEW));
        out.extend(keys(HOT_CORNERS));
        out.extend(keys(CORNER_EFFECTS));
        out.extend(keys(OVERVIEW_MOUSE));
        out.extend(keys(SHELF));
        out.extend(keys(MOUSE));
        out.extend(keys(KEYBOARD));
        out.extend(keys(CONTENT_DRAG));
        out.extend([
            other("autostart", PROGRAM, "Start with Windows",
                "Adds or removes a shortcut in your Startup folder.", Row::Toggle),
            other("general.open-log", PROGRAM, "Open log",
                "Today's log file, in your default text viewer.", Row::Button),
            other("general.dump-refusals", PROGRAM, "Dump refusals",
                "Write every window the manager declined to a file.", Row::Button),
            other("program.icon-font", PROGRAM, "Icon glyphs",
                "Chosen once at startup, from what this Windows install has.", Row::Label),
        ]);
        out.push(other("bar.preset", BAR_PRESET, "Preset",
            "A starting set of style tokens. Any token can be changed afterwards.", Row::BarPreset));
        out.extend(keys(BAR_STYLE));
        out.extend(crate::model::bar_style::TOKENS.iter().map(|t| Entry {
            id: leak(format!("bar.{}", t.name)),
            card: BAR_STYLE,
            label: t.label,
            note: t.note,
            row: Row::Key(token_kind(t.kind)),
        }));
        out.push(other("bar.widgets", BAR_WIDGETS, "Widgets",
            "Drag a widget to another zone or place; select one for its monitors, its switch and its clicks.", Row::BarWidgets));
        for card in SHELL_CARDS {
            out.extend(keys(card));
        }
        out
    })
}

/// **Every key `[shell]` and `[frame]` take**, as configurator ids - what the Shell section's
/// parity test walks. (The frame's animation scale is among them, though its row sits on
/// Motion.)
pub fn frame_keys() -> Vec<String> {
    KEYS.iter().filter(|k| k.id.starts_with("frame.")).map(|k| k.id.to_string()).collect()
}

// ------------------------------------------------------------------- dirty tracking

/// **The set of key ids touched since the last save** (`spec.md` §4) - what the bottom
/// strip reads to say "All edits saved" or "N unsaved edits", and what disables Apply and
/// Save & Close when it is empty. A row navigated (`Value::Selected`) or a button pressed
/// (`Value::Pressed`) touches nothing; `autostart` is excluded on its own, because it is
/// applied to the Startup folder immediately and [`save`] never writes it to the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dirty(BTreeSet<String>);

impl Dirty {
    pub const fn new() -> Self {
        Dirty(BTreeSet::new())
    }

    /// One edit, as it crosses the edit door. A chord counts as its action's own key
    /// (`bindings.<action>`, the line [`save`] writes), so two rebound actions are two edits.
    pub fn note(&mut self, id: &'static str, value: &Value) {
        match value {
            // A reset writes the file; every other button only acts.
            Value::Selected(_) => {}
            Value::Pressed if id != crate::model::shell_config::RESET_SHELL => {}
            _ if id == "autostart" => {}
            Value::Bound { action, .. } => {
                self.0.insert(format!("bindings.{action}"));
            }
            _ => {
                self.0.insert(id.to_string());
            }
        }
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// Save wrote the file, or Cancel put the last written config back: nothing unsaved.
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn summary(&self) -> String {
        match self.count() {
            0 => "All edits saved".to_string(),
            n => format!("{n} unsaved edits"),
        }
    }
}

// ------------------------------------------------------------------- the bindings rail

/// **The Bindings rail** (`configurator-port/02`, stories 48-51): every action at every
/// arity, in [`actions::ALL`] order, as `"{name} = {chord}"` - `none` for an action with
/// no chord in the effective table.
pub fn binding_lines(cfg: &Config) -> Vec<String> {
    let table = effective_bindings(cfg);
    let mut out = Vec::new();
    for verb in actions::ALL {
        let names: Vec<String> = match verb.arity() {
            0 => vec![verb.as_str().to_string()],
            _ => (1..=9).map(|n| format!("{} {n}", verb.as_str())).collect(),
        };
        for name in names {
            let chord = config::parse_action(&name).and_then(|a| table.rows().find(|(_, b)| *b == a).map(|(c, _)| c));
            out.push(format!("{name} = {}", chord.map_or_else(|| "none".to_string(), config::spell_chord)));
        }
    }
    out
}

/// The table the program actually runs with: the defaults with the config's overrides.
pub fn effective_bindings(cfg: &Config) -> Bindings {
    let mut table = Bindings::new();
    cfg.apply_bindings(&mut table);
    table
}

/// **The verb half of a rail entry** - [`binding_lines`]' `"{name} = {chord}"`, split at
/// the separator it always writes.
pub fn verb_of(line: &str) -> &str {
    line.split_once(" = ").map_or(line, |(verb, _)| verb)
}

/// **The filter, as a pure function of the full list and the live text**: the indices of
/// the entries whose action name contains the trimmed text, case-insensitively - never
/// the chord. Empty text keeps every entry, in order.
pub fn filtered_bindings(items: &[String], filter: &str) -> Vec<usize> {
    let needle = filter.trim().to_lowercase();
    (0..items.len())
        .filter(|&i| needle.is_empty() || verb_of(&items[i]).to_lowercase().contains(&needle))
        .collect()
}

/// **What recording `chord` for the action `about` means** (story 51): free, already
/// this action's, taken from another action, the shell's, or unreachable. The conflict
/// itself is [`input::conflict`]; this is its sentence.
pub fn conflict_note(table: &Bindings, chord: Chord, about: &str) -> String {
    let spelling = config::spell_chord(chord);
    match input::conflict(table, chord) {
        None => format!("{spelling} was free."),
        Some(Conflict::Bound(had)) => match spell_action(had) {
            was if was == about => format!("{spelling} is what {about} already had."),
            was => format!("{spelling} was {was}, which has no chord now."),
        },
        Some(Conflict::Shell(why)) => format!("{spelling} is the shell's: {why}. NiriWin swallows it while it runs."),
        Some(Conflict::Unreachable(why)) => format!("{spelling} never reaches NiriWin: {why}."),
    }
}

/// An action as the rail names it - `"focus-workspace 3"`, or the bare verb at arity 0.
pub fn spell_action(a: Action) -> String {
    let name = a.as_str();
    match a.arity() {
        0 => name.to_string(),
        _ => (1..=9).find(|n| config::parse_action(&format!("{name} {n}")) == Some(a)).map_or_else(|| name.to_string(), |n| format!("{name} {n}")),
    }
}

// -------------------------------------------------------------------- the contrast note
//
// **A warning, and nothing more**: relative luminance is the whole of the arithmetic,
// there is no key for it, and it is computed from the palette on every read - never
// stored.

fn srgb_channel(byte: u32) -> f64 {
    let s = (byte & 0xFF) as f64 / 255.0;
    if s <= 0.03928 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

fn relative_luminance(rgb: u32) -> f64 {
    0.2126 * srgb_channel(rgb >> 16) + 0.7152 * srgb_channel(rgb >> 8) + 0.0722 * srgb_channel(rgb)
}

/// WCAG's contrast ratio, `(L1 + 0.05) / (L2 + 0.05)` with the lighter colour first - `1.0`
/// for two identical colours, `21.0` for black against white.
pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

const CONTRAST_MIN: f64 = 4.5;

/// **The contrast note** (story 41): the two pairs that actually carry text -
/// `foreground` on `background`, and text on `accent`. Zero, one or two lines, in that
/// order, whichever falls short of WCAG's 4.5:1.
pub fn contrast_lines(pal: &Palette) -> Vec<String> {
    let mut lines = Vec::new();
    let fb = contrast_ratio(pal.foreground, pal.background);
    if fb < CONTRAST_MIN {
        lines.push(format!("Foreground on background is {fb:.1}:1, below the {CONTRAST_MIN}:1 text minimum."));
    }
    let fa = contrast_ratio(pal.foreground, pal.accent);
    if fa < CONTRAST_MIN {
        lines.push(format!("Text on accent is {fa:.1}:1, below the {CONTRAST_MIN}:1 text minimum."));
    }
    lines
}

/// **A palette read off a picture** - the desktop wallpaper, as `0x00RRGGBB` pixels the shell
/// shrank it to. The picture's mean decides light or dark and tints the three neutral roles;
/// the accent is its most colourful hue, the one carrying the most saturation. Lightness is
/// fixed per role, never taken from the picture, so foreground on background always reads
/// (about 11:1 either way); text on the accent is left to the contrast note, as it is for
/// every preset. A grey or empty picture still gives a palette, its accent a soft hue.
pub fn palette_from_pixels(px: &[u32]) -> Palette {
    if px.is_empty() {
        return Palette::default();
    }
    let n = px.len() as f64;
    let sum = |shift: u32| px.iter().map(|c| (c >> shift & 0xFF) as f64).sum::<f64>() / n;
    let mean = (sum(16).round() as u32) << 16 | (sum(8).round() as u32) << 8 | sum(0).round() as u32;
    let (hue, sat, _) = to_hsl(mean);
    let light = relative_luminance(mean) > 0.4;

    // Ten-degree hue buckets weighted by saturation; near-black and near-white say nothing.
    let mut weight = [0.0f64; 36];
    let mut hues = [0.0f64; 36];
    let mut sats = [0.0f64; 36];
    for &c in px {
        let (h, s, l) = to_hsl(c);
        if s > 0.2 && (0.15..0.85).contains(&l) {
            let b = (h / 10.0) as usize % 36;
            weight[b] += s;
            hues[b] += h * s;
            sats[b] += s * s;
        }
    }
    let best = (0..36).max_by(|&a, &b| weight[a].total_cmp(&weight[b])).unwrap_or(0);
    let (accent_hue, accent_sat) = if weight[best] > n * 0.02 {
        (hues[best] / weight[best], (sats[best] / weight[best]).clamp(0.45, 0.85))
    } else {
        (hue, 0.3)
    };
    // An accent that is itself red would hide the alarm, which then turns orange.
    let alarm_hue = if !(25.0..335.0).contains(&accent_hue) { 30.0 } else { 0.0 };
    let tint = sat.min(0.25);
    let (bg, fg, muted, ink) = if light { (0.95, 0.22, 0.72, 0.42) } else { (0.10, 0.86, 0.30, 0.62) };
    Palette {
        background: from_hsl(hue, tint, bg),
        foreground: from_hsl(hue, tint.min(0.12), fg),
        accent: from_hsl(accent_hue, accent_sat, ink),
        muted: from_hsl(hue, tint.min(0.2), muted),
        alarm: from_hsl(alarm_hue, 0.75, ink),
    }
}

/// `0x00RRGGBB` as hue in degrees, saturation and lightness in `0..=1`.
fn to_hsl(c: u32) -> (f64, f64, f64) {
    let [r, g, b] = [16, 8, 0].map(|s| (c >> s & 0xFF) as f64 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d == 0.0 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> u32 {
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        let v = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (v * 255.0).round() as u32
    };
    f(0.0) << 16 | f(8.0) << 8 | f(4.0)
}

/// **A colour role's swatches** (story 40): that role's own colour in each palette preset,
/// in preset order, each colour once - the presets are the swatch list, so there is no
/// second list to keep. The floating ring offers the accents. Empty for a key that is not
/// a colour role. "More..." (the system picker) reaches every other colour.
pub fn role_swatches(id: &str) -> Vec<u32> {
    let role: fn(&Palette) -> u32 = match id {
        "appearance.background" | "bar.background" | "bar.surface" => |p| p.background,
        "appearance.foreground" | "bar.foreground" => |p| p.foreground,
        "bar.accent" => |p| p.accent,
        "bar.muted" => |p| p.muted,
        "appearance.accent" | "appearance.floating-ring" | "appearance.sticky-ring" => {
            |p| p.accent
        }
        "appearance.muted" => |p| p.muted,
        "appearance.alarm" => |p| p.alarm,
        _ => return Vec::new(),
    };
    let mut out: Vec<u32> = Vec::new();
    for p in palette_presets() {
        let c = role(&p.palette);
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

/// The movement whose knobs read without its name ([`MOTION_OVERVIEW`]).
const OVERVIEW_MOVEMENT: &str = "overview";

const MOVEMENTS: [Movement; 3] = [
    Movement { name: "strip", label: "Along the strip", get: |a| &a.strip, get_mut: |a| &mut a.strip },
    Movement { name: "workspace", label: "Between workspaces", get: |a| &a.workspace, get_mut: |a| &mut a.workspace },
    Movement { name: "overview", label: "Overview", get: |a| &a.overview, get_mut: |a| &mut a.overview },
];

const KNOBS: [Knob; 3] = [
    Knob {
        name: "enabled",
        label: "animate",
        note: "Animate this movement at all.",
        kind: Kind::Switch,
        scale: UNSCALED,
        get: |m| Val::Flag(m.enabled),
        set: |m, v| flag(v, &mut m.enabled),
    },
    Knob {
        name: "speed",
        label: "speed",
        note: "How fast the spring moves.",
        kind: Kind::Number,
        scale: SPEED,
        get: |m| Val::Num(m.speed),
        set: |m, v| match number(v) {
            Some(n) if in_range(n, SPEED) => {
                m.speed = n;
                true
            }
            _ => false,
        },
    },
    Knob {
        name: "bounce",
        label: "bounce",
        note: "How far it overshoots before settling; zero never overshoots.",
        kind: Kind::Number,
        scale: BOUNCE,
        get: |m| Val::Num(m.bounce),
        set: |m, v| match number(v) {
            Some(n) if in_range(n, BOUNCE) => {
                m.bounce = n;
                true
            }
            _ => false,
        },
    },
];

struct Movement {
    name: &'static str,
    label: &'static str,
    get: fn(&Animations) -> &Animation,
    get_mut: fn(&mut Animations) -> &mut Animation,
}

struct Knob {
    name: &'static str,
    label: &'static str,
    note: &'static str,
    kind: Kind,
    /// A slider's declared scale ([`slider_bounds`]).
    scale: (f32, f32),
    get: fn(&Animation) -> Val,
    set: fn(&mut Animation, &Value) -> bool,
}

/// A bar style token named by its configurator id, `bar.<token>` (ADR 0008).
fn bar_token_of(id: &str) -> Option<&'static crate::model::bar_style::Token> {
    crate::model::bar_style::token(id.strip_prefix("bar.")?)
}

/// The control a token's kind asks for. A colour token is a line: it takes `palette`,
/// `wallpaper` or `#RRGGBB`, which no swatch can say.
pub fn token_kind(k: crate::model::bar_style::TokenKind) -> Kind {
    use crate::model::bar_style::TokenKind as T;
    match k {
        T::Choice(words) => Kind::Choice(words),
        T::Whole(_, _, unit) => Kind::Whole(unit),
        T::Switch => Kind::Switch,
        T::Tint => Kind::Line,
    }
}

/// Whether `id` is one of the bar's colour tokens - a swatch row, picked like a palette colour.
pub fn is_bar_tint(id: &str) -> bool {
    bar_token_of(id).is_some_and(|t| matches!(t.kind, crate::model::bar_style::TokenKind::Tint))
}

fn bar_value(cfg: &Config, id: &str) -> Option<Val> {
    use crate::model::bar_style::TokenVal;
    match id {
        "bar.preset" => return Some(Val::Word(cfg.bar_preset.word())),
        "bar.widgets" => {
            // What stands on the edges, wherever the file said it (the old `[bar] widgets` or an edge's own).
            let list = cfg.shell_settings().flat();
            let lines: Vec<String> = list.iter().map(|w| format!("  {},", w.spelled_in(Some(&cfg.bar_style)))).collect();
            return Some(Val::Own {
                shown: format!("{} widgets", list.len()),
                spelled: format!("[\n{}\n]", lines.join("\n")),
            });
        }
        _ => {}
    }
    Some(match (bar_token_of(id)?.get)(&cfg.bar_style) {
        TokenVal::Word(w) => Val::Word(w),
        TokenVal::Num(n) => Val::Num(f64::from(n)),
        TokenVal::Flag(b) => Val::Flag(b),
        TokenVal::Tint(t) => Val::Own { shown: t.spelled(), spelled: config::spell_string(&t.spelled()) },
    })
}

/// **The bar's own edits**: a preset resets every token to the board's (and the height);
/// a token sets itself.
fn bar_edit(cfg: &mut Config, id: &str, value: &Value) -> Option<bool> {
    use crate::model::bar_style::{self as bs, Preset, TokenVal};
    use crate::model::bar_widgets as bw;
    Some(match id {
        "bar.preset" => {
            let word = match value {
                Value::Chosen(w) => (*w).to_string(),
                Value::Text(t) => t.clone(),
                _ => return Some(false),
            };
            match Preset::parse(&word) {
                Some(p) => {
                    cfg.bar_preset = p;
                    cfg.bar_style = bs::preset(p, bs::Theme::Dark);
                    cfg.shell_file.thickness[crate::model::shell_config::Side::Top as usize] = None;
                    true
                }
                None => false,
            }
        }
        "bar.widgets" => match value {
            Value::Widgets(list) => {
                cfg.bar_widgets = Some(list.clone());
                // The whole list says every edge's widgets; an edge table would shadow it.
                cfg.shell_file.widgets = Default::default();
                true
            }
            // The list as the file spells it, read by the file's own reader.
            Value::Text(t) => {
                let read = Config::parse(&format!("[bar]
widgets = {t}
"));
                match read.bar_widgets.filter(|_| read.diagnostics.is_empty()) {
                    Some(list) => {
                        cfg.bar_widgets = Some(list);
                        cfg.shell_file.widgets = Default::default();
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        },
        // Each puts a placement back; the widgets' own looks and settings go along (stories 14, 15).
        BAR_BOARD_LAYOUT => {
            cfg.place_widgets(Some(bw::board_layout(cfg.bar_preset)));
            true
        }
        BAR_DEFAULT_LAYOUT => {
            cfg.place_widgets(None);
            true
        }
        _ => {
            let tok = bar_token_of(id)?;
            // A switch takes a flag; every other token a chosen word or typed text.
            let v = match (tok.kind, value) {
                (bs::TokenKind::Switch, Value::Flag(b)) => Some(TokenVal::Flag(*b)),
                (bs::TokenKind::Switch, _) => None,
                (_, Value::Chosen(w)) => bs::token_from_text(tok, w),
                (_, Value::Text(t)) => bs::token_from_text(tok, t),
                _ => None,
            };
            let Some(v) = v else { return Some(false) };
            if !(tok.set)(&mut cfg.bar_style, &v) {
                return Some(false);
            }
            true
        }
    })
}

fn knob_of(id: &str) -> Option<(&'static Movement, &'static Knob)> {
    let (movement, knob) = id.strip_prefix("animations.")?.split_once('.')?;
    Some((MOVEMENTS.iter().find(|m| m.name == movement)?, KNOBS.iter().find(|k| k.name == knob)?))
}

pub fn saved_keys() -> Vec<String> {
    KEYS.iter()
        .map(|k| k.id.to_string())
        .chain(MOVEMENTS.iter().flat_map(|m| KNOBS.iter().map(move |k| format!("animations.{}.{}", m.name, k.name))))
        .chain(BAR_KEYS_EXTRA.iter().map(|k| k.to_string()))
        .chain(crate::model::bar_style::TOKENS.iter().map(|t| format!("bar.{}", t.name)))
        .collect()
}

/// The bar's keys that are neither in [`KEYS`] nor style tokens.
pub const BAR_KEYS_EXTRA: [&str; 2] = ["bar.preset", "bar.widgets"];

/// **Every key `[bar]` takes**, as configurator ids - what the parity test walks.
pub fn bar_keys() -> Vec<String> {
    KEYS.iter()
        .filter(|k| k.id.starts_with("bar."))
        .map(|k| k.id.to_string())
        .chain(BAR_KEYS_EXTRA.iter().map(|k| k.to_string()))
        .chain(crate::model::bar_style::TOKENS.iter().map(|t| format!("bar.{}", t.name)))
        .collect()
}

pub fn kind_of(id: &str) -> Option<Kind> {
    match KEYS.iter().find(|k| k.id == id) {
        Some(key) => Some(key.kind),
        None if id == "bar.preset" => Some(Kind::Choice(&crate::model::bar_style::PRESET_WORDS)),
        None if id == "bar.widgets" => Some(Kind::Line),
        None if id.starts_with("shell.") => crate::model::shell_config::kind_of(id),
        None => match bar_token_of(id) {
            Some(t) => Some(token_kind(t.kind)),
            None => Some(knob_of(id)?.1.kind),
        },
    }
}

pub fn value_of(cfg: &Config, id: &str) -> Option<Val> {
    match KEYS.iter().find(|k| k.id == id) {
        Some(key) => Some((key.get)(cfg)),
        None if id.starts_with("bar.") => bar_value(cfg, id),
        None if id.starts_with("shell.") => {
            // The top edge's thickness is the preset's bar height until the file says: a density preset replays it.
            let spelled = crate::model::shell_config::resolved_value(cfg, id)
                .or_else(|| (id == "shell.top.thickness").then(|| cfg.top_height().to_string()))?;
            Some(Val::Own { shown: spelled.trim_matches('"').to_string(), spelled })
        }
        None => {
            let (movement, knob) = knob_of(id)?;
            Some((knob.get)((movement.get)(&cfg.animations)))
        }
    }
}

/// A slider's declared scale, **before** [`contain_slider`] stretches it to the live
/// value - carried by the key or knob itself (`scale`). Reasonable sizes, and none of them
/// asserted by a test (pixels never are). `layout.gap`/`.margin` are `spec.md` §5's own
/// worked example (0-64); `.speed`/`.bounce` reuse the ranges the spring code already
/// declares rather than inventing a second pair.
pub fn slider_bounds(id: &str) -> (f32, f32) {
    match KEYS.iter().find(|k| k.id == id) {
        Some(key) => key.scale,
        None => match bar_token_of(id).map(|t| t.kind) {
            Some(crate::model::bar_style::TokenKind::Whole(lo, hi, _)) => (lo as f32, hi as f32),
            _ => knob_of(id).map_or(UNSCALED, |(_, knob)| knob.scale),
        },
    }
}

/// **The table's own `'static` id for a key a window named** - `None` for an id no row of
/// [`entries`] carries.
pub fn table_id(key: &str) -> Option<&'static str> {
    entries()
        .iter()
        .find(|e| e.id == key)
        .map(|e| e.id)
        .or_else(|| crate::model::shell_config::static_key(key))
        .or_else(|| (key == crate::model::shell_config::RESET_SHELL).then_some(crate::model::shell_config::RESET_SHELL))
}

pub fn spell_cycle(cycle: &[WidthPreset]) -> String {
    cycle.iter().copied().map(width_word).collect::<Vec<_>>().join(", ")
}

pub fn spell_width(w: DefaultWidth) -> String {
    match w {
        DefaultWidth::Fraction(f) => format!("{f}"),
        preset => WIDTHS.iter().find(|s| config::parse_width(s) == Some(preset)).map_or_else(String::new, |s| s.to_string()),
    }
}

// ------------------------------------------------------------- the width-cycle chips
//
// `configurator-port/04`. The cycle always ends in full width ([`read_cycle`], and the
// file reader the same way), so the "full" chip is pinned: it never moves or goes, and
// nothing moves past it. A chip offers exactly the moves the key keeps - no button whose
// press the model would quietly undo.

/// One chip of `window.width-cycle`, and which of its buttons are live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chip {
    pub word: String,
    pub left: bool,
    pub right: bool,
    pub remove: bool,
}

/// What a press on the chips asks for. Indices are the chip's own position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipOp {
    MoveLeft(usize),
    MoveRight(usize),
    Remove(usize),
    Add,
}

const FULL: &str = "full";

/// The chips for a cycle spelled as its words ([`width_word`]), in order.
pub fn width_chips(cycle: &[String]) -> Vec<Chip> {
    let pinned = |i: usize| cycle.get(i).is_none_or(|w| w == FULL);
    (0..cycle.len())
        .map(|i| Chip {
            word: cycle[i].clone(),
            left: i > 0 && !pinned(i),
            right: !pinned(i) && !pinned(i + 1),
            remove: !pinned(i),
        })
        .collect()
}

/// Whether the trailing "+" has a width left to add.
pub fn can_add_width(cycle: &[String]) -> bool {
    WIDTHS.iter().any(|w| !cycle.iter().any(|c| c == w))
}

/// **The edit one chip press makes**, or `None` for a press the chip does not offer.
/// Add takes the first width missing, in preset order, and puts it before full.
pub fn width_cycle_edit(cycle: &[String], op: ChipOp) -> Option<Value> {
    let chips = width_chips(cycle);
    let mut next = cycle.to_vec();
    match op {
        ChipOp::MoveLeft(i) if chips.get(i)?.left => next.swap(i - 1, i),
        ChipOp::MoveRight(i) if chips.get(i)?.right => next.swap(i, i + 1),
        ChipOp::Remove(i) if chips.get(i)?.remove => {
            next.remove(i);
        }
        ChipOp::Add => {
            let missing = WIDTHS.iter().find(|w| !cycle.iter().any(|c| c == *w))?;
            let at = next.iter().position(|w| w == FULL).unwrap_or(next.len());
            next.insert(at, missing.to_string());
        }
        _ => return None,
    }
    Some(Value::Text(next.join(", ")))
}

// ---------------------------------------------------------------- the named records
//
// `configurator-port/06`. The Named card's two lists, as rows of records. A row shows what
// [`workspace_records`] says; each press is one [`workspace_edit`] / [`column_edit`] - the
// whole list with one thing changed, or `None` for a press the list cannot take.

/// What a press on a record row asks for. Indices are the record's position; for
/// `Output`, the option's position in [`WorkspaceRecord::outputs`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecordOp {
    Add,
    Remove(usize),
    Rename(usize, String),
    Slot(usize, usize),
    Output(usize, usize),
    Tabbed(usize, bool),
}

/// One named workspace as its row shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceRecord {
    pub name: String,
    /// The slot it takes - the file's, or where it sits today when the file gives none.
    pub slot: Option<usize>,
    /// The ten slots of its monitor, each with the name that holds it (`3 · web`).
    pub slots: Vec<String>,
    /// "Primary monitor", then the monitors connected now (the primary marked, see
    /// [`monitor_word`]), then - kept, and marked - a monitor the record names that is not
    /// connected.
    pub outputs: Vec<String>,
    pub output: usize,
    pub unfamiliar: bool,
}

const PRIMARY_MONITOR: &str = "Primary monitor";

/// How a monitor list marks the primary - the list's word only, never the file's.
const PRIMARY_MARK: &str = " (primary)";

/// What a monitor list stores for a monitor: its key, or its device name when it has none.
pub fn monitor_value(o: &config::Output) -> &str {
    o.key.as_deref().unwrap_or(&o.name)
}

/// A stored value as a list offers it: the monitor's label (the value itself when it has none,
/// or names no connected monitor), marked when it is the primary now.
pub fn monitor_word(value: &str, outputs: &[config::Output]) -> String {
    let Some(o) = outputs.iter().find(|o| config::same_key(monitor_value(o), value)) else { return value.to_string() };
    let word = o.label.as_deref().unwrap_or(&o.name);
    if o.primary { format!("{word}{PRIMARY_MARK}") } else { word.to_string() }
}

/// [`contain_choice`] over the connected monitors' values. A kept value that still names a
/// connected monitor (a `\\.\DISPLAYn` against a keyed one) is shown as written, not alarmed.
pub fn contain_monitor(outputs: &[config::Output], live: &str) -> Vec<(String, bool)> {
    let values: Vec<String> = outputs.iter().map(|o| monitor_value(o).to_string()).collect();
    let mut out = contain_choice(&values, live);
    if let Some(last) = out.last_mut() {
        last.1 &= !outputs.iter().any(|o| config::matches_output(o, live));
    }
    out
}

/// The value stored for a monitor list's shown word - the label's monitor, or the word with
/// the primary's mark taken off.
pub fn stored_monitor(word: &str, outputs: &[config::Output]) -> String {
    match outputs.iter().map(monitor_value).find(|v| monitor_word(v, outputs) == word) {
        Some(v) => v.to_string(),
        None => word.strip_suffix(PRIMARY_MARK).unwrap_or(word).to_string(),
    }
}

/// One of a monitor's ten slots as a list shows it: its number, and its holder's name.
pub fn slot_label(slot: usize, name: Option<&str>) -> String {
    match name {
        Some(n) => format!("{} \u{00B7} {n}", slot + 1),
        None => (slot + 1).to_string(),
    }
}

pub fn workspace_records(list: &[NamedWorkspace], outputs: &[config::Output]) -> Vec<WorkspaceRecord> {
    let places = config::place_workspaces(list, outputs).0;
    list.iter()
        .map(|w| {
            let live = w.output.as_deref().unwrap_or("");
            let choices = contain_monitor(outputs, live);
            let output = choices.iter().position(|(n, _)| config::same_key(n, live) && !live.trim().is_empty()).map_or(0, |i| i + 1);
            WorkspaceRecord {
                name: w.name.clone(),
                slot: w.slot.or_else(|| places.iter().find(|p| p.2 == w.name).map(|p| p.1)),
                slots: config::slot_names(list, outputs, w.output.as_deref())
                    .iter()
                    .enumerate()
                    .map(|(s, n)| slot_label(s, n.as_deref()))
                    .collect(),
                outputs: std::iter::once(PRIMARY_MONITOR.to_string())
                    .chain(choices.iter().map(|(n, odd)| if *odd { format!("{n} (unfamiliar)") } else { monitor_word(n, outputs) }))
                    .collect(),
                output,
                unfamiliar: choices.iter().any(|(_, odd)| *odd),
            }
        })
        .collect()
}

pub fn workspace_edit(list: &[NamedWorkspace], outputs: &[config::Output], op: RecordOp) -> Option<Value> {
    let mut next = list.to_vec();
    match op {
        RecordOp::Add => {
            let slot = config::slot_names(list, outputs, None).iter().position(Option::is_none).unwrap_or(SLOTS - 1);
            let name = first_free_name("Workspace", list.iter().map(|w| w.name.as_str()));
            next.push(NamedWorkspace { name, output: None, slot: Some(slot) });
        }
        RecordOp::Rename(i, name) => next.get_mut(i)?.name = renamed(&list.get(i)?.name, &name)?,
        RecordOp::Slot(i, s) if s < SLOTS => next.get_mut(i)?.slot = Some(s),
        RecordOp::Output(i, k) => {
            let w = next.get_mut(i)?;
            w.output = match k {
                0 => None,
                k => Some(contain_monitor(outputs, w.output.as_deref().unwrap_or("")).get(k - 1)?.0.clone()),
            };
        }
        RecordOp::Remove(i) if i < next.len() => {
            next.remove(i);
        }
        _ => return None,
    }
    (next != list).then_some(Value::Workspaces(next))
}

pub fn column_edit(list: &[NamedColumn], op: RecordOp) -> Option<Value> {
    let mut next = list.to_vec();
    match op {
        RecordOp::Add => {
            let name = first_free_name("Column", list.iter().map(|c| c.name.as_str()));
            next.push(NamedColumn { name, tabbed: false });
        }
        RecordOp::Rename(i, name) => next.get_mut(i)?.name = renamed(&list.get(i)?.name, &name)?,
        RecordOp::Tabbed(i, on) => next.get_mut(i)?.tabbed = on,
        RecordOp::Remove(i) if i < next.len() => {
            next.remove(i);
        }
        _ => return None,
    }
    (next != list).then_some(Value::Columns(next))
}

/// A new record's name: `"{stem} N"`, the first N from 1 no record already carries - a
/// real name at once, since a nameless record is no declaration.
fn first_free_name<'a>(stem: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    (1..)
        .map(|n| format!("{stem} {n}"))
        .find(|name| !taken.clone().any(|t| t.trim().eq_ignore_ascii_case(name)))
        .unwrap_or_default()
}

/// The typed name, trimmed; `None` when it is empty (a name cannot be cleared away) or
/// unchanged.
fn renamed(old: &str, typed: &str) -> Option<String> {
    let name = typed.trim();
    (!name.is_empty() && name != old).then(|| name.to_string())
}

// ------------------------------------------------------------------- one edit, applied

pub fn edit(cfg: &mut Config, id: &str, value: &Value) -> bool {
    if id.starts_with("rule.") {
        return rule_editor::edit(cfg, id, value);
    }
    if let Some(key) = KEYS.iter().find(|k| k.id == id) {
        let done = (key.set)(cfg, value);
        if done {
            crate::model::shell_config::drop_alias(cfg, id);
        }
        return done;
    }
    if id == crate::model::shell_config::RESET_SHELL {
        cfg.reset_shell();
        return true;
    }
    if id.starts_with("shell.") {
        let text = match value {
            Value::Chosen(w) => (*w).to_string(),
            Value::Text(t) => t.clone(),
            Value::Flag(b) => b.to_string(),
            Value::Widgets(l) => return crate::model::shell_config::set_widgets(cfg, id, l),
            Value::Widget(op) if id == crate::model::shell_config::WIDGETS => {
                return crate::model::shell_config::edit_widgets(cfg, op)
            }
            _ => return false,
        };
        return crate::model::shell_config::edit(cfg, id, &text);
    }
    if id.starts_with("bar.") {
        if let Some(done) = bar_edit(cfg, id, value) {
            if done {
                crate::model::shell_config::drop_alias(cfg, id);
            }
            return done;
        }
    }
    match id {
        // **Cancel replaces the whole value rather than unwinding the keys**
        // (`niriwin-rules/spec.md` R-12): the snapshot is a `Config`, so putting it back
        // is an assignment, and every reader downstream sees exactly the state the file
        // was last written from.
        CANCEL => match value {
            Value::Whole(restored) => {
                *cfg = (**restored).clone();
                true
            }
            _ => false,
        },
        "workspace" => match value {
            Value::Text(t) => {
                cfg.workspaces = read_workspaces(t);
                true
            }
            // A record with no name is no declaration (the file reader skips one too).
            Value::Workspaces(list) if list.iter().all(|w| !w.name.trim().is_empty()) => {
                cfg.workspaces.clone_from(list);
                true
            }
            _ => false,
        },
        "column" => match value {
            Value::Text(t) => {
                cfg.columns = read_columns(t);
                true
            }
            Value::Columns(list) if list.iter().all(|c| !c.name.trim().is_empty()) => {
                cfg.columns.clone_from(list);
                true
            }
            _ => false,
        },
        BINDINGS_CHORD => match value {
            Value::Bound { action, chord } => {
                match (config::parse_action(action), read_bound(chord)) {
                    // **An unchanged chord is no edit**: the table the program runs with is
                    // the same afterwards, so nothing is written and nothing counts.
                    (Some(_), Some(bound)) => {
                        let (before, binds) = (effective_bindings(cfg), cfg.binds.clone());
                        bind(cfg, action, bound);
                        let changed = effective_bindings(cfg) != before;
                        if !changed {
                            cfg.binds = binds;
                        }
                        changed
                    }
                    _ => false,
                }
            }
            _ => false,
        },
        other => movement(cfg, other, value),
    }
}

fn corner(value: &Value, set: &mut config::Corners, which: usize) -> bool {
    let mut on = set.has(which);
    let ok = flag(value, &mut on);
    *set = set.with(which, on);
    ok
}

fn corner_effect(value: &Value, set: &mut config::CornerEffects, which: usize) -> bool {
    let mut on = set.has(which);
    let ok = flag(value, &mut on);
    *set = set.with(which, on);
    ok
}

fn flag(value: &Value, slot: &mut bool) -> bool {
    match value {
        Value::Flag(b) => {
            *slot = *b;
            true
        }
        _ => false,
    }
}

fn movement(cfg: &mut Config, id: &str, value: &Value) -> bool {
    match knob_of(id) {
        Some((movement, knob)) => (knob.set)((movement.get_mut)(&mut cfg.animations), value),
        None => false,
    }
}

/// **A chord as the Bindings field spells it**: `Some(None)` for empty or `none` (no chord),
/// `Some(Some(c))` for a chord, `None` for text that is neither.
pub fn read_bound(text: &str) -> Option<Option<Chord>> {
    match text.trim() {
        t if t.is_empty() || t.eq_ignore_ascii_case("none") => Some(None),
        t => config::parse_chord(t).map(Some),
    }
}

fn bind(cfg: &mut Config, action: &str, chord: Option<Chord>) {
    match cfg.binds.iter_mut().find(|(a, _)| a == action) {
        Some(slot) => slot.1 = chord,
        None => cfg.binds.push((action.to_string(), chord)),
    }
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

fn whole(value: &Value) -> Option<f64> {
    number(value).filter(|n| *n >= 0.0 && n.fract() == 0.0)
}

fn whole_in(value: &Value, range: (f32, f32)) -> Option<u32> {
    whole(value).filter(|n| in_range(*n, range)).map(|n| n as u32)
}

/// A number for a key of `kind` inside `range`: whole for pixels.
fn ranged(value: &Value, kind: Kind, range: (f32, f32)) -> Option<f64> {
    match kind {
        Kind::Pixels => whole(value),
        _ => number(value),
    }
    .filter(|n| in_range(*n, range))
}

/// The word a choice control reports.
fn chosen(value: &Value) -> Option<&'static str> {
    match value {
        Value::Chosen(w) => Some(w),
        _ => None,
    }
}

/// Free text, trimmed; empty is a value too.
fn typed(value: &Value) -> Option<String> {
    match value {
        Value::Text(t) => Some(t.trim().to_string()),
        _ => None,
    }
}

fn rgb_of(value: &Value) -> Option<u32> {
    match value {
        Value::Text(t) => config::parse_rgb(t),
        _ => None,
    }
}

fn in_range(n: f64, range: (f32, f32)) -> bool {
    n >= range.0 as f64 && n <= range.1 as f64
}

fn read_cycle(text: &str) -> Option<Vec<WidthPreset>> {
    let mut cycle: Vec<WidthPreset> = Vec::new();
    for entry in text.split(',') {
        if let Some(DefaultWidth::Preset(p)) = config::parse_width(entry) {
            if !cycle.contains(&p) {
                cycle.push(p);
            }
        }
    }
    if cycle.is_empty() {
        return None;
    }
    if cycle.last() != Some(&WidthPreset::Full) {
        cycle.retain(|p| *p != WidthPreset::Full);
        cycle.push(WidthPreset::Full);
    }
    Some(cycle)
}

pub fn read_workspaces(text: &str) -> Vec<NamedWorkspace> {
    let mut out = Vec::new();
    for entry in text.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let (entry, slot) = match entry.rsplit_once('#') {
            Some((e, n)) => (e, label_slot(n)),
            None => (entry, None),
        };
        let (name, output) = match entry.split_once('@') {
            Some((n, o)) => (n.trim(), Some(o.trim().to_string())),
            None => (entry.trim(), None),
        };
        if name.is_empty() {
            continue;
        }
        out.push(NamedWorkspace { name: name.to_string(), output: output.filter(|o| !o.is_empty()), slot });
    }
    out
}

pub fn read_columns(text: &str) -> Vec<NamedColumn> {
    let mut out = Vec::new();
    for entry in text.split(',') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        let (name, mode) = match entry.split_once(':') {
            Some((n, m)) => (n.trim(), m.trim()),
            None => (entry, ""),
        };
        if name.is_empty() {
            continue;
        }
        out.push(NamedColumn { name: name.to_string(), tabbed: mode.eq_ignore_ascii_case("tabbed") });
    }
    out
}

/// `name@output#slot`, the slot 1-based as the file spells it; either tail absent when
/// the workspace does not say it. The inverse of [`read_workspaces`] (moved from the old
/// window's shell code by `configurator-port/03`).
pub fn spell_workspaces(list: &[NamedWorkspace]) -> String {
    list.iter()
        .map(|w| {
            let mut s = w.name.clone();
            if let Some(o) = &w.output {
                s = format!("{s}@{o}");
            }
            if let Some(n) = w.slot {
                s = format!("{s}#{}", n + 1);
            }
            s
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// ------------------------------------------------------------------ one save, written

/// Keys of older files that a read maps to a new home and a save takes out.
const OLD_KEYS: [&str; 7] =
    ["bar.enabled", "bar.height", "frame.thickness", "frame.bar-width", "frame.anim-scale", "frame.tray-mode", "bar.widgets"];

/// **Where the file keeps a key** (ADR 0012): `[bar]` and `[frame]` are old sections. The preset and
/// the tokens are `[shell.tokens]`, the frame's own keys `[shell]`, the dashboard's three
/// `shell.dashboard-*`; every other id is its own path.
pub fn file_key(id: &str) -> String {
    match (id.strip_prefix("bar."), id.strip_prefix("frame.")) {
        (Some(token), _) => format!("shell.tokens.{token}"),
        (_, Some(key)) => crate::model::frame_config::shell_key(key),
        _ => id.to_string(),
    }
}

/// The keys of `[frame]` that the table does not hold, written by `save` all the same: the old
/// place, the new one, and the value as the file spells it.
fn moved_frame_keys(cfg: &Config) -> [(&'static str, String, String); 3] {
    let f = &cfg.frame;
    [
        ("frame.workspaces", file_key("frame.workspaces"), f.workspaces.to_string()),
        (
            "frame.brightness-schedule",
            file_key("frame.brightness-schedule"),
            format!("[{}]", f.brightness_schedule.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")),
        ),
        ("frame.brightness-auto", file_key("frame.brightness-auto"), f.brightness_auto.to_string()),
    ]
}

pub fn save(cfg: &Config, text: &str) -> Option<String> {
    if !config::parses(text) {
        return None;
    }
    let shipped = Config::default();
    let mut out = text.to_string();
    // The old keys were read into the new form (`shell.<side>.state|thickness`, `animations.scale`,
    // the widgets); a save writes only that, and the old ones do not come back.
    for old in OLD_KEYS {
        out = config::remove_key(&out, old)?;
    }
    for key in saved_keys() {
        // The four corner switches are one list, the six corner effects another, the four
        // sides one `margin`: written below.
        if key.starts_with("hot-corners.") || key.starts_with("hot-corner-effects.") || key.starts_with("layout.margin-") {
            continue;
        }
        // The widget list is written edge by edge, below.
        if key == "bar.widgets" {
            continue;
        }
        let path = file_key(&key);
        // A drawer's switch is `shell.<drawer>`, written with the shell's own keys below.
        let drawer = key.strip_prefix("frame.").is_some_and(|d| crate::model::shell_config::DRAWERS.contains(&d));
        if path != key {
            out = config::remove_key(&out, &key)?;
        }
        // `[window]`'s opacity is Amber's: any other shell's is in its own table, below.
        let amber;
        let cfg = if key.ends_with("active-opacity") {
            let mut c = cfg.clone();
            c.frame.skin = crate::model::skin::Skin::Amber;
            amber = c;
            &amber
        } else {
            cfg
        };
        let Some(now) = spelled(cfg, &key).filter(|_| !drawer) else {
            continue;
        };
        // A style token is "the preset's own" when it equals the preset's value - the
        // shipped default of a token is whatever the chosen board says (ADR 0008).
        let base = match (bar_token_of(&key), key.as_str()) {
            (Some(t), _) => {
                use crate::model::bar_style as bs;
                let theme = if t.name == "theme" { bs::Theme::Dark } else { cfg.bar_style.theme };
                Config { bar_preset: cfg.bar_preset, bar_style: bs::preset(cfg.bar_preset, theme), ..Config::default() }
            }
            _ => shipped.clone(),
        };
        // An explicit `hide-taskbar = true` is the shipped value and still the owner's word.
        let said = key == "frame.hide-taskbar" && cfg.frame.hide_taskbar_set;
        if !said && !config::holds_key(&out, &path) && spelled(&base, &key).as_deref() == Some(&*now) {
            continue;
        }
        out = config::write_key(&out, &path, &now)?;
    }
    for ((old, path, now), (_, _, same)) in moved_frame_keys(cfg).into_iter().zip(moved_frame_keys(&shipped)) {
        out = config::remove_key(&out, old)?;
        if config::holds_key(&out, &path) || now != same {
            out = config::write_key(&out, &path, &now)?;
        }
    }
    // **The new-shape keys**: written when the owner set them, and only when they say something
    // the layout and the old keys do not already say. A key the owner reset is taken out.
    // (The old `[frame]` drawer switches are gone from the text by now: they say nothing of their own.)
    let bare = Config { shell_file: Default::default(), frame: Default::default(), ..cfg.clone() };
    for id in crate::model::shell_config::keys() {
        match crate::model::shell_config::file_value(cfg, &id) {
            Some(now) => {
                if config::holds_key(&out, &id) || crate::model::shell_config::resolved_value(&bare, &id).as_deref() != Some(&*now) {
                    out = config::write_key(&out, &id, &now)?;
                }
            }
            None => out = config::remove_key(&out, &id)?,
        }
        // What a skin kept of its own (ADR 0022) is folded in on the read; its edges go as whole tables.
        let kept = id.trim_start_matches("shell.").split('.').next().unwrap_or_default();
        for skin in crate::model::skin::SKINS.into_iter().filter(|k| k.own()) {
            out = config::remove_key(&out, &format!("shell.{}.{kept}", skin.word()))?;
        }
    }
    for (skin, said) in crate::model::skin::SKINS.into_iter().zip(cfg.own_opacity) {
        for (key, now) in crate::model::shell_config::OPACITY_KEYS.into_iter().zip(said) {
            let path = format!("shell.{}.{key}", skin.word());
            out = match now {
                Some(n) => config::write_key(&out, &path, &n.to_string())?,
                None => config::remove_key(&out, &path)?,
            };
        }
    }
    // **The retired layout keys** are read, never written: `[shell] kind` and the stashes go.
    out = config::remove_key(&out, "shell.kind")?;
    out = config::remove_key(&out, "shell.layouts")?;
    // The Frame look's keys are retired with it, in both of their homes.
    for key in crate::model::frame_config::RETIRED {
        out = config::remove_key(&out, &format!("shell.{key}"))?;
        out = config::remove_key(&out, &format!("frame.{key}"))?;
    }
    out = config::remove_key(&out, "shell.style")?;
    // A drawer the table's row switched off stays off in the file, in the Bar layout too, where
    // the layout alone would not say it.
    for d in crate::model::shell_config::DRAWERS.iter() {
        let off = spelled(cfg, &format!("frame.{d}")).is_some_and(|v| v == "false");
        if off && !config::holds_key(&out, &format!("shell.{d}")) {
            out = config::write_key(&out, &format!("shell.{d}"), "false")?;
        }
    }
    // **A widget list the old `[bar] widgets` said**, an edge at a time, where the edge's own list
    // does not say it and the default would say something else.
    if cfg.bar_widgets.is_some() {
        use crate::model::shell_config::{resolve, spell_list, SIDES};
        let (now, default) = (resolve(cfg), resolve(&Config { bar_widgets: None, ..cfg.clone() }));
        for side in SIDES {
            let list = &now.edge(side).widgets;
            if cfg.shell_file.widgets[side as usize].is_none() && *list != default.edge(side).widgets {
                out = config::write_key(&out, &format!("shell.{}.widgets", side.word()), &spell_list(list, &cfg.bar_style))?;
            }
        }
    }
    out = config::remove_empty_table(&out, "bar")?;
    out = config::remove_empty_table(&out, "frame")?;
    if config::holds_key(&out, "hot-corners") || cfg.hot_corners != shipped.hot_corners {
        out = write_root_key(&out, "hot-corners", &cfg.hot_corners.spelled())?;
    }
    if config::holds_key(&out, "hot-corner-effects") || cfg.corner_effects != shipped.corner_effects {
        out = write_root_key(&out, "hot-corner-effects", &cfg.corner_effects.spelled())?;
    }
    // A number while the sides agree - the old spelling - a table once they part.
    let m = cfg.margin;
    if m != Config::parse(text).margin {
        let spelling = match m == Margin::all(m.left) {
            true => format!("{}", m.left),
            false => format!(
                "{{ left = {}, right = {}, top = {}, bottom = {} }}",
                m.left, m.right, m.top, m.bottom
            ),
        };
        out = config::write_key(&out, "layout.margin", &spelling)?;
    }
    // **The two list-shaped sections a name can address.** Every array of tables was
    // outside the save until now, for want of anything a second read could grip; a named
    // workspace and a named column each carry a `name`, which is exactly that grip, so
    // both are written entry by entry through [`config::write_tables`]. `[[window-rule]]`
    // is still not here and cannot be: its entries are told apart by their criteria alone,
    // and `look/33` gave them `rules.toml` for that reason.
    out = config::write_tables(&out, "workspace", &workspace_entries(cfg))?;
    out = config::write_tables(&out, "column", &column_entries(cfg))?;
    for (action, chord) in &cfg.binds {
        let spelling = chord.map_or_else(|| "none".to_string(), config::spell_chord);
        out = config::write_key(&out, &format!("bindings.{action}"), &config::spell_string(&spelling))?;
    }
    Some(keep_line_endings(text, out))
}

/// **The line endings the file arrived with, given back.** The document model normalises
/// every `\r\n` to `\n` as it writes, so a Windows file came back with all of its line
/// endings changed - sixty-six of them on the shipped config, none of them a key anybody
/// edited. That is the same loss a dropped comment is: it is the text the user wrote, and
/// what reads it next is a diff.
///
/// The one whole-file transformation in a writer that is otherwise surgical, and it earns
/// the exception by being the *inverse* of a whole-file transformation the library already
/// applied. Normalising first makes it idempotent, so a file that somehow kept a `\r\n`
/// through the encoder does not come out with two.
pub(crate) fn keep_line_endings(before: &str, after: String) -> String {
    // The file's *own* ending, by majority rather than by presence: one stray `\r\n` among
    // sixty LF lines is a stray line and not a Windows file, and converting the other
    // fifty-nine to match it would be the very rewrite this exists to prevent.
    match before.matches("\r\n").count() * 2 > before.matches('\n').count() {
        true => after.replace("\r\n", "\n").replace('\n', "\r\n"),
        false => after,
    }
}

/// **A top-level key**, the one kind the file has no section for. A key the file holds is
/// replaced in place; a new one goes under the file's leading comment, because the
/// document model would put it above it and the comment would end up under the key.
fn write_root_key(text: &str, key: &str, value: &str) -> Option<String> {
    if config::holds_key(text, key) {
        return config::write_key(text, key, value);
    }
    let head = text
        .split_inclusive('\n')
        .take_while(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
        .map(str::len)
        .sum::<usize>();
    let (head, rest) = text.split_at(head);
    let lead = if head.is_empty() || head.ends_with('\n') { "" } else { "\n" };
    let gap = if rest.trim_start().starts_with('[') { "\n" } else { "" };
    Some(format!("{head}{lead}{key} = {value}\n{gap}{rest}")).filter(|t| config::parses(t))
}

fn spelled(cfg: &Config, id: &str) -> Option<String> {
    Some(value_of(cfg, id)?.spelled())
}

/// A `[[workspace]]` entry per named workspace, in the order the list stands - which is
/// the order the file has to show, because named workspaces occupy indices `0..n` in
/// config order and that contract is read straight off this section.
///
/// `open-on-output` is `None` when no monitor is named, and `None` means the key is
/// removed: absence is the file's only spelling of "the primary one", so a row the user
/// cleared has to reach the file as a key that is not there.
fn workspace_entries(cfg: &Config) -> Vec<Vec<(&'static str, Written)>> {
    cfg.workspaces
        .iter()
        .map(|w| {
            let output = match w.output.as_deref().filter(|o| !o.trim().is_empty()) {
                Some(name) => Written::Value(config::spell_string(name)),
                None => Written::Absent,
            };
            // The slot, 1-based as the file spells it; absent only for an entry that
            // came from the file without one and was never given one here.
            let slot = match w.slot {
                Some(n) => Written::Value((n + 1).to_string()),
                None => Written::Absent,
            };
            vec![
                ("name", Written::Value(config::spell_string(&w.name))),
                ("slot", slot),
                ("open-on-output", output),
            ]
        })
        .collect()
}

/// A `[[column]]` entry per named column.
///
/// `normal` is the *shipped* display mode - a column with no declaration at all is born
/// normal - so it is written only into a file that already names the key, exactly as a
/// scalar at its default is. Otherwise a hand-written two-line `[[column]]` would grow a
/// third line saying what it already said by silence, and `config_io::save` would never
/// again be able to answer "nothing to save" for that file.
fn column_entries(cfg: &Config) -> Vec<Vec<(&'static str, Written)>> {
    cfg.columns
        .iter()
        .map(|c| {
            let display = match c.tabbed {
                true => Written::Value(config::spell_string("tabbed")),
                false => Written::Default(config::spell_string("normal")),
            };
            vec![
                ("name", Written::Value(config::spell_string(&c.name))),
                ("display", display),
            ]
        })
        .collect()
}

fn spell_rgb(c: u32) -> String {
    config::spell_string(&format!("#{c:06X}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // **The containment rule gets its own tests** (`spec.md`, Testing Decisions): the
    // failure it guards against - a control silently eating what a person wrote by hand -
    // is destructive and silent, exactly the kind that deserves a test rather than an
    // eyeball. Both functions are pure, so the test is the function, called directly.

    /// `spec.md` §5's own worked example: a `gap = 200` file against a 0-64 slider
    /// stretches the scale to hold it rather than clamping the value to fit the scale.
    #[test]
    fn a_live_value_outside_the_scale_stretches_it() {
        assert_eq!(contain_slider((0.0, 64.0), 200.0), (0.0, 200.0));
    }

    /// The scale never shrinks past its own declared bounds just because the live value
    /// sits comfortably inside them.
    #[test]
    fn a_live_value_inside_the_scale_leaves_it_alone() {
        assert_eq!(contain_slider((0.0, 64.0), 30.0), (0.0, 64.0));
    }

    /// The stretch works at either end - a value below the declared minimum grows the
    /// scale downward, not just upward.
    #[test]
    fn a_live_value_below_the_scale_stretches_the_low_end() {
        assert_eq!(contain_slider((0.0, 64.0), -5.0), (-5.0, 64.0));
    }

    /// A rule naming a workspace absent from `[[workspace]]` - legal, since the refusal
    /// happens silently at runtime - keeps its own value in the list it is chosen from,
    /// appended in file order and marked as the one entry nothing declared.
    #[test]
    fn an_unfamiliar_value_stays_in_its_own_list_marked() {
        let declared = vec!["work".to_string(), "web".to_string()];
        let out = contain_choice(&declared, "gone");
        assert_eq!(
            out,
            vec![("work".to_string(), false), ("web".to_string(), false), ("gone".to_string(), true)]
        );
    }

    /// A value the list already declares is never duplicated, and is never marked
    /// unfamiliar just for being read back.
    #[test]
    fn a_declared_value_is_not_marked_unfamiliar() {
        let declared = vec!["work".to_string(), "web".to_string()];
        assert_eq!(
            contain_choice(&declared, "web"),
            vec![("work".to_string(), false), ("web".to_string(), false)]
        );
    }

    /// An empty live value - no rule field filled in - names nothing to keep.
    #[test]
    fn an_empty_live_value_adds_nothing() {
        let declared = vec!["work".to_string()];
        assert_eq!(contain_choice(&declared, ""), vec![("work".to_string(), false)]);
    }

    /// **Survives an edit of a neighbouring field**: nothing about the unfamiliar entry is
    /// stored, so calling this again with the same `declared`/`live` pair - exactly what
    /// redrawing after an unrelated edit does - reproduces the same list rather than
    /// having quietly dropped the entry the first draw kept.
    #[test]
    fn an_unfamiliar_value_survives_a_second_call() {
        let declared = vec!["work".to_string()];
        let first = contain_choice(&declared, "gone");
        let second = contain_choice(&declared, "gone");
        assert_eq!(first, second);
        assert!(second.iter().any(|(name, unfamiliar)| name == "gone" && *unfamiliar));
    }

    // ------------------------------------------------------------------- the presets
    //
    // **The preset tests are round-trips** (`spec.md`, Testing Decisions): apply an axis,
    // detect it, get that preset back; touch one key and get `None` ("Custom"); touch it
    // back and get the preset again. `apply_preset`/`detect_preset` are pure functions of
    // `Config` alone, so the test is the function, called directly - the same pattern
    // every test above already sets.

    #[test]
    fn every_palette_preset_round_trips() {
        for i in 0..palette_presets().len() {
            let mut cfg = Config::default();
            apply_preset(PresetAxis::Palette, i, &mut cfg);
            assert_eq!(detect_preset(PresetAxis::Palette, &cfg), Some(i));
        }
    }

    #[test]
    fn every_density_preset_round_trips() {
        for i in 0..density_presets().len() {
            let mut cfg = Config::default();
            apply_preset(PresetAxis::Density, i, &mut cfg);
            assert_eq!(detect_preset(PresetAxis::Density, &cfg), Some(i));
        }
    }

    #[test]
    fn every_motion_preset_round_trips() {
        for i in 0..motion_presets().len() {
            let mut cfg = Config::default();
            apply_preset(PresetAxis::Motion, i, &mut cfg);
            assert_eq!(detect_preset(PresetAxis::Motion, &cfg), Some(i));
        }
    }

    /// **macOS gives each movement its own feel**: all three unhurried next to Normal, the
    /// strip settling with a few pixels' give, the workspace slide calm and never past its
    /// slot, the overview zoom the springiest of the three.
    #[test]
    fn the_macos_preset_gives_each_movement_its_own_feel() {
        let i = motion_presets().iter().position(|m| m.name == "macOS").expect("a macOS preset");
        let mut cfg = Config::default();
        apply_preset(PresetAxis::Motion, i, &mut cfg);
        let a = cfg.animations;
        for m in [a.strip, a.workspace, a.overview] {
            assert!(m.enabled && m.speed < 1.0, "{m:?}");
        }
        assert!(a.strip.bounce > 0.0 && a.overview.bounce > a.strip.bounce);
        assert!(demo_path(a.workspace.speed, a.workspace.bounce, true).iter().all(|x| *x <= 1.0));
        assert!(demo_path(a.overview.speed, a.overview.bounce, true).iter().any(|x| *x > 1.0));
    }

    /// Touching one key of the axis afterwards moves the label to Custom in the same
    /// instant - and it **comes back** if the value coincides again (`spec.md` §5).
    #[test]
    fn touching_one_key_yields_custom_and_touching_it_back_yields_the_preset_again() {
        let mut cfg = Config::default();
        apply_preset(PresetAxis::Palette, 1, &mut cfg); // Nord
        assert_eq!(detect_preset(PresetAxis::Palette, &cfg), Some(1));
        let nord_accent = cfg.palette.accent;
        cfg.palette.accent = 0x00_11_22;
        assert_eq!(detect_preset(PresetAxis::Palette, &cfg), None);
        cfg.palette.accent = nord_accent;
        assert_eq!(detect_preset(PresetAxis::Palette, &cfg), Some(1));
    }

    /// The same round trip, for density: nudging the margin off the preset's own value
    /// and back.
    #[test]
    fn a_density_preset_survives_the_same_round_trip() {
        let mut cfg = Config::default();
        apply_preset(PresetAxis::Density, 0, &mut cfg); // Compact
        assert_eq!(detect_preset(PresetAxis::Density, &cfg), Some(0));
        let margin = cfg.margin;
        cfg.margin.left += 1.0;
        assert_eq!(detect_preset(PresetAxis::Density, &cfg), None);
        cfg.margin = margin;
        assert_eq!(detect_preset(PresetAxis::Density, &cfg), Some(0));
    }

    /// **Normal is asserted against the shipped defaults themselves, not against
    /// transcribed numerals** (`spec.md` §5, Testing Decisions) - the assertion that
    /// catches a moved default (bar height 28 → 32, ticket `19`) if anyone ever
    /// re-transcribes this row instead of generating it.
    #[test]
    fn normal_density_is_the_shipped_defaults_themselves() {
        let shipped = Config::default();
        let normal = &density_presets()[1];
        assert_eq!(normal.name, "Normal");
        assert_eq!(normal.gap, shipped.gap);
        assert_eq!(normal.margin, shipped.margin);
        assert_eq!(normal.ring, shipped.ring);
        assert_eq!(normal.tab_strip, shipped.tab_strip);
        assert_eq!(normal.bar_height, shipped.top_height());
    }

    /// **Every density preset satisfies `margin ≥ ring` by construction** (`spec.md` §5):
    /// not hoped for, checked here directly against the table itself.
    #[test]
    fn every_density_preset_keeps_the_margin_at_least_the_ring() {
        for d in density_presets() {
            let m = d.margin;
            for side in [m.left, m.right, m.top, m.bottom] {
                assert!(side >= d.ring, "{}: margin {} < ring {}", d.name, side, d.ring);
            }
        }
    }

    /// No motion is the one preset whose demonstration must not spring: `enabled` alone
    /// tells [`crate::shell::motion::reduced`] to stop everything, and the round trip
    /// above already proves the numbers it carries are a complete, detectable value.
    #[test]
    fn no_motion_disables_every_movement() {
        let mut cfg = Config::default();
        apply_preset(PresetAxis::Motion, 0, &mut cfg);
        assert!(!cfg.animations.strip.enabled);
        assert!(!cfg.animations.workspace.enabled);
        assert!(!cfg.animations.overview.enabled);
    }

    // ---------------------------------------------------------------- the bindings rail
    //
    // Moved with `filtered_bindings` from the shell (`configurator-port/02`), bodies
    // unchanged.

    fn lines() -> Vec<String> {
        vec![
            "focus-column 1 = Alt+1".to_string(),
            "focus-column 2 = none".to_string(),
            "close-window = Alt+Q".to_string(),
        ]
    }

    #[test]
    fn an_empty_filter_keeps_every_entry_in_file_order() {
        assert_eq!(filtered_bindings(&lines(), ""), vec![0, 1, 2]);
    }

    #[test]
    fn the_filter_matches_the_verb_and_not_the_chord() {
        assert_eq!(filtered_bindings(&lines(), "alt"), Vec::<usize>::new());
        assert_eq!(filtered_bindings(&lines(), "focus"), vec![0, 1]);
    }

    #[test]
    fn the_filter_is_case_insensitive() {
        assert_eq!(filtered_bindings(&lines(), "CLOSE"), vec![2]);
    }

    #[test]
    fn a_filter_matching_nothing_yields_an_empty_list() {
        assert_eq!(filtered_bindings(&lines(), "quit"), Vec::<usize>::new());
    }

    #[test]
    fn surrounding_whitespace_in_the_filter_is_ignored() {
        assert_eq!(filtered_bindings(&lines(), "  close  "), vec![2]);
    }

    // ------------------------------------------------ workspace slots (`workspace-slots`)
    // Moved with their functions from the retired Direct2D window's shell tests (`configurator-port/03`).

    fn slotted(name: &str, output: Option<&str>, slot: usize) -> NamedWorkspace {
        NamedWorkspace { name: name.into(), output: output.map(str::to_string), slot: Some(slot) }
    }

    /// R-03: a record's slot survives the text form the record edit crosses the seam in,
    /// and reaches the file as `slot = N`, 1-based.
    #[test]
    fn a_workspace_slot_round_trips_through_the_record_text_and_into_the_file() {
        let list = vec![
            slotted("web", Some(r"\\.\DISPLAY2"), 2),
            slotted("chat", None, 9),
            NamedWorkspace { name: "old".into(), output: None, slot: None },
        ];
        assert_eq!(read_workspaces(&spell_workspaces(&list)), list);

        let cfg = Config { workspaces: list, ..Config::default() };
        let text = save(&cfg, "").expect("saves");
        let back = Config::parse(&text);
        assert_eq!(back.workspaces, cfg.workspaces, "{text}");
        assert!(text.contains("slot = 3"), "{text}");
    }

    #[test]
    fn a_label_names_its_slot_by_the_number_it_starts_with() {
        assert_eq!(label_slot("1"), Some(0));
        assert_eq!(label_slot("10 \u{00B7} web"), Some(9));
        assert_eq!(label_slot("11"), None);
        assert_eq!(label_slot("0"), None);
        assert_eq!(label_slot("web"), None);
        assert_eq!(label_slot(""), None);
    }
}
