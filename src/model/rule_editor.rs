//! **The Rules editor's logic** (`configurator-port/02`): everything the Rules tab knows
//! about a rule that is not drawing - the rail's rows, the rule-shaped edits, the conflicts, the pick card's conditions,
//! Copy as TOML and the one-level delete Undo. The Slint window (`crate::shell::config_ui`)
//! calls these and owns none of them.
//!
//! [`edit`] is reached through [`crate::model::settings::edit`], the one edit door: every `rule.*` id is
//! routed here.

use crate::model::attrs::Identity;
use crate::model::config::{self, Config, CornerShape, DefaultWidth, NamedWorkspace};
use crate::model::rules::{self, Anchor, Field, Op, Properties, Rule};
use crate::model::settings::{label_slot, spell_width, Value, WIDTHS};

// ------------------------------------------------------------------------- the rule ids

pub const RULE_NAME: &str = "rule.name";
pub const RULE_CONDITIONS: &str = "rule.conditions";
/// The "ANY OF THESE" entries, replaced as a whole ([`Value::Conditions`]).
pub const RULE_ANY_OF: &str = "rule.any-of";
/// "Or" on a condition list with no block: its last row becomes the block's first entry.
pub const RULE_OR: &str = "rule.or";
/// An entry taken out of the block ([`Value::Selected`] of its row); one left is a plain condition.
pub const RULE_ANY_OF_REMOVE: &str = "rule.any-of-remove";
pub const RULE_NEW: &str = "rule.new";
pub const RULE_DELETE: &str = "rule.delete";
/// The one-level Undo of a delete ([`Value::RestoredRule`]).
pub const RULE_UNDO: &str = "rule.undo";
/// A rule moved to another place in the priority order ([`Value::Ruled`] at the index it
/// leaves, carrying [`Value::Selected`] of the index it lands on).
pub const RULE_MOVE: &str = "rule.move";
/// **Tile, Float or Exclude, as one word** (`niriwin-rules/spec.md` R-06) over the two
/// flags `exclude` and `floating` the model has always kept. [`edit`] answers it by
/// writing those two, which is why choosing one word can clear the other flag.
pub const RULE_ACTION: &str = "rule.action";
/// `open-on-output` - the monitor a window is born on (`niriwin-rules/spec.md` R-07).
pub const RULE_MONITOR: &str = "rule.open-on-output";
/// The four halves of a floated window's birth rectangle (R-08); [`edit`] folds a pair
/// back into the one `(i32, i32)` the model keeps.
pub const RULE_FLOAT_W: &str = "rule.floating-w";
pub const RULE_FLOAT_H: &str = "rule.floating-h";
pub const RULE_FLOAT_X: &str = "rule.floating-x";
pub const RULE_FLOAT_Y: &str = "rule.floating-y";
/// `corners` - the shape DWM draws the window with, `round`, `small` or `square`.
pub const RULE_CORNERS: &str = "rule.corners";
/// `active-opacity` / `inactive-opacity` - the two halves of the Opacity effect, each its own tick box.
/// Text: empty clears, `on` takes the Appearance value, a number is clamped into [`config::OPACITY`].
pub const RULE_ACTIVE_OPACITY: &str = "rule.active-opacity";
pub const RULE_INACTIVE_OPACITY: &str = "rule.inactive-opacity";
/// The Opacity effect as a whole: `on` ticks both halves at the Appearance values, empty clears both.
pub const RULE_OPACITY: &str = "rule.opacity";
/// `relative-to` - what the position above is counted from; one of [`Anchor::ALL`]'s words,
/// empty for the default.
pub const RULE_ANCHOR: &str = "rule.relative-to";

/// The four words [`RULE_ACTION`] holds. Index 0 is Tile, 1 is Float, 2 is Exclude and
/// 3 is Sticky (a float with `sticky = true`), 4 is Fullscreen (a column with
/// `open-fullscreen = true`); [`rule_action`] and [`edit`] address them by index. A rule
/// saying nothing about its window's layer has none.
pub const ACTIONS: [&str; 5] = ["Tile", "Float", "Exclude", "Sticky", "Fullscreen"];

/// **The Layer control's segments** and the [`RULE_ACTION`] word each one writes (empty
/// clears): `Default` is a rule saying nothing, `Don't manage` is Exclude.
pub const LAYERS: [(&str, &str); 6] = [
    ("Default", ""),
    ("Tile", "Tile"),
    ("Float", "Float"),
    ("Sticky", "Sticky"),
    ("Fullscreen", "Fullscreen"),
    ("Don't manage", "Exclude"),
];

/// The "at birth" properties, in the panel's order.
pub const AT_BIRTH: [&str; 3] = ["rule.open-on-workspace", "rule.default-width", "rule.open-in-column"];

/// The "always" flags - the predicate properties.
pub const ALWAYS: [&str; 5] = ["rule.exclude", "rule.floating", "rule.inhibit-binds", "rule.sticky", "rule.hold-focus"];

/// **The `rule.*` id a panel control named, as the editor's own `'static` string** - `None`
/// for an id no panel control carries.
pub fn rule_id(key: &str) -> Option<&'static str> {
    [RULE_NAME, RULE_ACTION, RULE_MONITOR, RULE_FLOAT_W, RULE_FLOAT_H, RULE_FLOAT_X, RULE_FLOAT_Y, RULE_ANCHOR, RULE_CORNERS, RULE_ACTIVE_OPACITY, RULE_INACTIVE_OPACITY]
        .into_iter()
        .chain(AT_BIRTH)
        .find(|id| *id == key)
}

/// **Eight words over four operators and one negation flag** (`niriwin-rules/spec.md`
/// R-10): what a condition row's operator drop-down offers, the four positives then their
/// four negatives. Moved from the retired Direct2D window (`configurator-port/10`).
pub const OPERATORS: [(&str, Op, bool); 8] = [
    ("Equals", Op::Equals, false),
    ("Contains", Op::Contains, false),
    ("Starts with", Op::StartsWith, false),
    ("Ends with", Op::EndsWith, false),
    ("Does not equal", Op::Equals, true),
    ("Does not contain", Op::Contains, true),
    ("Does not start with", Op::StartsWith, true),
    ("Does not end with", Op::EndsWith, true),
];

// ------------------------------------------------------------------ the panel, as data

/// **One condition row as the panel shows it**: indexes into [`Field::ALL`] and
/// [`OPERATORS`], and the needle as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConditionRow {
    pub field: usize,
    pub operator: usize,
    pub needle: String,
}

/// **One rule as the Rules tab shows it** (`configurator-port/10`): its rail row, its
/// panel's values - every field computed here, so the
/// window only maps it. The workspace cell is not here: its ten slots are the connected
/// monitors', which the shell knows ([`workspace_cell`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RulePanel {
    /// The rail's first line: the rule's name, or what it catches.
    pub title: String,
    /// The rail's second line: what the rule does ([`rule_consequence`]).
    pub detail: String,
    /// The executable the rail's icon is read from.
    pub exe: Option<String>,
    /// NAME as typed - empty for a rule without one.
    pub name: String,
    /// One of [`ACTIONS`], or `None` for a rule saying nothing about the layer.
    pub action: Option<&'static str>,
    /// WIDTH: one of [`WIDTHS`], a fraction none of them names, or empty.
    pub width: String,
    pub column: String,
    pub monitor: String,
    /// The birth rectangle: width, height, x, y - empty where the rule says nothing.
    pub float: [String; 4],
    /// `relative-to` as written, empty when the rule names none.
    pub anchor: String,
    pub conditions: Vec<ConditionRow>,
    /// The "ANY OF THESE" entries; empty for a rule without a block.
    pub any_of: Vec<ConditionRow>,
    /// The exceptions, in written order - the order the card shows them and the engine tries them.
    pub exceptions: Vec<ExceptionPanel>,
}

/// What an empty exception tells its owner.
pub const EMPTY_EXCEPTION_HINT: &str = "Add a condition, or pick a window to match its title.";

/// **One effect row of an exception's sub-card**: its own, or the parent's it does not set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExceptionEffect {
    pub effect: RuleEffect,
    /// The value as the row reads it: `Float`, `chat`, `1/2`, `on`.
    pub value: String,
    pub inherited: bool,
}

/// **One exception as the card shows it** (`rule-exceptions/04`).
#[derive(Clone, Debug, PartialEq)]
pub struct ExceptionPanel {
    pub conditions: Vec<ConditionRow>,
    pub any_of: Vec<ConditionRow>,
    /// Its own effects, then - unless it is Don't manage - the parent's it leaves unset, in the
    /// panel's order.
    pub effects: Vec<ExceptionEffect>,
    /// The line under an inherited row: `Same as <parent> \u{00B7} pick a value to change it here`.
    pub note: String,
    /// Set instead of the inherited rows when the exception's Layer is Don't manage.
    pub alone: Option<String>,
    /// Set while the exception has no condition.
    pub hint: Option<&'static str>,
    /// What its controls show: its own properties, the parent's under each inherited row.
    pub shown: Properties,
    /// The Float rectangle is the parent's (greyed), not the exception's own.
    pub float_inherited: bool,
}

/// **The values a rule's (or an exception's) effect controls read** from its properties, as
/// words: the one place both build them.
#[derive(Clone, Debug, PartialEq)]
pub struct EffectValues {
    pub action: Option<&'static str>,
    pub width: String,
    pub column: String,
    pub monitor: String,
    /// Width, height, x, y - empty where nothing is said.
    pub float: [String; 4],
    pub anchor: String,
}

pub fn effect_values(p: &Properties) -> EffectValues {
    let half = |pair: Option<(i32, i32)>, first: bool| pair.map(|(a, b)| if first { a } else { b }.to_string()).unwrap_or_default();
    EffectValues {
        action: rule_action(p),
        width: match (p.width, width_segment(p.width)) {
            (_, Some(i)) => WIDTHS[i].to_string(),
            (Some(w), None) => spell_width(w),
            (None, None) => String::new(),
        },
        column: p.column.clone().unwrap_or_default(),
        monitor: p.output.clone().unwrap_or_default(),
        float: [half(p.float_size, true), half(p.float_size, false), half(p.float_pos, true), half(p.float_pos, false)],
        anchor: p.float_anchor.map_or("", Anchor::word).to_string(),
    }
}

/// An effect's value in words, for a row that only reads it.
fn effect_value(effect: RuleEffect, p: &Properties) -> String {
    match effect {
        RuleEffect::Layer => rule_action(p).unwrap_or_default().to_string(),
        RuleEffect::Workspace => p.workspace.clone().or_else(|| p.slot.map(|s| (s + 1).to_string())).unwrap_or_default(),
        RuleEffect::Monitor => p.output.clone().unwrap_or_default(),
        RuleEffect::Column => p.column.clone().unwrap_or_default(),
        RuleEffect::Width => p.width.map(spell_width).unwrap_or_default(),
        RuleEffect::Keys | RuleEffect::HoldFocus => "on".to_string(),
        RuleEffect::Corners => p.corners.map_or("", |c| c.word()).to_string(),
        RuleEffect::Opacity => opacity_words(p),
    }
}

fn condition_rows(criteria: &[rules::Criterion]) -> Vec<ConditionRow> {
    criteria
        .iter()
        .map(|c| ConditionRow {
            field: Field::ALL.iter().position(|f| *f == c.field()).unwrap_or(0),
            operator: OPERATORS.iter().position(|(_, o, n)| *o == c.op() && *n == c.negated()).unwrap_or(0),
            needle: c.raw().to_string(),
        })
        .collect()
}

fn exception_panel(parent: &Rule, exception: &Rule) -> ExceptionPanel {
    let name = parent.name.clone().unwrap_or_else(|| parent.describe());
    let own = effects_set(&exception.properties);
    let alone = rule_action(&exception.properties) == Some(ACTIONS[2]);
    let inherited = effects_set(&parent.properties).into_iter().filter(|e| !alone && !own.contains(e));
    let mut effects: Vec<_> = own
        .iter()
        .map(|e| ExceptionEffect { effect: *e, value: effect_value(*e, &exception.properties), inherited: false })
        .chain(inherited.map(|e| ExceptionEffect { effect: e, value: effect_value(e, &parent.properties), inherited: true }))
        .collect();
    effects.sort_by_key(|e| RuleEffect::ALL.iter().position(|a| *a == e.effect));
    let mut shown = exception.properties.clone();
    for e in effects.iter().filter(|e| e.inherited) {
        e.effect.inherit(&mut shown, &parent.properties);
    }
    let float_inherited = !alone && !shows_float(&exception.properties) && shows_float(&parent.properties);
    if float_inherited {
        (shown.float_size, shown.float_pos, shown.float_anchor) = (parent.properties.float_size, parent.properties.float_pos, parent.properties.float_anchor);
    }
    ExceptionPanel {
        shown,
        float_inherited,
        conditions: condition_rows(&exception.criteria),
        any_of: condition_rows(&exception.any_of),
        effects,
        note: format!("Same as {name} \u{00B7} pick a value to change it here"),
        alone: alone.then(|| format!("Nothing else from {name} applies: the window is left alone")),
        hint: exception.criteria.is_empty().then_some(EMPTY_EXCEPTION_HINT),
    }
}

/// Every rule's [`RulePanel`], in file order.
pub fn rule_panels(cfg: &Config) -> Vec<RulePanel> {
    (0..cfg.rules.len()).map(|at| rule_panel(cfg, at)).collect()
}

fn rule_panel(cfg: &Config, at: usize) -> RulePanel {
    let rule = &cfg.rules[at];
    let p = &rule.properties;
    let exe = rule.criteria.iter().find(|c| c.field() == Field::Exe).map(|c| c.raw().to_string());
    let v = effect_values(p);
    RulePanel {
        title: rule.name.clone().unwrap_or_else(|| rule.describe()),
        detail: match rule.exceptions.len() {
            0 => rule_consequence(p),
            1 => format!("{} \u{00B7} 1 exception", rule_consequence(p)),
            n => format!("{} \u{00B7} {n} exceptions", rule_consequence(p)),
        },
        exe,
        name: rule.name.clone().unwrap_or_default(),
        action: v.action,
        width: v.width,
        column: v.column,
        monitor: v.monitor,
        float: v.float,
        anchor: v.anchor,
        conditions: condition_rows(&rule.criteria),
        any_of: condition_rows(&rule.any_of),
        exceptions: rule.exceptions.iter().map(|e| exception_panel(rule, e)).collect(),
    }
}

/// **What a press on a condition row asks for.** `row` past the last condition is the
/// new row "+ Condition" opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CondOp {
    Set { row: usize, field: usize, operator: usize, needle: String },
    Remove(usize),
}

/// **A condition row's edit, as the whole list** ([`Value::Conditions`]): the rule's own
/// conditions with one row set, appended or removed. `None` for a row, field or operator
/// that is not there.
pub fn conditions_edit(rule: &Rule, op: CondOp) -> Option<Value> {
    list_edit(&rule.criteria, op)
}

/// [`conditions_edit`] over any list of criteria: the rule's conditions, or its any-of entries.
pub fn list_edit(list: &[rules::Criterion], op: CondOp) -> Option<Value> {
    let mut items: Vec<(Field, Op, bool, String)> =
        list.iter().map(|c| (c.field(), c.op(), c.negated(), c.raw().to_string())).collect();
    match op {
        CondOp::Set { row, field, operator, needle } => {
            let field = *Field::ALL.get(field)?;
            let (_, o, n) = *OPERATORS.get(operator)?;
            let item = (field, o, n, needle);
            match row.cmp(&items.len()) {
                std::cmp::Ordering::Less => items[row] = item,
                std::cmp::Ordering::Equal => items.push(item),
                std::cmp::Ordering::Greater => return None,
            }
        }
        CondOp::Remove(row) => {
            if row >= items.len() {
                return None;
            }
            items.remove(row);
        }
    }
    Some(Value::Conditions(items))
}

// ----------------------------------------------------------------- the effects a rule sets

/// **An effect a rule can set** - one row of "It will", one entry of `+ Add effect`. The
/// float rectangle is not one: it shows whenever the rule floats ([`shows_float`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleEffect {
    Layer,
    Workspace,
    Monitor,
    Column,
    Width,
    Keys,
    HoldFocus,
    Corners,
    Opacity,
}

impl RuleEffect {
    pub const ALL: [RuleEffect; 9] = [
        RuleEffect::Layer,
        RuleEffect::Workspace,
        RuleEffect::Monitor,
        RuleEffect::Column,
        RuleEffect::Width,
        RuleEffect::Keys,
        RuleEffect::HoldFocus,
        RuleEffect::Corners,
        RuleEffect::Opacity,
    ];

    /// The row's name - and, for the first five, the word a [`Conflict`] names its property by.
    pub fn key(self) -> &'static str {
        match self {
            RuleEffect::Layer => "Layer",
            RuleEffect::Workspace => "Workspace",
            RuleEffect::Monitor => "Monitor",
            RuleEffect::Column => "Column",
            RuleEffect::Width => "Width",
            RuleEffect::Keys => "Keys to the app",
            RuleEffect::HoldFocus => "Keep focus",
            RuleEffect::Corners => "Corners",
            RuleEffect::Opacity => "Opacity",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            RuleEffect::Layer => "Tile it, float it, keep it on every workspace, or leave it alone",
            RuleEffect::Workspace => "The workspace it is born on",
            RuleEffect::Monitor => "The monitor it is born on",
            RuleEffect::Column => "The named column it joins",
            RuleEffect::Width => "The width its column opens at",
            RuleEffect::Keys => "NiriWin's chords go to this window while it is focused",
            RuleEffect::HoldFocus => "Other windows can't take focus from it — only Alt+Tab, Win, a click elsewhere or NiriWin's keys",
            RuleEffect::Corners => "The corner shape of its window, and of the ring around it (Windows 11)",
            RuleEffect::Opacity => "How see-through its window is, focused and not. A window covering its whole screen always stays opaque.",
        }
    }

    /// The `rule.*` id its control and its clearing edit are written under.
    pub fn id(self) -> &'static str {
        match self {
            RuleEffect::Layer => RULE_ACTION,
            RuleEffect::Workspace => "rule.open-on-workspace",
            RuleEffect::Monitor => RULE_MONITOR,
            RuleEffect::Column => "rule.open-in-column",
            RuleEffect::Width => "rule.default-width",
            RuleEffect::Keys => "rule.inhibit-binds",
            RuleEffect::HoldFocus => "rule.hold-focus",
            RuleEffect::Corners => RULE_CORNERS,
            RuleEffect::Opacity => RULE_OPACITY,
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|e| e.key() == key)
    }

    /// The edit behind a row's `✕` - stop setting it.
    pub fn clearing(self) -> Value {
        match self {
            RuleEffect::Keys | RuleEffect::HoldFocus => Value::Flag(false),
            _ => Value::Text(String::new()),
        }
    }

    /// Copy this effect's value from `from` onto `to`: what an exception inherits from its parent.
    fn inherit(self, to: &mut Properties, from: &Properties) {
        let from = from.clone();
        match self {
            RuleEffect::Layer => (to.exclude, to.floating, to.sticky, to.fullscreen) = (from.exclude, from.floating, from.sticky, from.fullscreen),
            RuleEffect::Workspace => (to.workspace, to.slot) = (from.workspace, from.slot),
            RuleEffect::Monitor => to.output = from.output,
            RuleEffect::Column => to.column = from.column,
            RuleEffect::Width => to.width = from.width,
            RuleEffect::Keys => to.inhibit_binds = from.inhibit_binds,
            RuleEffect::HoldFocus => to.hold_focus = from.hold_focus,
            RuleEffect::Corners => to.corners = from.corners,
            RuleEffect::Opacity => (to.active_opacity, to.inactive_opacity) = (from.active_opacity, from.inactive_opacity),
        }
    }

    fn is_set(self, p: &Properties) -> bool {
        match self {
            RuleEffect::Layer => rule_action(p).is_some(),
            RuleEffect::Workspace => p.workspace.is_some() || p.slot.is_some(),
            RuleEffect::Monitor => p.output.is_some(),
            RuleEffect::Column => p.column.is_some(),
            RuleEffect::Width => p.width.is_some(),
            RuleEffect::Keys => p.inhibit_binds,
            RuleEffect::HoldFocus => p.hold_focus,
            RuleEffect::Corners => p.corners.is_some(),
            RuleEffect::Opacity => p.active_opacity.is_some() || p.inactive_opacity.is_some(),
        }
    }
}

/// The effects a rule sets, in the panel's order.
pub fn effects_set(p: &Properties) -> Vec<RuleEffect> {
    RuleEffect::ALL.into_iter().filter(|e| e.is_set(p)).collect()
}

/// **What `+ Add effect` offers**: the effects not set that apply - no Column when the
/// config declares none, no Column or Width while the rule floats, no Monitor with
/// none connected.
pub fn effects_available(cfg: &Config, outputs: &[config::Output], rule: &Rule) -> Vec<RuleEffect> {
    let floats = matches!(rule_action(&rule.properties), Some(a) if a == ACTIONS[1] || a == ACTIONS[3]);
    RuleEffect::ALL
        .into_iter()
        .filter(|e| !e.is_set(&rule.properties))
        .filter(|e| match e {
            RuleEffect::Column => !floats && !cfg.columns.is_empty(),
            RuleEffect::Width => !floats,
            RuleEffect::Monitor => !outputs.is_empty(),
            RuleEffect::Layer | RuleEffect::Keys | RuleEffect::HoldFocus | RuleEffect::Workspace | RuleEffect::Corners | RuleEffect::Opacity => true,
        })
        .collect()
}

/// **The value adding an effect sets**: Layer Tile, Workspace the first slot label, Monitor
/// the primary, Column the first declared, Width 1/2, the two flags on. `None` where there is
/// nothing to default to (no column declared, no monitor connected).
pub fn effect_default(cfg: &Config, outputs: &[config::Output], rule: &Rule, effect: RuleEffect) -> Option<Value> {
    let text = |t: &str| Some(Value::Text(t.to_string()));
    match effect {
        RuleEffect::Layer => text(ACTIONS[0]),
        RuleEffect::Workspace => workspace_cell(cfg, outputs, Some(&rule.properties)).1.first().and_then(|l| text(l)),
        RuleEffect::Monitor => outputs.iter().find(|o| o.primary).or(outputs.first()).and_then(|o| text(&o.name)),
        RuleEffect::Column => cfg.columns.first().and_then(|c| text(&c.name)),
        RuleEffect::Width => text(WIDTHS[1]),
        RuleEffect::Keys | RuleEffect::HoldFocus => Some(Value::Flag(true)),
        RuleEffect::Corners => text(CornerShape::Square.word()),
        RuleEffect::Opacity => text("on"),
    }
}

/// **What an exception's `+ Add effect` offers**: [`effects_available`] for the exception, less what its
/// parent already sets (a row greyed there, with a value to pick).
pub fn exception_effects_available(cfg: &Config, outputs: &[config::Output], parent: &Rule, exception: &Rule) -> Vec<RuleEffect> {
    let mut offered = effects_available(cfg, outputs, exception);
    offered.retain(|e| !e.is_set(&parent.properties));
    offered
}

/// Whether "Float size & position" shows: the rule floats, or already holds a rectangle
/// that would otherwise be hidden with no way to clear it.
pub fn shows_float(p: &Properties) -> bool {
    matches!(rule_action(p), Some(a) if a == ACTIONS[1] || a == ACTIONS[3]) || p.float_size.is_some() || p.float_pos.is_some()
}

// ---------------------------------------------------------------------- the rail's rows

/// **The rail's second line**: the panel's own property order, in words -
/// `workspace web, width 1/3, floating`. [`AT_BIRTH`] then [`ALWAYS`]. A rule with no
/// properties set **applies nothing**, in words rather than a blank line.
pub fn rule_consequence(p: &Properties) -> String {
    let mut parts = Vec::new();
    if let Some(name) = &p.workspace {
        parts.push(format!("workspace {name}"));
    }
    if let Some(w) = p.width {
        parts.push(format!("width {}", spell_width(w)));
    }
    if let Some(name) = &p.column {
        parts.push(format!("column {name}"));
    }
    if p.exclude {
        parts.push("don't manage".to_string());
    }
    if let Some(floating) = p.floating {
        parts.push(match floating {
            true => "floating".to_string(),
            false => "in a column".to_string(),
        });
    }
    if p.inhibit_binds {
        parts.push("keyboard to the window".to_string());
    }
    if p.sticky {
        parts.push("on every workspace".to_string());
    }
    if p.hold_focus {
        parts.push("keeps focus".to_string());
    }
    if let Some(c) = p.corners {
        parts.push(format!("{} corners", c.word()));
    }
    if p.active_opacity.is_some() || p.inactive_opacity.is_some() {
        parts.push(format!("opacity {}", opacity_words(p)));
    }
    if parts.is_empty() {
        "applies nothing".to_string()
    } else {
        parts.join(", ")
    }
}

/// The opacity halves a rule sets, in words: `90 % focused, 70 % unfocused`; one half alone: `80 % unfocused`.
fn opacity_words(p: &Properties) -> String {
    match (p.active_opacity, p.inactive_opacity) {
        (Some(a), Some(i)) => format!("{a} % focused, {i} % unfocused"),
        (Some(a), None) => format!("{a} % focused"),
        (None, Some(i)) => format!("{i} % unfocused"),
        (None, None) => String::new(),
    }
}

/// **The one word ACTION shows** (`niriwin-rules/03`): Exclude outranks Float, and
/// `floating = false` is Tile - an instruction, not silence. `None` when the rule says
/// nothing about the window's layer.
pub fn rule_action(p: &Properties) -> Option<&'static str> {
    // `sticky` asks for the layer where `floating` said nothing, and is inert under Tile.
    match (p.exclude, p.floating, p.sticky) {
        (true, ..) => Some(ACTIONS[2]),
        _ if p.fullscreen => Some(ACTIONS[4]),
        (false, Some(true) | None, true) => Some(ACTIONS[3]),
        (false, Some(true), false) => Some(ACTIONS[1]),
        (false, Some(false), _) => Some(ACTIONS[0]),
        (false, None, false) => None,
    }
}

/// A rule's own `default-width`, as an index into [`WIDTHS`] - `None` for a rule that
/// does not override it, or for one that overrides it with a bare fraction none of the
/// four words names ("chosen, nothing destroyed").
pub fn width_segment(w: Option<DefaultWidth>) -> Option<usize> {
    w.and_then(|w| WIDTHS.iter().position(|s| config::parse_width(s) == Some(w)))
}

// ------------------------------------------------------------------------- conflicts

/// One property this rule sets that an earlier rule decides instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The panel's word for the property: Layer, Workspace, Monitor, Column, Width, Float
    /// size or Float position. Keys and Every workspace are or-ed and never conflict.
    pub property: &'static str,
    /// The earlier rule that decides it, by index.
    pub by: usize,
    pub kind: ConflictKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictKind {
    /// The earlier rule catches everything this one catches: the value cannot apply.
    NeverApplies,
    /// Indices into the open windows this rule catches and the earlier rule decides.
    OpenWindows(Vec<usize>),
}

/// A property as the rule set reads it: a rank (a higher one outranks, whatever the file
/// order: an Exclude beats a Layer word, a workspace name beats a slot) and the value.
type Setting = fn(&Properties) -> Option<(u8, String)>;

const SETTINGS: [(&str, &str, Setting); 10] = [
    ("Layer", "Layer", |p| rule_action(p).map(|a| (1 + u8::from(a == ACTIONS[2]), a.to_string()))),
    ("Workspace", "Workspace", |p| match (&p.workspace, p.slot) {
        (Some(n), _) => Some((2, n.to_lowercase())),
        (None, Some(s)) => Some((1, s.to_string())),
        (None, None) => None,
    }),
    ("Monitor", "Monitor", |p| p.output.as_ref().map(|o| (1, o.to_lowercase()))),
    ("Column", "Column", |p| p.column.as_ref().map(|c| (1, c.to_lowercase()))),
    ("Width", "Width", |p| p.width.map(|w| (1, spell_width(w)))),
    ("Float size", "Float", |p| p.float_size.map(|s| (1, format!("{s:?}")))),
    ("Float position", "Float", |p| p.float_pos.map(|s| (1, format!("{s:?}")))),
    ("Corners", "Corners", |p| p.corners.map(|c| (1, c.word().to_string()))),
    ("Opacity while focused", "Opacity", |p| p.active_opacity.map(|o| (1, o.to_string()))),
    ("Opacity while not focused", "Opacity", |p| p.inactive_opacity.map(|o| (1, o.to_string()))),
];

/// What [`rules::evaluate`] would keep of one property among these rules: the highest
/// rank, the first writer among equals.
fn decided<'a>(among: impl Iterator<Item = (usize, &'a Rule)>, get: Setting) -> Option<(usize, u8, String)> {
    among.filter_map(|(i, r)| get(&r.properties).map(|(k, v)| (i, k, v))).reduce(|a, b| if b.1 > a.1 { b } else { a })
}

/// Whether one condition of this rule proves one condition of an earlier rule, on the
/// same field, case-insensitively. A negation on either side proves nothing.
fn implies(mine: &rules::Criterion, theirs: &rules::Criterion) -> bool {
    if mine.negated() || theirs.negated() || mine.field() != theirs.field() {
        return false;
    }
    let (m, t) = (mine.raw().to_lowercase(), theirs.raw().to_lowercase());
    match (mine.op(), theirs.op()) {
        (Op::Equals, Op::Equals) => m == t,
        (Op::Equals, Op::Contains) | (Op::StartsWith, Op::Contains) | (Op::EndsWith, Op::Contains) | (Op::Contains, Op::Contains) => m.contains(&t),
        (Op::Equals | Op::StartsWith, Op::StartsWith) => m.starts_with(&t),
        (Op::Equals | Op::EndsWith, Op::EndsWith) => m.ends_with(&t),
        _ => false,
    }
}

/// **Certain conflicts only** (`rules-redesign` R-04), replacing the old "shadow" guess:
/// for each property rule `at` sets, an earlier rule deciding a **different** value
/// because it *never applies* (every condition of that earlier rule is implied by this
/// rule's own, so no window ever reaches it) or because it *decides an open window* this
/// rule also catches. Same value is redundant and silent; a property that never applies
/// reports `NeverApplies` alone, whatever else overrides it for open windows.
pub fn rule_conflicts(cfg: &Config, at: usize, windows: &[Identity]) -> Vec<Conflict> {
    if at >= cfg.rules.len() {
        return Vec::new();
    }
    // Earlier trees as the engine reads them (exceptions first); `by` names the tree. Own exceptions never
    // conflict with their parent, but each is checked against the earlier trees as a rule of its own.
    let flat = rules::flatten(&cfg.rules[..at]);
    let mut out = Vec::new();
    for rule in rules::flatten(&cfg.rules[at..=at]) {
        for c in conflicts_against(&rule, &flat, windows) {
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

fn conflicts_against(rule: &Rule, flat: &[Rule], windows: &[Identity]) -> Vec<Conflict> {
    let earlier = || flat.iter().map(|r| (r.origin.map_or(0, |o| o.rule), r));
    // Everything the earlier rule asks is proved by this one's conditions: each plain condition, and one entry of each any-of list.
    let proved = |ec: &rules::Criterion| rule.criteria.iter().any(|c| implies(c, ec));
    let subsuming: Vec<_> = earlier()
        .filter(|(_, e)| e.criteria.iter().all(proved) && [&e.any_of, &e.parent_any_of].iter().all(|l| l.is_empty() || l.iter().any(proved)))
        .collect();
    let caught = catches(rule, windows);
    let mut out = Vec::new();
    for (property, _, get) in SETTINGS {
        let Some((rank, value)) = get(&rule.properties) else { continue };
        let beats = |(_, k, v): &(usize, u8, String)| *k > rank || (*k == rank && *v != value);
        let never = decided(subsuming.iter().copied(), get).filter(beats).map(|(by, ..)| by);
        // A property that never applies is that one line; an open-window override beside it adds nothing.
        if let Some(by) = never {
            out.push(Conflict { property, by, kind: ConflictKind::NeverApplies });
            continue;
        }
        let mut open: Vec<(usize, Vec<usize>)> = Vec::new();
        for &w in &caught {
            let Some((by, ..)) = decided(earlier().filter(|(_, e)| e.matches(&windows[w])), get).filter(beats) else { continue };
            match open.iter_mut().find(|(b, _)| *b == by) {
                Some((_, ws)) => ws.push(w),
                None => open.push((by, vec![w])),
            }
        }
        out.extend(open.into_iter().map(|(by, ws)| Conflict { property, by, kind: ConflictKind::OpenWindows(ws) }));
    }
    out
}

/// A [`Conflict`] as the panel prints it: the sentence, and the earlier rule to link to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictLine {
    pub text: String,
    pub by: usize,
    /// The earlier rule's name, or what it catches.
    pub name: String,
    /// [`Conflict::property`] - the effect row the line sits under.
    pub property: &'static str,
    /// The effect row the line sits under: [`RuleEffect::key`], or `Float` for the size and position.
    pub effect: &'static str,
}

pub fn conflict_lines(cfg: &Config, at: usize, windows: &[Identity]) -> Vec<ConflictLine> {
    rule_conflicts(cfg, at, windows)
        .into_iter()
        .map(|c| {
            let earlier = &cfg.rules[c.by];
            let name = earlier.name.clone().unwrap_or_else(|| earlier.describe());
            let text = match &c.kind {
                ConflictKind::NeverApplies => format!(
                    "{} never applies \u{2014} #{} {name} catches every window this rule catches",
                    c.property,
                    c.by + 1
                ),
                ConflictKind::OpenWindows(ws) => {
                    let titles: Vec<_> = ws.iter().map(|&w| windows[w].title.as_deref().unwrap_or("(untitled)")).collect();
                    format!("{} is decided by #{} {name} for {}", c.property, c.by + 1, titles.join(", "))
                }
            };
            let effect = SETTINGS.iter().find(|(p, ..)| *p == c.property).map_or(c.property, |(_, e, _)| *e);
            ConflictLine { text, by: c.by, name, property: c.property, effect }
        })
        .collect()
}

// ------------------------------------------------------------ the picker and its card

/// **Which of the open windows a rule catches now**: indices into `windows`, by the rule
/// set's own matching (case-insensitive; a negation is false on an unread field; no
/// conditions catch every window).
pub fn catches(rule: &Rule, windows: &[Identity]) -> Vec<usize> {
    (0..windows.len()).filter(|&i| rule.matches(&windows[i])).collect()
}

/// [`catches`], each window with the exception that takes it: the first in written order, or `None`.
pub fn catches_tagged(rule: &Rule, windows: &[Identity]) -> Vec<(usize, Option<usize>)> {
    let flat = rules::flatten(std::slice::from_ref(rule));
    catches(rule, windows)
        .into_iter()
        .map(|w| (w, flat.iter().find(|r| r.matches(&windows[w])).and_then(|r| r.origin.and_then(|o| o.exception))))
        .collect()
}

/// **Which rule the card's link points at**: the first rule in file order that catches
/// this window - file order is semantics, so the rule whose word stands.
pub fn caught_rule(cfg: &Config, id: &Identity) -> Option<usize> {
    cfg.rules.iter().position(|r| r.matches(id))
}

/// **What the pick card has ticked**: Program (by file name, or by full path when `full_path`),
/// Class, and Title with the text as edited (`None` unticked).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PickChoice {
    pub program: bool,
    pub full_path: bool,
    pub class: bool,
    pub title: Option<String>,
}

/// **What the pick card writes** (`rules-redesign` R-05, D-02): Program by file name is
/// `executable ends with "\<file>"` - the backslash keeps `mydopus.exe` out of `dopus.exe` - or
/// by full path `executable equals`; Class `equals`; Title `contains` the edited text. A field
/// the window did not give, or a blank one, contributes no row.
pub fn pick_conditions(id: &Identity, choice: &PickChoice) -> Vec<(Field, Op, bool, String)> {
    let read = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
    let mut rows = Vec::new();
    if choice.program {
        if let Some(exe) = read(&id.exe) {
            let file = exe.rsplit(['\\', '/']).next().unwrap_or(&exe);
            rows.push(match choice.full_path {
                true => (Field::Exe, Op::Equals, false, exe.clone()),
                false => (Field::Exe, Op::EndsWith, false, format!("\\{file}")),
            });
        }
    }
    if let (true, Some(class)) = (choice.class, read(&id.class)) {
        rows.push((Field::Class, Op::Equals, false, class));
    }
    if let Some(title) = choice.title.clone().filter(|t| !t.trim().is_empty()) {
        rows.push((Field::Title, Op::Contains, false, title));
    }
    rows
}

/// **What a pick from inside a rule appends** (`rules-redesign` A-1a): Program by file name,
/// Class and - unless `keep_title` is false - the whole Title, minus every row `existing` already
/// has (same field, operator, negation and value, case-insensitively) and every unread field.
pub fn appended_conditions(existing: &[rules::Criterion], id: &Identity, keep_title: bool) -> Vec<(Field, Op, bool, String)> {
    let choice = PickChoice { program: true, full_path: false, class: true, title: id.title.clone().filter(|_| keep_title) };
    pick_conditions(id, &choice)
        .into_iter()
        .filter(|(f, o, n, v)| {
            !existing.iter().any(|c| c.field() == *f && c.op() == *o && c.negated() == *n && c.raw().to_lowercase() == v.to_lowercase())
        })
        .collect()
}

/// **Which of the open windows these rows would catch** - the card's live count, by the rule
/// set's own matching, before any rule is written.
pub fn pick_catches(rows: &[(Field, Op, bool, String)], windows: &[Identity]) -> Vec<usize> {
    let criteria = rows.iter().map(|(f, o, n, v)| rules::Criterion::new(*f, *o, *n, v)).collect();
    catches(&Rule { criteria, ..Rule::default() }, windows)
}

/// **A rule the pick card writes is named after the program** - the executable with
/// `.exe` trimmed off. The caller applies it only when the rule had no name of its own.
pub fn captured_name(id: &Identity) -> Option<String> {
    let exe = id.exe.as_deref()?;
    let file = exe.rsplit(['\\', '/']).next()?;
    let stem = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file);
    (!stem.is_empty()).then(|| stem.to_string())
}

// ------------------------------------------------------------------------ Copy as TOML

/// One rule as a `[[window-rule]]` table; its exceptions nest as `[[window-rule.except]]`, last.
fn rule_table(rule: &Rule) -> toml_edit::Table {
    let mut t = toml_edit::Table::new();
    if let Some(name) = &rule.name {
        t["name"] = toml_edit::value(name.as_str());
    }
    let p = &rule.properties;
    if p.exclude {
        t["exclude"] = toml_edit::value(true);
    }
    // Written as it stands, `false` included: two values, two instructions.
    if let Some(floating) = p.floating {
        t["floating"] = toml_edit::value(floating);
    }
    if p.inhibit_binds {
        t["inhibit-binds"] = toml_edit::value(true);
    }
    if p.sticky {
        t["sticky"] = toml_edit::value(true);
    }
    if p.hold_focus {
        t["hold-focus"] = toml_edit::value(true);
    }
    if p.fullscreen {
        t["open-fullscreen"] = toml_edit::value(true);
    }
    if let Some(w) = &p.workspace {
        t["open-on-workspace"] = toml_edit::value(w.as_str());
    }
    if let Some(s) = p.slot {
        t["open-on-workspace-slot"] = toml_edit::value(s as i64 + 1);
    }
    if let Some(w) = p.width {
        t["default-width"] = toml_edit::value(spell_width(w));
    }
    if let Some(c) = &p.column {
        t["open-in-column"] = toml_edit::value(c.as_str());
    }
    if let Some(o) = &p.output {
        t["open-on-output"] = toml_edit::value(o.as_str());
    }
    // The file's own spelling of a rectangle (`niriwin-rules/spec.md` R-13).
    if let Some((w, h)) = p.float_size {
        t["floating-size"] = toml_edit::value(format!("{w}x{h}"));
    }
    if let Some((x, y)) = p.float_pos {
        t["floating-position"] = toml_edit::value(format!("{x},{y}"));
    }
    if let Some(c) = p.corners {
        t["corners"] = toml_edit::value(c.word());
    }
    if let Some(o) = p.active_opacity {
        t["active-opacity"] = toml_edit::value(i64::from(o));
    }
    if let Some(o) = p.inactive_opacity {
        t["inactive-opacity"] = toml_edit::value(i64::from(o));
    }
    if let Some(a) = p.float_anchor {
        t["relative-to"] = toml_edit::value(a.word());
    }
    // A rule with no criteria writes no `match` at all - the file's way of saying
    // "any window" is silence.
    // One alternative is a plain condition: `match-any` is written from two entries up.
    let lone = if rule.any_of.len() == 1 { &rule.any_of[..] } else { &[] };
    if !rule.criteria.is_empty() || !lone.is_empty() {
        let mut matcher = toml_edit::InlineTable::new();
        for c in rule.criteria.iter().chain(lone) {
            matcher.insert(c.key(), c.raw().into());
        }
        t["match"] = toml_edit::value(matcher);
    }
    if rule.any_of.len() > 1 {
        let mut list = toml_edit::Array::new();
        for c in &rule.any_of {
            let mut one = toml_edit::InlineTable::new();
            one.insert(c.key(), c.raw().into());
            list.push(one);
        }
        t["match-any"] = toml_edit::value(list);
    }
    if !rule.exceptions.is_empty() {
        let mut list = toml_edit::ArrayOfTables::new();
        list.extend(rule.exceptions.iter().map(rule_table));
        t["except"] = toml_edit::Item::ArrayOfTables(list);
    }
    t
}

/// The criteria of a condition list as typed: an empty needle names nothing and is dropped.
fn criteria_of(items: &[(Field, Op, bool, String)]) -> Vec<rules::Criterion> {
    items
        .iter()
        .filter(|(.., needle)| !needle.trim().is_empty())
        .map(|(f, o, n, needle)| rules::Criterion::new(*f, *o, *n, needle))
        .collect()
}

/// **The whole rule set as `[[window-rule]]` blocks**: what Copy as TOML puts on the
/// clipboard, and a pure function of the config - it writes no file and changes nothing.
/// Built through `toml_edit`, so a backslash in a path is escaped by the same code that
/// parses it back.
pub fn rules_toml(cfg: &Config) -> String {
    let mut tables = toml_edit::ArrayOfTables::new();
    tables.extend(cfg.rules.iter().map(rule_table));
    let mut doc = toml_edit::DocumentMut::new();
    doc.insert("window-rule", toml_edit::Item::ArrayOfTables(tables));
    doc.to_string()
}

// ------------------------------------------------------------------ delete and its Undo

/// **One-level Undo of a rule delete** (`niriwin-look` ticket `28`), the second instance
/// after the preset axes: the rule Delete removed and the index it stood at. Overwritten by
/// the next delete, spent by Undo, and cleared by Save, Cancel and the next rule-shaped act
/// ("lives until the next action"). The window holds one of these; no static lives here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RuleUndo(Option<Stash>);

/// What a delete took: where it stood (`exception` is set for an exception of rule `at`), and the rule.
#[derive(Clone, Debug, PartialEq)]
struct Stash {
    at: usize,
    exception: Option<usize>,
    rule: Rule,
}

impl RuleUndo {
    pub const fn new() -> Self {
        RuleUndo(None)
    }

    /// The rule an Undo would restore - what the rail's "Rule deleted: ..." line names.
    pub fn stashed(&self) -> Option<&Rule> {
        self.0.as_ref().map(|s| &s.rule)
    }

    /// Where an Undo would put it back (before clamping) - what the window selects.
    pub fn at(&self) -> Option<usize> {
        self.0.as_ref().map(|s| s.at)
    }

    /// Delete rule `at` from `cfg` and stash it, discarding any earlier stash. Returns
    /// the edit that carries the same delete across the edit door, or `None` (and changes
    /// nothing) when there is no rule at `at`.
    pub fn delete(&mut self, cfg: &mut Config, at: usize) -> Option<Value> {
        if at >= cfg.rules.len() {
            return None;
        }
        self.0 = Some(Stash { at, exception: None, rule: cfg.rules.remove(at) });
        Some(Value::DeletedRule(at))
    }

    /// Whether the stash is an exception (its parent is [`RuleUndo::at`]) rather than a rule.
    pub fn is_exception(&self) -> bool {
        self.0.as_ref().is_some_and(|s| s.exception.is_some())
    }

    /// Delete exception `exception` of rule `at` and stash it, as [`RuleUndo::delete`] does a
    /// rule. The edit it returns is for [`RULE_DELETE`], wrapped in [`Value::Ruled`].
    pub fn delete_exception(&mut self, cfg: &mut Config, at: usize, exception: usize) -> Option<Value> {
        let parent = cfg.rules.get_mut(at).filter(|r| exception < r.exceptions.len())?;
        self.0 = Some(Stash { at, exception: Some(exception), rule: parent.exceptions.remove(exception) });
        Some(Value::Ruled { index: at, inner: Box::new(Value::DeletedRule(exception)) })
    }

    /// Undo pressed: the stashed rule goes back into `cfg` where it stood (clamped to the
    /// end). Returns the index it landed at and the edit for the edit door, or `None` when
    /// nothing was stashed.
    pub fn undo(&mut self, cfg: &mut Config) -> Option<(usize, Value)> {
        let Stash { at, exception, rule } = self.0.take()?;
        if let Some(j) = exception {
            let parent = cfg.rules.get_mut(at)?;
            let j = j.min(parent.exceptions.len());
            parent.exceptions.insert(j, rule.clone());
            return Some((at, Value::Ruled { index: at, inner: Box::new(Value::RestoredRule { index: j, rule }) }));
        }
        let at = at.min(cfg.rules.len());
        cfg.rules.insert(at, rule.clone());
        Some((at, Value::RestoredRule { index: at, rule }))
    }

    /// Save, Cancel or the next rule-shaped act: the stash evaporates. `true` when there
    /// was one to drop.
    pub fn clear(&mut self) -> bool {
        self.0.take().is_some()
    }
}

// ---------------------------------------------------------------- one rule edit, applied

/// A rule's own `default-width`, set or cleared. Empty is `(none)`, and a word the width
/// grammar does not know is refused rather than guessed.
fn set_width(rule: &mut Rule, word: &str) -> bool {
    let word = word.trim();
    if word.is_empty() {
        rule.properties.width = None;
        return true;
    }
    match config::parse_width(word) {
        Some(width) => {
            rule.properties.width = Some(width);
            true
        }
        None => false,
    }
}

/// **One half of the Opacity effect**: empty unticks it, `on` ticks it at the Appearance value, a
/// number is the percent, clamped into [`config::OPACITY`].
fn set_opacity(slot: &mut Option<u8>, text: &str, global: u8) -> bool {
    *slot = match text.trim() {
        "" => None,
        "on" => Some(global),
        t => match t.parse::<i64>() {
            Ok(n) => Some(n.clamp(i64::from(config::OPACITY.0), i64::from(config::OPACITY.1)) as u8),
            Err(_) => return false,
        },
    };
    true
}

/// **One half of a floated window's birth size or position** (R-08). **A half cleared
/// clears the pair**: the file spells a rectangle both-or-neither.
fn set_half(slot: &mut Option<(i32, i32)>, first: bool, text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() {
        *slot = None;
        return true;
    }
    let Ok(n) = text.parse::<i32>() else {
        return false;
    };
    let (a, b) = slot.unwrap_or((0, 0));
    *slot = Some(if first { (n, b) } else { (a, n) });
    true
}

/// **Every rule-shaped edit, in one door**, reached through [`crate::model::settings::edit`]. Four ids
/// address the rule *set* rather than one rule's field: [`RULE_NEW`]
/// grows it by one, [`RULE_DELETE`] shrinks it, [`RULE_UNDO`] grows it back at a named
/// index, [`RULE_MOVE`] reorders it. Everything else is a field of the rule [`Value::Ruled::index`] names.
pub fn edit(cfg: &mut Config, id: &str, value: &Value) -> bool {
    // An exception is edited through the same ids, wrapped in the parent's `Ruled`.
    if let (RULE_NEW, Value::Ruled { index, inner }) = (id, value) {
        return matches!(**inner, Value::Pressed) && cfg.rules.get_mut(*index).map(|r| r.exceptions.push(Rule::default())).is_some();
    }
    if let (RULE_DELETE | RULE_UNDO, Value::Ruled { index, inner }) = (id, value) {
        let Some(parent) = cfg.rules.get_mut(*index) else { return false };
        return match (&**inner, id) {
            (Value::DeletedRule(j), RULE_DELETE) if *j < parent.exceptions.len() => {
                parent.exceptions.remove(*j);
                true
            }
            (Value::RestoredRule { index: j, rule }, RULE_UNDO) => {
                parent.exceptions.insert((*j).min(parent.exceptions.len()), rule.clone());
                true
            }
            _ => false,
        };
    }
    if id == RULE_NEW {
        return matches!(value, Value::Pressed) && {
            cfg.rules.push(Rule::default());
            true
        };
    }
    if id == RULE_DELETE {
        let Value::DeletedRule(at) = value else {
            return false;
        };
        return match *at < cfg.rules.len() {
            true => {
                cfg.rules.remove(*at);
                true
            }
            false => false,
        };
    }
    if id == RULE_UNDO {
        let Value::RestoredRule { index, rule } = value else {
            return false;
        };
        cfg.rules.insert((*index).min(cfg.rules.len()), rule.clone());
        return true;
    }
    let Value::Ruled { index, inner } = value else {
        return false;
    };
    if id == RULE_MOVE {
        let Value::Selected(to) = **inner else {
            return false;
        };
        if *index == to || *index >= cfg.rules.len() || to >= cfg.rules.len() {
            return false;
        }
        let rule = cfg.rules.remove(*index);
        cfg.rules.insert(to, rule);
        return true;
    }
    let globals = (cfg.active_opacity, cfg.inactive_opacity);
    let Some(parent) = cfg.rules.get_mut(*index) else {
        return false;
    };
    // A second `Ruled` inside names one of the parent's exceptions, edited as a rule is.
    let (rule, inner) = match &**inner {
        Value::Ruled { index: j, inner } => match parent.exceptions.get_mut(*j) {
            Some(exception) => (exception, inner),
            None => return false,
        },
        _ => (parent, inner),
    };
    let named = |t: &str| (!t.trim().is_empty()).then(|| t.trim().to_string());
    match (id, &**inner) {
        (RULE_NAME, Value::Text(t)) => {
            rule.name = named(t);
            true
        }
        // **One list, replacing whatever it held**: an empty needle names nothing and is
        // dropped.
        (RULE_CONDITIONS, Value::Conditions(items)) => {
            rule.criteria = criteria_of(items);
            true
        }
        (RULE_ANY_OF, Value::Conditions(items)) => {
            let was = rule.any_of.len();
            rule.any_of = criteria_of(items);
            // Blanking one of two entries leaves a block of one, which is a plain condition (as a remove does).
            if was > 1 && rule.any_of.len() == 1 {
                rule.criteria.append(&mut rule.any_of);
            }
            true
        }
        // The first "Or": the last row and a new blank one (the card's draft) make the block.
        (RULE_OR, Value::Pressed) if rule.any_of.is_empty() && !rule.criteria.is_empty() => {
            rule.any_of.extend(rule.criteria.pop());
            true
        }
        // A block left with one entry is a plain condition, so what is caught never changes.
        (RULE_ANY_OF_REMOVE, Value::Selected(row)) if *row < rule.any_of.len() => {
            rule.any_of.remove(*row);
            if rule.any_of.len() == 1 {
                rule.criteria.append(&mut rule.any_of);
            }
            true
        }
        // **A slot, not a name** (`workspace-slots` D-5): a slot pick writes
        // `open-on-workspace-slot` and clears a name that would outrank it; text that is
        // no slot is a name; `(none)` is empty text and clears both.
        ("rule.open-on-workspace", Value::Text(t)) => {
            match label_slot(t) {
                Some(s) => {
                    rule.properties.slot = Some(s);
                    rule.properties.workspace = None;
                }
                None => {
                    rule.properties.slot = None;
                    rule.properties.workspace = named(t);
                }
            }
            true
        }
        ("rule.open-in-column", Value::Text(t)) => {
            rule.properties.column = named(t);
            true
        }
        ("rule.default-width", Value::Chosen(w)) => set_width(rule, w),
        ("rule.default-width", Value::Text(w)) => set_width(rule, w),
        // **One word over the two properties** (R-06): choosing an action writes both;
        // `(none)` arrives as empty text and clears the pair.
        (RULE_ACTION, Value::Text(word)) => match ACTIONS.iter().position(|a| a == word) {
            Some(at) => {
                rule.properties.exclude = at == 2;
                // Fullscreen is a column's state: the strip, not the layer.
                rule.properties.floating = (at != 2).then_some(at == 1 || at == 3);
                rule.properties.sticky = at == 3;
                rule.properties.fullscreen = at == 4;
                true
            }
            None if word.trim().is_empty() => {
                rule.properties.exclude = false;
                rule.properties.floating = None;
                rule.properties.sticky = false;
                rule.properties.fullscreen = false;
                true
            }
            None => false,
        },
        (RULE_MONITOR, Value::Text(t)) => {
            rule.properties.output = named(t);
            true
        }
        // `(none)` is empty text and says nothing about the shape; a word nobody knows is refused.
        (RULE_CORNERS, Value::Text(t)) if t.trim().is_empty() => {
            rule.properties.corners = None;
            true
        }
        (RULE_CORNERS, Value::Text(t)) => CornerShape::parse(t).map(|c| rule.properties.corners = Some(c)).is_some(),
        (RULE_OPACITY, Value::Text(t)) if t.trim().is_empty() => {
            (rule.properties.active_opacity, rule.properties.inactive_opacity) = (None, None);
            true
        }
        (RULE_OPACITY, Value::Text(t)) if t == "on" => {
            (rule.properties.active_opacity, rule.properties.inactive_opacity) = (Some(globals.0), Some(globals.1));
            true
        }
        (RULE_ACTIVE_OPACITY, Value::Text(t)) => set_opacity(&mut rule.properties.active_opacity, t, globals.0),
        (RULE_INACTIVE_OPACITY, Value::Text(t)) => set_opacity(&mut rule.properties.inactive_opacity, t, globals.1),
        (RULE_FLOAT_W, Value::Text(t)) => set_half(&mut rule.properties.float_size, true, t),
        (RULE_FLOAT_H, Value::Text(t)) => set_half(&mut rule.properties.float_size, false, t),
        (RULE_FLOAT_X, Value::Text(t)) => set_half(&mut rule.properties.float_pos, true, t),
        (RULE_FLOAT_Y, Value::Text(t)) => set_half(&mut rule.properties.float_pos, false, t),
        (RULE_ANCHOR, Value::Text(t)) => match (t.trim(), Anchor::parse(t)) {
            ("", _) => {
                rule.properties.float_anchor = None;
                true
            }
            (_, Some(a)) => {
                rule.properties.float_anchor = Some(a);
                true
            }
            _ => false,
        },
        ("rule.exclude", Value::Flag(on)) => {
            rule.properties.exclude = *on;
            true
        }
        // A checkbox has two positions and the property three: unchecking clears it.
        ("rule.floating", Value::Flag(on)) => {
            rule.properties.floating = on.then_some(true);
            true
        }
        ("rule.inhibit-binds", Value::Flag(on)) => {
            rule.properties.inhibit_binds = *on;
            true
        }
        ("rule.sticky", Value::Flag(on)) => {
            rule.properties.sticky = *on;
            true
        }
        ("rule.hold-focus", Value::Flag(on)) => {
            rule.properties.hold_focus = *on;
            true
        }
        _ => false,
    }
}

// ------------------------------------------------ workspace slots (`workspace-slots`)
// Moved from the retired Direct2D window's shell code by `configurator-port/03`; the Rules tab
// (ticket 10) and the named-workspaces card (ticket 06) show these.

/// **One of a monitor's ten slots as a list shows it** (`workspace-slots` D-4, D-5): its
/// number, and its name when it carries one - `3 · web`.
pub fn slot_label(slot: usize, name: Option<&str>) -> String {
    match name {
        Some(n) => format!("{} \u{00B7} {n}", slot + 1),
        None => (slot + 1).to_string(),
    }
}

/// The ten labels of one monitor - `device` is `None` for the primary.
pub fn slot_labels(workspaces: &[NamedWorkspace], outputs: &[config::Output], device: Option<&str>) -> Vec<String> {
    config::slot_names(workspaces, outputs, device)
        .iter()
        .enumerate()
        .map(|(s, n)| slot_label(s, n.as_deref()))
        .collect()
}


/// **What the Rules tab's WORKSPACE cell shows** for a rule, and the ten it offers: the
/// slots of the rule's own monitor, the primary when it names none. A rule still aiming
/// by name shows that name's slot when the name lives on this monitor, and the bare name
/// - offered as unfamiliar - when it does not.
pub fn workspace_cell(cfg: &Config, outputs: &[config::Output], p: Option<&Properties>) -> (String, Vec<String>) {
    let device = p.and_then(|p| p.output.as_deref());
    let names = config::slot_names(&cfg.workspaces, outputs, device);
    let options: Vec<String> = names.iter().enumerate().map(|(s, n)| slot_label(s, n.as_deref())).collect();
    let value = match (p.and_then(|p| p.workspace.as_deref()), p.and_then(|p| p.slot)) {
        (Some(name), _) => names
            .iter()
            .position(|n| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name)))
            .map_or_else(|| name.to_string(), |s| options[s].clone()),
        (None, Some(s)) => options.get(s).cloned().unwrap_or_default(),
        (None, None) => String::new(),
    };
    (value, options)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::settings::edit;

    fn window(exe: Option<&str>, class: Option<&str>, title: Option<&str>) -> Identity {
        Identity { exe: exe.map(Into::into), class: class.map(Into::into), title: title.map(Into::into) }
    }

    #[test]
    fn appended_conditions_add_program_class_title_and_skip_what_the_rule_has() {
        let id = window(Some(r"C:\Apps\Firefox.exe"), Some("Moz"), Some("Home - Mozilla"));
        let all = appended_conditions(&[], &id, true);
        assert_eq!(
            all,
            vec![
                (Field::Exe, Op::EndsWith, false, r"\Firefox.exe".to_string()),
                (Field::Class, Op::Equals, false, "Moz".to_string()),
                (Field::Title, Op::Contains, false, "Home - Mozilla".to_string()),
            ]
        );
        // A row equal in field, op, negation and (case-insensitive) value is skipped; a different value is not.
        let has = [
            rules::Criterion::new(Field::Exe, Op::EndsWith, false, r"\FIREFOX.EXE"),
            rules::Criterion::new(Field::Class, Op::Equals, true, "Moz"),
        ];
        assert_eq!(appended_conditions(&has, &id, true), all[1..].to_vec());
        // Title left out on request.
        assert_eq!(appended_conditions(&[], &id, false), all[..2].to_vec());
    }

    #[test]
    fn appended_conditions_skip_unread_and_blank_fields() {
        assert!(appended_conditions(&[], &window(None, None, None), true).is_empty());
        let id = window(Some(r"C:\a\notepad.exe"), Some("  "), None);
        assert_eq!(appended_conditions(&[], &id, true), vec![(Field::Exe, Op::EndsWith, false, r"\notepad.exe".to_string())]);
    }

    #[test]
    fn new_rule_lands_at_the_end_and_delete_removes_it_by_index() {
        let mut cfg = Config::default();
        assert!(edit(&mut cfg, RULE_NEW, &Value::Pressed));
        assert_eq!(cfg.rules.len(), 1);
        assert!(edit(&mut cfg, RULE_NEW, &Value::Pressed));
        assert_eq!(cfg.rules.len(), 2);
        assert!(edit(&mut cfg, RULE_DELETE, &Value::DeletedRule(0)));
        assert_eq!(cfg.rules.len(), 1);
    }

    /// The deleted rule comes back at exactly the index it stood at.
    #[test]
    fn a_deleted_rule_returns_exactly_via_undo() {
        let mut cfg = Config::default();
        let mut a = Rule::default();
        a.name = Some("a".to_string());
        let mut b = Rule::default();
        b.name = Some("b".to_string());
        cfg.rules = vec![a.clone(), b.clone()];
        assert!(edit(&mut cfg, RULE_DELETE, &Value::DeletedRule(0)));
        assert_eq!(cfg.rules, vec![b.clone()]);
        assert!(edit(&mut cfg, RULE_UNDO, &Value::RestoredRule { index: 0, rule: a.clone() }));
        assert_eq!(cfg.rules, vec![a, b]);
    }

    /// The whole condition list commits as one replacing value, several criteria on one
    /// field survive together, and a row whose needle is still empty names nothing.
    #[test]
    fn the_condition_list_commits_as_one_value_and_drops_empty_needles() {
        let mut cfg = Config::default();
        cfg.rules.push(Rule::default());
        let items = vec![
            (Field::Class, Op::Equals, false, "Notepad".to_string()),
            (Field::Title, Op::Contains, true, String::new()),
            (Field::Exe, Op::EndsWith, false, "chrome.exe".to_string()),
        ];
        let value = Value::Ruled { index: 0, inner: Box::new(Value::Conditions(items)) };
        assert!(edit(&mut cfg, RULE_CONDITIONS, &value));
        assert_eq!(cfg.rules[0].criteria.len(), 2);
        assert_eq!(
            cfg.rules[0].describe(),
            r#"class equals "Notepad" and executable ends with "chrome.exe""#
        );
    }

    const DOPUS: &str = r"C:\Program Files\GPSoftware\Directory Opus\dopus.exe";

    fn conflicts(toml: &str, at: usize, windows: &[Identity]) -> Vec<Conflict> {
        rule_conflicts(&Config::parse(toml), at, windows)
    }

    fn win(class: &str, exe: &str, title: &str) -> Identity {
        Identity { class: Some(class.into()), exe: Some(exe.into()), title: Some(title.into()) }
    }

    fn never(property: &'static str, by: usize) -> Vec<Conflict> {
        vec![Conflict { property, by, kind: ConflictKind::NeverApplies }]
    }

    /// Today's false alarms, from the owner's own file: a program-specific rule below
    /// other programs' rules overlaps none of them.
    #[test]
    fn rules_for_other_programs_are_silent_whatever_is_open() {
        let toml = format!(
            r#"
            [[window-rule]]
            open-on-workspace = "term"
            default-width = "1/3"
            match = {{ exe-ends-with = "WindowsTerminal.exe", class-equals = "CASCADIA_HOSTING_WINDOW_CLASS", title-contains = "✳ Build Watch" }}
            [[window-rule]]
            open-on-workspace = "kadr"
            match = {{ exe-equals = 'C:\Apps\electron.exe', class-equals = "Chrome_WidgetWin_1", title-equals = "Kadr" }}
            [[window-rule]]
            floating = false
            open-on-workspace = "files"
            default-width = "1/2"
            match = {{ exe-equals = '{DOPUS}' }}
            "#
        );
        let open = [
            win("CASCADIA_HOSTING_WINDOW_CLASS", r"C:\WindowsApps\WindowsTerminal.exe", "✳ Build Watch"),
            win("Chrome_WidgetWin_1", r"C:\Apps\electron.exe", "Kadr"),
            win("dopus.lister", DOPUS, "Documents"),
        ];
        assert_eq!(conflicts(&toml, 2, &open), []);
        assert_eq!(conflicts(&toml, 2, &[]), []);
    }

    /// The viewer window is Float by an earlier rule; the later Tile is overridden for
    /// that window only - not "never applies", the lister still gets it.
    #[test]
    fn a_later_value_is_overridden_for_the_open_window_an_earlier_rule_also_catches() {
        let toml = format!(
            r#"
            [[window-rule]]
            name = "viewer"
            floating = true
            match = {{ exe-equals = '{DOPUS}', class-equals = "dopus.viewer" }}
            [[window-rule]]
            floating = false
            match = {{ exe-equals = '{DOPUS}' }}
            "#
        );
        let open = [win("dopus.lister", DOPUS, "Documents"), win("dopus.viewer", DOPUS, "pic.png")];
        assert_eq!(
            conflicts(&toml, 1, &open),
            [Conflict { property: "Layer", by: 0, kind: ConflictKind::OpenWindows(vec![1]) }]
        );
        assert_eq!(conflicts(&toml, 1, &open[..1]), []);
        assert_eq!(conflicts(&toml, 0, &open), []);
    }

    /// Review B5: once one earlier rule makes a property never apply, no other earlier rule's
    /// open-window override of that property is reported beside it.
    #[test]
    fn a_never_applying_property_drops_every_open_window_conflict_for_it() {
        let toml = "[[window-rule]]\nfloating = false\nmatch = { exe-ends-with = \"x.exe\" }\n\
                    [[window-rule]]\nexclude = true\nmatch = { class-equals = \"VV\" }\n\
                    [[window-rule]]\nfloating = true\nmatch = { exe-ends-with = \"x.exe\", class-contains = \"V\" }\n";
        let open = [win("VV", r"C:\x.exe", "One")];
        assert_eq!(conflicts(toml, 2, &open), never("Layer", 0));
    }

    /// Subsumption: `equals` the full path implies `ends with` its file; no conditions
    /// imply everything; case never matters.
    #[test]
    fn an_earlier_rule_every_condition_of_which_this_one_implies_shadows_it_for_good() {
        let toml = format!(
            "[[window-rule]]\ndefault-width = \"1/3\"\nmatch = {{ exe-ends-with = '\\DOPUS.exe' }}\n\
             [[window-rule]]\ndefault-width = \"1/2\"\nmatch = {{ exe-equals = '{DOPUS}' }}\n"
        );
        assert_eq!(conflicts(&toml, 1, &[]), never("Width", 0));
        let toml = "[[window-rule]]\ndefault-width = \"1/3\"\n[[window-rule]]\ndefault-width = \"1/2\"\nmatch = { class-contains = \"x\" }\n";
        assert_eq!(conflicts(toml, 1, &[]), never("Width", 0));
        // A start implies a contained piece of itself.
        let toml = "[[window-rule]]\ndefault-width = \"1/3\"\nmatch = { title-contains = \"ab\" }\n\
                    [[window-rule]]\ndefault-width = \"1/2\"\nmatch = { title-starts-with = \"xaby\" }\n";
        assert_eq!(conflicts(toml, 1, &[]), never("Width", 0));
        // The other way round proves nothing.
        assert_eq!(conflicts(toml, 0, &[]), []);
    }

    #[test]
    fn negations_imply_nothing_and_an_equal_value_is_silent() {
        let toml = "[[window-rule]]\ndefault-width = \"1/3\"\nmatch = { class-not-equals = \"x\" }\n\
                    [[window-rule]]\ndefault-width = \"1/2\"\nmatch = { class-not-equals = \"x\" }\n";
        // No window open: a negation proves nothing, so nothing is certain.
        assert_eq!(conflicts(toml, 1, &[]), []);
        let toml = "[[window-rule]]\ndefault-width = \"1/3\"\n[[window-rule]]\ndefault-width = \"1/3\"\n";
        assert_eq!(conflicts(toml, 1, &[win("y", "a.exe", "t")]), []);
    }

    /// Exclude is or-ed: an earlier one beats any later Layer, a later one is never beaten.
    #[test]
    fn an_earlier_exclude_overrides_a_later_layer_and_a_later_exclude_is_never_overridden() {
        let toml = "[[window-rule]]\nexclude = true\n[[window-rule]]\nfloating = false\n";
        assert_eq!(conflicts(toml, 1, &[]), never("Layer", 0));
        let toml = "[[window-rule]]\nfloating = false\n[[window-rule]]\nexclude = true\n";
        assert_eq!(conflicts(toml, 1, &[win("y", "a.exe", "t")]), []);
    }

    /// A name outranks a slot: an earlier name overrides a later slot, not the reverse.
    #[test]
    fn an_earlier_workspace_name_overrides_a_later_slot_and_not_the_reverse() {
        let toml = "[[window-rule]]\nopen-on-workspace = \"web\"\n[[window-rule]]\nopen-on-workspace-slot = 3\n";
        assert_eq!(conflicts(toml, 1, &[]), never("Workspace", 0));
        let toml = "[[window-rule]]\nopen-on-workspace-slot = 3\n[[window-rule]]\nopen-on-workspace = \"web\"\n";
        assert_eq!(conflicts(toml, 1, &[win("y", "a.exe", "t")]), []);
    }

    /// Both hold for one property and one earlier rule: the stronger word only. The
    /// flags Keys and Every workspace never conflict.
    #[test]
    fn never_applies_swallows_the_open_window_report_and_flags_never_conflict() {
        let toml = "[[window-rule]]\nopen-on-output = \"A\"\ninhibit-binds = true\n\
                    [[window-rule]]\nopen-on-output = \"B\"\nsticky = true\n";
        assert_eq!(conflicts(toml, 1, &[win("y", "a.exe", "t")]), never("Monitor", 0));
    }

    #[test]
    fn a_conflict_reads_as_a_line_naming_the_earlier_rule_and_the_windows() {
        let toml = "[[window-rule]]\nname = \"viewer\"\nopen-in-column = \"a\"\nmatch = { class-equals = \"v\" }\n\
                    [[window-rule]]\nopen-in-column = \"b\"\nmatch = { exe-ends-with = \"x.exe\" }\n\
                    [[window-rule]]\nopen-in-column = \"c\"\n\
                    match = { class-equals = \"V\", exe-ends-with = \"x.exe\" }\n";
        let cfg = Config::parse(toml);
        let open = [win("v", r"C:\x.exe", "One"), win("v", r"C:\x.exe", "Two")];
        let lines = conflict_lines(&cfg, 1, &open);
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].by, lines[0].name.as_str()), (0, "viewer"));
        assert_eq!(lines[0].text, "Column is decided by #1 viewer for One, Two");
        let lines = conflict_lines(&cfg, 2, &[]);
        assert_eq!(lines[0].text, "Column never applies \u{2014} #1 viewer catches every window this rule catches");
    }

    #[test]
    fn width_segment_answers_none_for_unset_or_a_bare_fraction() {
        assert_eq!(width_segment(None), None);
        assert_eq!(width_segment(Some(DefaultWidth::Fraction(0.42))), None);
        assert_eq!(width_segment(config::parse_width("1/2")), Some(1));
    }

    /// `workspace-slots` R-08, the write half: picking a slot writes the slot and clears a
    /// name that would outrank it; `(none)` clears both; and the slot reaches `rules.toml`.
    #[test]
    fn picking_a_slot_writes_the_slot_and_clears_the_name() {
        let mut cfg = Config::parse(
            r#"
            [[window-rule]]
            open-on-workspace = "web"
            match = { exe-ends-with = "chrome.exe" }
            "#,
        );
        let pick = |t: &str| Value::Ruled { index: 0, inner: Box::new(Value::Text(t.into())) };
        assert!(edit(&mut cfg, "rule.open-on-workspace", &pick("7 \u{00B7} music")));
        assert_eq!(cfg.rules[0].properties.slot, Some(6));
        assert_eq!(cfg.rules[0].properties.workspace, None);
        assert!(rules_toml(&cfg).contains("open-on-workspace-slot = 7"), "{}", rules_toml(&cfg));
        assert_eq!(Config::parse(&rules_toml(&cfg)).rules[0].properties.slot, Some(6));

        assert!(edit(&mut cfg, "rule.open-on-workspace", &pick("")));
        assert_eq!((cfg.rules[0].properties.slot, cfg.rules[0].properties.workspace.clone()), (None, None));
    }

    // ------------------------------------------------ the effects a rule sets (rules-redesign/05)

    fn outs() -> Vec<config::Output> {
        two_screens()
    }

    fn rule_of(toml: &str) -> Rule {
        Config::parse(toml).rules.remove(0)
    }

    #[test]
    fn only_what_the_rule_sets_is_an_effect() {
        assert_eq!(effects_set(&Properties::default()), []);
        let r = rule_of("[[window-rule]]\nopen-on-workspace-slot = 3\ndefault-width = \"1/3\"\ninhibit-binds = true\nfloating = false\n");
        assert_eq!(
            effects_set(&r.properties),
            [RuleEffect::Layer, RuleEffect::Workspace, RuleEffect::Width, RuleEffect::Keys]
        );
        let r = rule_of("[[window-rule]]\nopen-on-output = 'X'\nopen-in-column = \"c\"\nsticky = true\n");
        assert_eq!(effects_set(&r.properties), [RuleEffect::Layer, RuleEffect::Monitor, RuleEffect::Column]);
    }

    #[test]
    fn the_add_menu_offers_only_unset_and_applicable_effects() {
        use RuleEffect::*;
        let plain = Config::parse("[[window-rule]]\nmatch = { class-equals = \"x\" }\n");
        assert_eq!(effects_available(&plain, &outs(), &plain.rules[0]), [Layer, Workspace, Monitor, Width, Keys, HoldFocus, Corners, Opacity], "no Column: none declared");
        let cols = Config::parse("[[column]]\nname = \"chat\"\n[[window-rule]]\nopen-on-workspace-slot = 2\nmatch = { class-equals = \"x\" }\n");
        assert_eq!(effects_available(&cols, &outs(), &cols.rules[0]), [Layer, Monitor, Column, Width, Keys, HoldFocus, Corners, Opacity], "Workspace is set");
        let float = Config::parse("[[column]]\nname = \"chat\"\n[[window-rule]]\nfloating = true\nmatch = { class-equals = \"x\" }\n");
        assert_eq!(effects_available(&float, &outs(), &float.rules[0]), [Workspace, Monitor, Keys, HoldFocus, Corners, Opacity], "no Column or Width while Float");
        let sticky = Config::parse("[[column]]
name = \"chat\"
[[window-rule]]
sticky = true
match = { class-equals = \"x\" }
");
        assert_eq!(effects_available(&sticky, &outs(), &sticky.rules[0]), [Workspace, Monitor, Keys, HoldFocus, Corners, Opacity], "Sticky floats too");
        let titled = Config::parse("[[window-rule]]\nmatch = { title-contains = \"x\" }\n");
        assert_eq!(effects_available(&titled, &outs(), &titled.rules[0]), [Layer, Workspace, Monitor, Width, Keys, HoldFocus, Corners, Opacity], "a title takes Layer and Keys too: latched");
        assert_eq!(effects_available(&plain, &[], &plain.rules[0]), [Layer, Workspace, Width, Keys, HoldFocus, Corners, Opacity], "no monitor connected");
    }

    #[test]
    fn adding_an_effect_sets_its_default_and_stopping_it_clears_it() {
        use RuleEffect::*;
        let mut cfg = Config::parse(
            "[[column]]\nname = \"chat\"\n[[column]]\nname = \"mail\"\n\
             [[window-rule]]\nmatch = { class-equals = \"x\" }\n",
        );
        let ruled = |v: Value| Value::Ruled { index: 0, inner: Box::new(v) };
        let defaults = [
            (Layer, Value::Text("Tile".into())),
            (Workspace, Value::Text("1".into())),
            (Monitor, Value::Text(r"\\.\DISPLAY1".into())),
            (Column, Value::Text("chat".into())),
            (Width, Value::Text("1/2".into())),
            (Keys, Value::Flag(true)),
            (Opacity, Value::Text("on".into())),
        ];
        for (effect, want) in defaults {
            let rule = cfg.rules[0].clone();
            assert_eq!(effect_default(&cfg, &outs(), &rule, effect), Some(want.clone()), "{effect:?}");
            assert!(edit(&mut cfg, effect.id(), &ruled(want)), "{effect:?}");
            assert!(effects_set(&cfg.rules[0].properties).contains(&effect), "{effect:?} is set");
        }
        for effect in RuleEffect::ALL {
            assert!(edit(&mut cfg, effect.id(), &ruled(effect.clearing())), "{effect:?}");
        }
        assert_eq!(effects_set(&cfg.rules[0].properties), []);
        assert_eq!(effect_default(&cfg, &[], &cfg.rules[0].clone(), Monitor), None, "no monitor to default to");
        assert_eq!(effect_default(&Config::default(), &outs(), &Rule::default(), Column), None, "no column declared");
    }

    #[test]
    fn an_opacity_number_is_clamped_whatever_its_size() {
        let mut slot = None;
        for (text, want) in [("300", 100), ("5", 20), ("70", 70), ("99999999999", 100), ("-4", 20)] {
            assert!(set_opacity(&mut slot, text, 90), "{text}");
            assert_eq!(slot, Some(want), "{text}");
        }
        assert!(!set_opacity(&mut slot, "abc", 90));
    }

    #[test]
    fn the_float_row_shows_for_a_float_rule_or_a_kept_rectangle() {
        let p = |t: &str| rule_of(t).properties;
        assert!(shows_float(&p("[[window-rule]]\nfloating = true\n")));
        assert!(shows_float(&p("[[window-rule]]\nfloating-size = \"10x10\"\n")));
        assert!(!shows_float(&p("[[window-rule]]\nfloating = false\n")));
        assert!(!shows_float(&Properties::default()));
    }

    #[test]
    fn a_rule_id_the_editor_does_not_know_is_refused() {
        let mut cfg = Config::default();
        cfg.rules.push(Rule::default());
        let v = Value::Ruled { index: 0, inner: Box::new(Value::Text("x".into())) };
        assert!(!edit(&mut cfg, "rule.no-such-field", &v));
    }

    // ------------------------------------------------ workspace slots (`workspace-slots`)
    // Moved from the retired Direct2D window's shell tests (`configurator-port/03`), body unchanged.

    fn two_screens() -> Vec<config::Output> {
        vec![
            config::Output { name: r"\\.\DISPLAY1".into(), id: crate::model::ids::MonitorId(1), primary: true, key: None, label: None },
            config::Output { name: r"\\.\DISPLAY2".into(), id: crate::model::ids::MonitorId(2), primary: false, key: None, label: None },
        ]
    }

    fn slotted(name: &str, output: Option<&str>, slot: usize) -> NamedWorkspace {
        NamedWorkspace { name: name.into(), output: output.map(str::to_string), slot: Some(slot) }
    }

    /// R-08: the ten slots of the rule's own monitor, named where a name is declared.
    #[test]
    fn the_rules_workspace_list_is_the_ten_slots_of_the_rules_monitor() {
        let cfg = Config {
            workspaces: vec![slotted("web", None, 1), slotted("mail", Some(r"\\.\DISPLAY2"), 4)],
            ..Config::default()
        };
        let outs = two_screens();
        let (value, primary) = workspace_cell(&cfg, &outs, Some(&Properties::default()));
        assert_eq!(value, "");
        assert_eq!(primary.len(), 10);
        assert_eq!(primary[0], "1");
        assert_eq!(primary[1], "2 \u{00B7} web");
        assert_eq!(primary[9], "10");

        let on_second = Properties { output: Some(r"\\.\DISPLAY2".into()), slot: Some(4), ..Properties::default() };
        let (value, second) = workspace_cell(&cfg, &outs, Some(&on_second));
        assert_eq!(value, "5 \u{00B7} mail");
        assert_eq!(second[1], "2", "web is the primary's, not this monitor's");

        // A rule still aiming by name shows the name's slot on its own monitor, and the
        // bare name - offered as unfamiliar - on another.
        let by_name = Properties { workspace: Some("WEB".into()), ..Properties::default() };
        assert_eq!(workspace_cell(&cfg, &outs, Some(&by_name)).0, "2 \u{00B7} web");
        let elsewhere = Properties { output: Some(r"\\.\DISPLAY2".into()), ..by_name };
        assert_eq!(workspace_cell(&cfg, &outs, Some(&elsewhere)).0, "WEB");
    }
}
