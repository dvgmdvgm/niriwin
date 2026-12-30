//! Window rules: **identity plus a rule set in, a verdict and a property set out**.
//!
//! A standing instruction, written by the user, that recognises a window by its
//! [`Identity`] and changes what the program would otherwise decide about it on its own
//! (CONTEXT.md, *Window rule*). Everything here is a pure function over owned data:
//! this module reads no file, holds no state and knows nothing about TOML - the grammar
//! lives in [`crate::model::config`], which calls [`criterion`] key by key.
//!
//! Four rules carry the file and none of them may be simplified away:
//!
//! * **Three fields, four operators, and their four negations, as flat keys.**
//!   `class-equals`, `exe-not-ends-with`, `title-contains`. Twenty-four keys, matched
//!   case-insensitively, and no nesting anywhere.
//! * **Several criteria in one rule join by *and*; a second rule is how *or* is
//!   written.** There is no other join in the program and no key that spells one.
//! * **A negation tested against a field that could not be read does not match.**
//!   "Not Chrome" about a window nobody can name is a guess, and issue 08's rule is
//!   that an unreadable property is a refusal rather than a guess.
//! * **The config's tolerance inverts inside `match`** - see [`crate::model::config`],
//!   which owns that half. Here the inversion shows up only as [`criterion`] answering
//!   `None`: a criterion this version has no word for cannot be stepped over, because
//!   stepping over it *widens* what the rule catches.
//!
//! Regex and a `NOT` section are **additive slots**, not omissions: `class-matches` and
//! a nested section are simply keys this version does not know, so a rule using one is
//! dropped whole and says so. That is the same answer they will stop giving on the day
//! the slots are filled, and no code here has to change for it.

use crate::model::attrs::Identity;
use crate::model::config::{CornerShape, DefaultWidth};

/// Which of the three identity fields a criterion reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Class,
    Exe,
    Title,
}

impl Field {
    fn of(self, id: &Identity) -> Option<&String> {
        match self {
            Field::Class => id.class.as_ref(),
            Field::Exe => id.exe.as_ref(),
            Field::Title => id.title.as_ref(),
        }
    }

    /// Every field, in the order the panel's own field drop-down offers them
    /// (`spec.md` §6, ticket `28`) - the condition list's own "which of the three", not
    /// the file's `<field>-` prefix.
    pub const ALL: [Field; 3] = [Field::Class, Field::Exe, Field::Title];

    /// The word a condition row's own field drop-down shows - Title Case, since this is
    /// a control's label and not a phrase's own lower-case word ([`Criterion::phrase`]
    /// is the sentence-case reader, this is the picker's).
    pub fn word(self) -> &'static str {
        match self {
            Field::Class => "Class",
            Field::Exe => "Executable",
            Field::Title => "Title",
        }
    }
}

/// The four operators. Negation is carried beside one rather than doubling the list:
/// `class-not-equals` is `equals` read backwards and is nothing else.
///
/// **No `ALL` and no display word here**, unlike [`Field`]. `look/28` gave this enum both,
/// for a drop-down that listed the four operators with a separate "not" toggle beside it;
/// `niriwin-rules/03` folded the negation back into the list, so the eight
/// `(word, operator, negated)` rows the shell keeps are the whole vocabulary a person
/// reads, and a four-word list of bare operators would be a second one agreeing with
/// nothing. A field has no second half to fold in, which is why `Field` still carries its
/// own pair. The *file's* four words are [`OPS`]', read by [`criterion`] and
/// [`Criterion::key`], and they are a different thing from what a person sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Equals,
    Contains,
    StartsWith,
    EndsWith,
}

const FIELDS: [(&str, Field); 3] = [
    ("class-", Field::Class),
    ("exe-", Field::Exe),
    ("title-", Field::Title),
];

const OPS: [(&str, Op); 4] = [
    ("equals", Op::Equals),
    ("contains", Op::Contains),
    ("starts-with", Op::StartsWith),
    ("ends-with", Op::EndsWith),
];

/// One flat key of a `match` section, resolved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Criterion {
    field: Field,
    op: Op,
    negated: bool,
    /// Lower-cased once, here, so matching is case-insensitive without lower-casing a
    /// needle on every window of every rescan.
    needle: String,
    /// The needle **before** the lower-casing above. Kept for two readers, the rail and
    /// the panel: a rule read out of the file, shown in a row or a phrase and written
    /// back has to be the same rule, and a full executable path lower-cased on the way
    /// through would be a different string in every diagnostic that ever printed it
    /// (`spec.md` §6, ticket 27 - the lower-cased form never reaches a screen or a log).
    raw: String,
}

/// **One key of a `match` section.** `None` is the whole of the inverted tolerance from
/// this side: the caller drops the entire rule rather than stepping over the key.
///
/// The key is `<field>-[not-]<operator>` and nothing else - there is no nesting, no
/// list value, and no second spelling of any of the twenty-four.
pub fn criterion(key: &str, needle: &str) -> Option<Criterion> {
    let key = key.trim();
    let (field, rest) = FIELDS
        .iter()
        .find_map(|(prefix, f)| Some((*f, key.strip_prefix(prefix)?)))?;
    let (negated, rest) = match rest.strip_prefix("not-") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let op = OPS
        .iter()
        .find(|(name, _)| *name == rest)
        .map(|(_, o)| *o)?;
    Some(Criterion {
        field,
        op,
        negated,
        needle: needle.to_lowercase(),
        raw: needle.to_string(),
    })
}

impl Criterion {
    /// Case-insensitively, and `false` for a field that could not be read - **the
    /// negation included**, which is the one asymmetry in this file and the reason it
    /// is written out rather than folded into the expression below.
    pub fn matches(&self, id: &Identity) -> bool {
        let Some(text) = self.field.of(id) else {
            return false;
        };
        let hay = text.to_lowercase();
        let hit = match self.op {
            Op::Equals => hay == self.needle,
            Op::Contains => hay.contains(&self.needle),
            Op::StartsWith => hay.starts_with(&self.needle),
            Op::EndsWith => hay.ends_with(&self.needle),
        };
        hit != self.negated
    }

    /// Does this criterion read the title? A title rule's predicate properties are latched
    /// per window rather than re-read ([`Latch`], CONTEXT.md, *Predicate property*).
    pub fn reads_title(&self) -> bool {
        self.field == Field::Title
    }

    /// Which of the three fields this criterion reads. Asked by the configurator, whose
    /// condition list shows one row per criterion and reads each row's own field back
    /// through this (`spec.md` §6, ticket `28` - a row is no longer pinned to a field).
    pub fn field(&self) -> Field {
        self.field
    }

    /// Which of the four operators this criterion tests - the condition row's own
    /// operator drop-down reads this back, unfolded from [`Criterion::negated`] rather
    /// than the eight-way `phrase()` word (`spec.md` §6, ticket `28`).
    pub fn op(&self) -> Op {
        self.op
    }

    /// Whether this criterion is negated - the condition row's own "not" toggle.
    pub fn negated(&self) -> bool {
        self.negated
    }

    /// The needle **as written**, case included - the condition row's own text field
    /// reads and writes this, never [`Criterion`]'s private, already-lower-cased
    /// matching form.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// **Built directly, not parsed** (`spec.md` §6, ticket `28`): a condition row hands
    /// over four already-typed values - two drop-downs, a toggle and a text field - so
    /// there is no string for [`criterion`] to take apart. The one door every other
    /// `Criterion` is born through, [`criterion`], stays [`crate::model::config`]'s own -
    /// this is the configurator's.
    pub fn new(field: Field, op: Op, negated: bool, needle: &str) -> Criterion {
        Criterion { field, op, negated, needle: needle.to_lowercase(), raw: needle.to_string() }
    }

    /// **The criterion without its field**: the operator as the file spells it and the
    /// needle as it was written - `equals Notepad`, `not-ends-with chrome.exe`.
    ///
    /// The exact pair one row of the configurator shows, and the exact text that, read
    /// back through [`criterion`] with the row's field prefix, yields this criterion
    /// again. There is no second vocabulary in it: the operator words are the file's own,
    /// and so is the negation prefix.
    pub fn spelled(&self) -> String {
        let op = OPS
            .iter()
            .find(|(_, o)| *o == self.op)
            .map_or("", |(name, _)| *name);
        let not = if self.negated { "not-" } else { "" };
        format!("{not}{op} {}", self.raw)
    }

    /// **The `match` key this criterion was read from, spelled back**:
    /// `<field>-[not-]<operator>`, the exact string [`criterion`] takes apart. The one
    /// caller is Copy as TOML (`spec.md` §6), which writes the rule set out as
    /// `[[window-rule]]` blocks a person pastes back into the file - so this is the
    /// inverse of the parser and nothing else, and there is no second spelling of any of
    /// the twenty-four keys anywhere.
    pub fn key(&self) -> String {
        let field = FIELDS
            .iter()
            .find(|(_, f)| *f == self.field)
            .map_or("", |(prefix, _)| *prefix);
        let not = if self.negated { "not-" } else { "" };
        let op = OPS
            .iter()
            .find(|(_, o)| *o == self.op)
            .map_or("", |(name, _)| *name);
        format!("{field}{not}{op}")
    }

    /// **The criterion, in one sentence** - the field and the operator as words, the
    /// needle quoted and in the case it was written: `title contains "Gmail"`. The one
    /// pure function the rail row and every diagnostic both call (`spec.md` §6, ticket
    /// 27): a screen humanized and a log left in the file's own key form would be two
    /// spellings of the same thing to keep in step forever, so [`Rule::describe`] - which
    /// feeds both the rail's condition line and the log's own `RuleApplied` diagnostic -
    /// calls this and nothing else.
    ///
    /// An **executable** criterion names its needle by file name alone, never the full
    /// path: the containment rule governs a control that *holds* a value, and this
    /// prints a pointer to one - a pointer may be shorter than its referent, and the
    /// full path still stands in the panel's own field ([`Criterion::spelled`]).
    pub fn phrase(&self) -> String {
        let field = match self.field {
            Field::Class => "class",
            Field::Exe => "executable",
            Field::Title => "title",
        };
        let op = match (self.op, self.negated) {
            (Op::Equals, false) => "equals",
            (Op::Equals, true) => "does not equal",
            (Op::Contains, false) => "contains",
            (Op::Contains, true) => "does not contain",
            (Op::StartsWith, false) => "starts with",
            (Op::StartsWith, true) => "does not start with",
            (Op::EndsWith, false) => "ends with",
            (Op::EndsWith, true) => "does not end with",
        };
        let needle = match self.field {
            Field::Exe => self.raw.rsplit(['\\', '/']).next().unwrap_or(self.raw.as_str()),
            _ => self.raw.as_str(),
        };
        format!("{field} {op} {needle:?}")
    }
}

/// What a rule sets when it catches a window.
///
/// Every property is one of three kinds, and the kind follows from which
/// authority owns the value it sets (CONTEXT.md). The **appearance** properties
/// (`active-opacity`, `inactive-opacity`) set how a window is drawn, which no hand
/// authors: re-evaluated on every event, never latched, so a title rule follows the title
/// live. The **predicate** properties are five - `exclude`, `floating`, `inhibit_binds`,
/// `sticky` and `hold_focus` - and the whole set is closed: each overrides a verdict reality authors, so each is re-evaluated on every
/// event and every rescan and none of them is ever cached - except what a rule that
/// reads a title says, which is latched per window at birth ([`Latch`]).
///
/// The last kind is the **seeding** properties (ticket 21): the model authors a
/// window's place and its geometry, so a rule that re-asserted either on every rescan
/// would be fighting the person who moved the window by hand. They are applied at
/// adoption and **re-applied while - and only while - the aspect still holds the value
/// the model put down** ([`crate::model::layout::Layout::reseed`]): a hand on it is
/// what makes the rule silent about it, and nothing else is. That is also what lets
/// them read a title, which a predicate property may not: a rule catching a window
/// whose title arrived a second after it opened seeds it then, and a title that churns
/// afterwards moves nothing the user has since touched.
///
/// `Copy` and `Eq` are gone from here and from everything holding one, and not by
/// oversight: a workspace is named by a `String` and a width can be a fraction.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Properties {
    /// Never manage this window: it is not observed into the layout at all. The one
    /// refusal in the program that is a *policy* rather than a fact of the window, and
    /// it is a rule's to say - "refusing to manage a window is a rule's to say; forcing
    /// management of one reality refused is not" (CONTEXT.md).
    pub exclude: bool,
    /// **Predicate**: which layer this window lives in, whatever the placement tiers
    /// would have made of its style bits. `Some(true)` is the picture-in-picture player
    /// that must never become a column; `Some(false)` is the editor's search dialog,
    /// owned and frameless and floated twice over by the tiers, that the person wants in
    /// the strip anyway. **`None` is not a third answer** - it is the rule saying nothing
    /// about the layer, which is what leaves the predicate its own verdict.
    ///
    /// One key with two values rather than two keys with one each, because the axis has
    /// two ends and a person who wrote both would have written a contradiction
    /// (`niriwin-v1/03`, which specified exactly this and shipped only half of it).
    ///
    /// It outranks every automatic and is outranked by exactly one thing, the user's
    /// own float/unfloat gesture: the gesture is stored as the manual override the
    /// placement predicate already consults first, so the rule re-firing on the next
    /// event finds the gesture there and does not fight it - in **both** directions.
    pub floating: Option<bool>,
    /// **Predicate**: while this window holds the foreground, every chord the program
    /// owns is handed straight back to it - the declared escape hatch for the Alt
    /// convention, written in one line for a program with its own rich shortcuts.
    ///
    /// Deliberately **all or nothing**, and deliberately without a verb: there is no
    /// `toggle-binds-inhibit` and no per-window override, because a keyboard that is
    /// sometimes ours and sometimes not is a keyboard nobody can predict. The door was
    /// closed negatively by ticket 03 and stays closed.
    pub inhibit_binds: bool,
    /// **Predicate**: while this window holds the foreground, nothing but the person
    /// takes it away - a background program raising itself is handed the foreground
    /// straight back, so neither the screen nor the strip's viewport leaves the game.
    /// Alt+Tab, the Win key, a click outside the window and NiriWin's own chords still
    /// move it (CONTEXT.md, *Predicate property*). Like `inhibit-binds` it does not
    /// care whether the window is managed.
    pub hold_focus: bool,
    /// **Predicate**: the window follows whichever workspace its monitor is showing
    /// instead of parking with its own. Only a float can follow a viewport, so this
    /// also asks for the floating layer - as a request `floating` outranks: with
    /// `floating = false` beside it the window is a column and `sticky` is inert.
    /// The always-on-top bit is the other door to the same state (CONTEXT.md, *Sticky*).
    pub sticky: bool,
    /// **Seeding**: the name of the workspace this window is born on, as written. A
    /// name and never an index - indices are per monitor and renumber, and the name is
    /// the only handle config has. Resolving it is the layout's, because only the
    /// layout knows which workspaces exist; a name nobody answers to is stepped over
    /// with a diagnostic and the window is born by the ordinary rules. **Creating the
    /// workspace is not an option**: a name comes from `[[workspace]]` and nowhere else.
    pub workspace: Option<String>,
    /// **Seeding**: which of the ten slots this window is born on, 0-based
    /// (`open-on-workspace-slot = 3` in the file) - of the monitor [`Properties::output`]
    /// names, or of the primary when it names none. A slot is always there (ADR 0003),
    /// so unlike a name it cannot go unanswered; only its monitor can. A name outranks
    /// it, because a name already carries its own monitor and slot.
    pub slot: Option<usize>,
    /// **Seeding**: what this window's column is born at, in the same vocabulary and
    /// through the same parser as the global `[window] default-width` - one value said
    /// in two places, the global one being the default the rule overrides.
    pub width: Option<DefaultWidth>,
    /// **Seeding**: the name of the column this window joins, as written - the whole of
    /// `open-in-column` (ticket 23). A name and never a shape: the *target* of a rule is
    /// named rather than computed, which is why two windows share a column only because
    /// two rules named the same column and never because they resembled each other.
    ///
    /// Resolving it is split like [`Properties::workspace`]'s: whether the name was
    /// declared at all is [`crate::model::config`]'s `[[column]]` list, and whether a
    /// column of that name is standing on the target workspace is the layout's.
    pub column: Option<String>,
    /// **Seeding**: the monitor this window is born on, by the device name the shell
    /// enumerates - `open-on-output`, the same string `[[workspace]] open-on-output`
    /// already takes and resolved the same case-insensitive way (`niriwin-rules/01`).
    /// A window a rule sends to a monitor is born on that monitor's **active**
    /// workspace; `open-on-workspace` outranks it outright, because a named workspace
    /// already carries a monitor, so this is consulted only when that one is silent.
    /// Resolving it is the layout's, exactly as [`Properties::workspace`]'s is: this
    /// module knows no monitor, and a name nobody answers to is stepped over with a
    /// diagnostic worded like the workspace one.
    pub output: Option<String>,
    /// **Seeding**: a floated window's birth **size**, in logical pixels
    /// (`floating-size = "1200x800"`). Independent of [`Properties::float_pos`] - a
    /// size alone keeps the window's own origin - and honoured in exactly one place,
    /// [`crate::model::layout::Layout::float_window`], the funnel that already stores a
    /// float's rectangle instead of computing one. Inert on a window the rules did not
    /// float, for the reason [`Properties::width`] is inert on one they did: the model
    /// never authors a column's geometry from a property meant for the other layer.
    pub float_size: Option<(i32, i32)>,
    /// **Seeding**: a floated window's birth **position**, in logical pixels relative
    /// to the work area of the monitor it is born on (`floating-position = "100,80"`).
    /// See [`Properties::float_size`] for the rest of the sentence - independence,
    /// funnel and inertness are shared word for word.
    pub float_pos: Option<(i32, i32)>,
    /// **Live**: `open-fullscreen` - a window that covers its monitor is taken as
    /// application fullscreen, and one that does not opens fullscreen by the verb. Without
    /// it a window that opens covering its monitor is tiled as an ordinary column.
    pub fullscreen: bool,
    /// **Live**: the corner shape DWM draws this window with, over `[window] corners`.
    /// Re-read on every observation (a title may feed it) and not seeded: no hand on a
    /// window can author its corners, so there is nothing for a rule to leave alone.
    pub corners: Option<CornerShape>,
    /// **Seeding**: what [`Properties::float_pos`] is counted from (`relative-to`). `None`
    /// is the top-left, which is what every rule written before the key existed means.
    pub float_anchor: Option<Anchor>,
    /// **Appearance**: the percent this window shows at while focused / while not
    /// (`active-opacity`, `inactive-opacity`), over `[window]`'s. Each key alone: one left
    /// unset falls through to the global.
    pub active_opacity: Option<u8>,
    pub inactive_opacity: Option<u8>,
}

/// Where a floating position is counted from: a corner of the work area, or the middle
/// of one of its sides.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Top,
    Bottom,
    Left,
    Right,
}

impl Anchor {
    pub const ALL: [Anchor; 8] = [
        Anchor::TopLeft,
        Anchor::TopRight,
        Anchor::BottomLeft,
        Anchor::BottomRight,
        Anchor::Top,
        Anchor::Bottom,
        Anchor::Left,
        Anchor::Right,
    ];

    pub fn word(self) -> &'static str {
        match self {
            Anchor::TopLeft => "top-left",
            Anchor::TopRight => "top-right",
            Anchor::BottomLeft => "bottom-left",
            Anchor::BottomRight => "bottom-right",
            Anchor::Top => "top",
            Anchor::Bottom => "bottom",
            Anchor::Left => "left",
            Anchor::Right => "right",
        }
    }

    pub fn parse(word: &str) -> Option<Anchor> {
        Anchor::ALL.into_iter().find(|a| a.word().eq_ignore_ascii_case(word.trim()))
    }

    /// The window's top-left in a work area of `work` (x, y, w, h), for a window of size
    /// `win` offset `(dx, dy)` inward from the anchor. A side centres along itself and
    /// ignores the offset in that direction.
    pub fn place(self, work: (f64, f64, f64, f64), win: (f64, f64), (dx, dy): (f64, f64)) -> (f64, f64) {
        let (x, y, w, h) = work;
        let (left, right) = (x + dx, x + w - win.0 - dx);
        let (top, bottom) = (y + dy, y + h - win.1 - dy);
        let (mid_x, mid_y) = (x + (w - win.0) / 2.0, y + (h - win.1) / 2.0);
        match self {
            Anchor::TopLeft => (left, top),
            Anchor::TopRight => (right, top),
            Anchor::BottomLeft => (left, bottom),
            Anchor::BottomRight => (right, bottom),
            Anchor::Top => (mid_x, top),
            Anchor::Bottom => (mid_x, bottom),
            Anchor::Left => (left, mid_y),
            Anchor::Right => (right, mid_y),
        }
    }
}

impl Properties {
    /// **The predicate properties this set holds, by their file keys** - the closed set
    /// of five, filtered to the ones actually set.
    ///
    /// One reader today, the configurator, which locks its Title field on exactly this
    /// answer and names the property in the reason. The other half of the same
    /// prohibition lives in [`crate::model::config`], which steps a title-reading
    /// property over at parse; a fourth predicate property is a line in both.
    pub fn predicates(&self) -> Vec<&'static str> {
        [
            ("exclude", self.exclude),
            // Either value is the property being *set*: the title lock is about which
            // fields a verdict may be recomputed from, not about which way it points.
            ("floating", self.floating.is_some()),
            ("inhibit-binds", self.inhibit_binds),
            ("sticky", self.sticky),
            ("hold-focus", self.hold_focus),
        ]
        .into_iter()
        .filter(|(_, set)| *set)
        .map(|(key, _)| key)
        .collect()
    }
}

/// Where a flattened rule came from: the top-level rule, and which of its exceptions (`None`
/// for the parent itself). For the configurator only; like the name, it decides nothing about matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub rule: usize,
    pub exception: Option<usize>,
}

/// One standing instruction: what it recognises, and what it sets.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rule {
    pub criteria: Vec<Criterion>,
    /// **`match-any`**: when non-empty, at least one of these must hold as well. Empty is
    /// absent; a single entry is the same as a plain criterion and is written as one.
    pub any_of: Vec<Criterion>,
    /// **`[[window-rule.except]]`**, in written order. Only the tree has them; the engine
    /// reads [`flatten`]ed rules, whose own list is empty.
    pub exceptions: Vec<Rule>,
    /// Flattened exceptions only: the parent's `any_of`, required beside the exception's own.
    pub parent_any_of: Vec<Criterion>,
    /// Flattened rules only: the back-reference to the tree.
    pub origin: Option<Origin>,
    pub properties: Properties,
    /// **The group this rule belongs to**, or `None` for a rule that stands alone.
    ///
    /// Read by the configurator and by nothing else: the name decides nothing about
    /// which windows are caught, and rules sharing one name are one group (CONTEXT.md,
    /// *Rule group*). Duplicates are therefore the mechanism and never an error - a
    /// rule's criteria are joined by *and* and disjunction is a second rule, so "the same
    /// instruction for five programs" is five rules and the name is what lets a person
    /// see them as the one instruction they meant.
    ///
    /// Deliberately not a [`Properties`] field: a group is not something a rule sets
    /// about a window. Deliberately absent from [`Rule::describe`] for the reason written
    /// on [`Criterion::written`]: a diagnostic names the criteria, which cannot go stale.
    pub name: Option<String>,
}

impl Rule {
    /// **And**, across every criterion. A rule with no criteria at all catches every
    /// window - that is what "no criteria" means, not a mistake, and it is how "every
    /// window" is written. The spec rejected a minimum length for a criterion for the
    /// same reason: diagnostics answer a too-wide rule, a refusal to parse does not.
    pub fn matches(&self, id: &Identity) -> bool {
        self.criteria.iter().all(|c| c.matches(id))
            && [&self.any_of, &self.parent_any_of].iter().all(|l| l.is_empty() || l.iter().any(|c| c.matches(id)))
    }

    /// The rule's condition, in one sentence, for the rail's first line and for every
    /// diagnostic that names a rule. **Degenerate is named in words, not in alarm**
    /// (`spec.md` §6, ticket 27): a rule with no criteria catches every window, and
    /// "any window" says so without frightening a reader who wrote it on purpose.
    pub fn describe(&self) -> String {
        let phrases = |cs: &[Criterion], join: &str| cs.iter().map(Criterion::phrase).collect::<Vec<_>>().join(join);
        let mut parts = Vec::new();
        if !self.criteria.is_empty() {
            parts.push(phrases(&self.criteria, " and "));
        }
        let groups = [&self.parent_any_of, &self.any_of].into_iter().filter(|l| !l.is_empty());
        let alone = parts.is_empty() && groups.clone().count() == 1;
        for l in groups {
            parts.push(if alone { phrases(l, " or ") } else { format!("({})", phrases(l, " or ")) });
        }
        if parts.is_empty() { "any window".to_string() } else { parts.join(" and ") }
    }

    pub fn reads_title(&self) -> bool {
        self.criteria.iter().chain(&self.any_of).chain(&self.parent_any_of).any(Criterion::reads_title)
    }
}

/// The verdict of the whole rule set about one window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Applied {
    pub exclude: bool,
    /// Which layer the rules asked for, or `None` when none of them asked - a **value**
    /// and not a flag, so it merges first-writer-wins like every other value here rather
    /// than or-ing like the two flags beside it.
    pub floating: Option<bool>,
    pub inhibit_binds: bool,
    pub sticky: bool,
    pub hold_focus: bool,
    /// The name [`Properties::workspace`] gave, unresolved: this module knows nothing
    /// about which workspaces exist, and answering that is the layout's.
    pub workspace: Option<String>,
    /// [`Properties::slot`], as the first rule that wrote one gave it.
    pub slot: Option<usize>,
    pub width: Option<DefaultWidth>,
    /// The name [`Properties::column`] gave, unresolved, for the same reason: this
    /// module knows neither which columns config declared nor which are standing.
    pub column: Option<String>,
    /// The name [`Properties::output`] gave, unresolved: this module knows no monitor,
    /// and answering that is the layout's.
    pub output: Option<String>,
    pub float_size: Option<(i32, i32)>,
    pub float_pos: Option<(i32, i32)>,
    pub corners: Option<CornerShape>,
    pub float_anchor: Option<Anchor>,
    /// [`Properties::active_opacity`] / [`Properties::inactive_opacity`], first writer per key.
    pub active_opacity: Option<u8>,
    pub inactive_opacity: Option<u8>,
    /// [`Properties::fullscreen`], or-ed over every rule that caught the window.
    pub fullscreen: bool,
    /// The criteria of every rule that caught the window, in file order.
    pub matched: Vec<String>,
    /// The predicate properties the rules that read a **title** set, kept apart from the
    /// five above: a title churns, so [`crate::model::predicate::Intake::latch`] takes
    /// what they said in the window's first seconds and holds it until the window closes.
    pub titled: Latch,
}

/// **A title rule's predicate properties**, taken in a window's first seconds and held for
/// its life: a verdict that followed the title would throw a browser out of the strip and
/// back on every tab switch, and one taken at birth and kept cannot.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Latch {
    pub exclude: bool,
    pub floating: Option<bool>,
    pub inhibit_binds: bool,
    pub sticky: bool,
    pub hold_focus: bool,
}

impl Latch {
    fn of(p: &Properties) -> Latch {
        Latch { exclude: p.exclude, floating: p.floating, inhibit_binds: p.inhibit_binds, sticky: p.sticky, hold_focus: p.hold_focus }
    }

    /// Or the flags, first writer wins the layer - [`evaluate`]'s merge.
    pub fn merge(&mut self, o: Latch) {
        self.exclude |= o.exclude;
        self.floating = self.floating.or(o.floating);
        self.inhibit_binds |= o.inhibit_binds;
        self.sticky |= o.sticky;
        self.hold_focus |= o.hold_focus;
    }

    pub fn is_empty(&self) -> bool {
        *self == Latch::default()
    }
}

impl Applied {
    /// `l` joins what is already here; the layer already here, if one was named, comes first.
    pub fn fold(&mut self, l: Latch) {
        let mut live = Latch { exclude: self.exclude, floating: self.floating, inhibit_binds: self.inhibit_binds, sticky: self.sticky, hold_focus: self.hold_focus };
        live.merge(l);
        (self.exclude, self.floating, self.inhibit_binds, self.sticky, self.hold_focus) = (live.exclude, live.floating, live.inhibit_binds, live.sticky, live.hold_focus);
    }
}

impl Applied {
    /// The two halves of [`crate::model::intents::Diagnostic::RuleApplied`], or `None`
    /// when no rule spoke at all.
    ///
    /// "Applied nothing" is a real and common answer, not a bug: a rule whose only
    /// properties belong to a later ticket still caught the window, and a person
    /// debugging a rule needs to see that it fired.
    pub fn diagnostic(&self) -> Option<(String, String)> {
        if self.matched.is_empty() {
            return None;
        }
        // The **keys**, not the values: the criteria beside them already name the rule,
        // and the file says what each key was set to. What a person cannot see anywhere
        // else is *which* of the rule's properties this version acted on.
        let mut applied = Vec::new();
        if self.exclude {
            applied.push("exclude");
        }
        if self.floating.is_some() {
            applied.push("floating");
        }
        if self.inhibit_binds {
            applied.push("inhibit-binds");
        }
        if self.sticky {
            applied.push("sticky");
        }
        if self.hold_focus {
            applied.push("hold-focus");
        }
        if self.workspace.is_some() {
            applied.push("open-on-workspace");
        }
        if self.slot.is_some() {
            applied.push("open-on-workspace-slot");
        }
        if self.width.is_some() {
            applied.push("default-width");
        }
        if self.column.is_some() {
            applied.push("open-in-column");
        }
        if self.output.is_some() {
            applied.push("open-on-output");
        }
        if self.float_size.is_some() {
            applied.push("floating-size");
        }
        if self.float_pos.is_some() {
            applied.push("floating-position");
        }
        if self.corners.is_some() {
            applied.push("corners");
        }
        if self.active_opacity.is_some() {
            applied.push("active-opacity");
        }
        if self.inactive_opacity.is_some() {
            applied.push("inactive-opacity");
        }
        if self.fullscreen {
            applied.push("open-fullscreen");
        }
        if applied.is_empty() {
            applied.push("nothing");
        }
        Some((self.matched.join("; "), applied.join(", ")))
    }
}

/// **The pure function the whole ticket is tested through**: identity plus a rule set
/// in, a verdict and a property set out.
///
/// Every matching rule contributes. A property no rule named is not a `false` anybody
/// authored, which is why `exclude` is or-ed rather than overwritten: the way to write
/// "several unrelated programs, one instruction" is several rules, and none of them may
/// undo another (CONTEXT.md, *Rule group*).
///
/// **A value is taken from the first rule that wrote one**, in file order, and a later
/// rule cannot take it back. That is the same sentence said about a value instead of a
/// flag: or-ing `exclude` means no rule may undo another, and first-wins means no rule
/// may overwrite another either. Two rules disagreeing about where a window is born is
/// a thing the *file* says, and the file is read top to bottom.
pub fn evaluate(id: &Identity, rules: &[Rule]) -> Applied {
    let mut out = Applied::default();
    for rule in rules.iter().filter(|r| r.matches(id)) {
        // A title rule's predicates wait to be latched (`Intake::latch`).
        if rule.reads_title() {
            let mut said = Latch::of(&rule.properties);
            // An earlier live rule already named the layer: first writer wins across both kinds.
            said.floating = said.floating.filter(|_| out.floating.is_none());
            out.titled.merge(said);
        } else {
            out.fold(Latch::of(&rule.properties));
        }
        if out.workspace.is_none() {
            out.workspace.clone_from(&rule.properties.workspace);
        }
        out.slot = out.slot.or(rule.properties.slot);
        out.width = out.width.or(rule.properties.width);
        if out.column.is_none() {
            out.column.clone_from(&rule.properties.column);
        }
        if out.output.is_none() {
            out.output.clone_from(&rule.properties.output);
        }
        // A half-typed size in the rule editor is `(w, 0)` while it is live: no size yet.
        out.float_size = out.float_size.or(rule.properties.float_size.filter(|&(w, h)| w > 0 && h > 0));
        out.float_pos = out.float_pos.or(rule.properties.float_pos);
        out.corners = out.corners.or(rule.properties.corners);
        out.float_anchor = out.float_anchor.or(rule.properties.float_anchor);
        out.active_opacity = out.active_opacity.or(rule.properties.active_opacity);
        out.inactive_opacity = out.inactive_opacity.or(rule.properties.inactive_opacity);
        out.fullscreen |= rule.properties.fullscreen;
        out.matched.push(rule.describe());
    }
    out
}

/// **The rule tree as the flat list the engine reads.** Each exception becomes a rule with
/// the parent's criteria plus its own (both any-of lists required), standing just before
/// its parent, in written order; the parent follows with no exceptions. `evaluate` never
/// sees a tree, so inheritance, or-ed flags and first-writer-wins fall out of it.
pub fn flatten(tree: &[Rule]) -> Vec<Rule> {
    let mut flat = Vec::new();
    for (i, parent) in tree.iter().enumerate() {
        for (j, e) in parent.exceptions.iter().enumerate() {
            flat.push(Rule {
                criteria: parent.criteria.iter().chain(&e.criteria).cloned().collect(),
                parent_any_of: parent.any_of.clone(),
                origin: Some(Origin { rule: i, exception: Some(j) }),
                name: None,
                exceptions: Vec::new(),
                ..e.clone()
            });
        }
        flat.push(Rule { exceptions: Vec::new(), origin: Some(Origin { rule: i, exception: None }), ..parent.clone() });
    }
    flat
}

/// **What the rule tree says about one window**: [`evaluate`] over [`flatten`], the way the
/// engine reads a config's rules.
pub fn verdict(tree: &[Rule], id: &Identity) -> Applied {
    evaluate(id, &flatten(tree))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(class: &str, exe: &str, title: &str) -> Identity {
        Identity {
            class: Some(class.to_string()),
            exe: Some(exe.to_string()),
            title: Some(title.to_string()),
        }
    }

    #[test]
    fn a_criterion_key_this_version_has_no_word_for_is_refused_here() {
        // Not stepped over: the caller's whole rule dies. Regex and a NOT section are
        // additive slots, and today that is exactly what "unknown key" means.
        assert!(criterion("class-matches", "^Not.*").is_none());
        assert!(criterion("not", "anything").is_none());
        assert!(criterion("app-id-equals", "firefox").is_none());
        assert!(criterion("class", "Notepad").is_none());
        assert!(criterion("class-equals", "Notepad").is_some());
    }

    #[test]
    fn criteria_in_one_rule_join_by_and() {
        let rule = Rule {
            criteria: vec![
                criterion("class-equals", "Chrome_WidgetWin_1").unwrap(),
                criterion("exe-ends-with", "chrome.exe").unwrap(),
            ],
            properties: Properties::default(),
            ..Rule::default()
        };
        assert!(rule.matches(&id(
            "Chrome_WidgetWin_1",
            r"C:\Program Files\chrome.exe",
            "tab"
        )));
        // One half true is not a match: there is no *or* inside a rule.
        assert!(!rule.matches(&id("Chrome_WidgetWin_1", r"C:\other.exe", "tab")));
    }

    #[test]
    fn an_unreadable_field_matches_nothing_negations_included() {
        let blind = Identity::default();
        assert!(!criterion("class-equals", "Notepad")
            .unwrap()
            .matches(&blind));
        assert!(!criterion("class-not-equals", "Notepad")
            .unwrap()
            .matches(&blind));
    }

    // ---------------------------------------------- one dialect, on screen and in the log

    #[test]
    fn a_criterion_is_one_pure_function_to_a_phrase() {
        // The field and the operator as words, all eight of them - `spec.md` §6's own
        // example, plus its negation and the other two fields.
        assert_eq!(
            criterion("title-contains", "Gmail").unwrap().phrase(),
            r#"title contains "Gmail""#
        );
        assert_eq!(
            criterion("title-not-contains", "Gmail").unwrap().phrase(),
            r#"title does not contain "Gmail""#
        );
        assert_eq!(
            criterion("class-equals", "Notepad").unwrap().phrase(),
            r#"class equals "Notepad""#
        );
        assert_eq!(
            criterion("class-not-equals", "Notepad").unwrap().phrase(),
            r#"class does not equal "Notepad""#
        );
        assert_eq!(
            criterion("exe-starts-with", "chrome").unwrap().phrase(),
            r#"executable starts with "chrome""#
        );
        assert_eq!(
            criterion("exe-not-starts-with", "chrome").unwrap().phrase(),
            r#"executable does not start with "chrome""#
        );
        assert_eq!(
            criterion("title-ends-with", "YouTube").unwrap().phrase(),
            r#"title ends with "YouTube""#
        );
        assert_eq!(
            criterion("title-not-ends-with", "YouTube").unwrap().phrase(),
            r#"title does not end with "YouTube""#
        );
    }

    #[test]
    fn the_needle_keeps_its_written_case_and_is_quoted_never_the_matching_form() {
        // The matching form is lower-cased once, here, so a rescan never repeats the
        // work - but that form is a private implementation detail and must never reach
        // a phrase: `matches` still answers case-insensitively for the same criterion.
        let c = criterion("title-contains", "GmAil").unwrap();
        assert_eq!(c.phrase(), r#"title contains "GmAil""#);
        assert!(c.matches(&id("Chrome", "chrome.exe", "Inbox - gmail")));
    }

    #[test]
    fn an_executable_criterion_phrases_its_file_name_and_the_matcher_keeps_the_path() {
        // The rail's own shortening (`spec.md` §6): a pointer may be shorter than its
        // referent, and the full path still decides what the criterion matches.
        let c = criterion("exe-equals", r"C:\Program Files\Google\Chrome\chrome.exe").unwrap();
        assert_eq!(c.phrase(), r#"executable equals "chrome.exe""#);
        assert!(c.matches(&id(
            "Chrome_WidgetWin_1",
            r"C:\Program Files\Google\Chrome\chrome.exe",
            "tab"
        )));
        assert!(!c.matches(&id("Chrome_WidgetWin_1", r"C:\other\chrome.exe", "tab")));
        // A bare file name with no path is its own file name - shortening is idempotent.
        assert_eq!(
            criterion("exe-ends-with", "chrome.exe").unwrap().phrase(),
            r#"executable ends with "chrome.exe""#
        );
    }

    // ----------------------------------------------------- the condition list's own door

    #[test]
    fn a_criterion_built_directly_round_trips_through_phrase_and_matches() {
        // The configurator's own door (`spec.md` §6, ticket `28`): no string in, four
        // typed values in, and the result reads back exactly as `criterion` would have
        // parsed the equivalent key.
        let built = Criterion::new(Field::Title, Op::Contains, true, "GmAil");
        let parsed = criterion("title-not-contains", "GmAil").unwrap();
        assert_eq!(built, parsed);
        assert_eq!(built.phrase(), r#"title does not contain "GmAil""#);
        assert!(!built.matches(&id("Chrome", "chrome.exe", "Inbox - gmail")));
    }

    #[test]
    fn a_criterion_answers_its_own_field_op_negation_and_raw_needle() {
        let c = Criterion::new(Field::Exe, Op::EndsWith, false, "Chrome.EXE");
        assert_eq!(c.field(), Field::Exe);
        assert_eq!(c.op(), Op::EndsWith);
        assert!(!c.negated());
        assert_eq!(c.raw(), "Chrome.EXE");
    }

    #[test]
    fn a_rule_with_no_criteria_reads_any_window_and_criteria_join_by_and() {
        let any = Rule::default();
        assert_eq!(any.describe(), "any window");
        let two = Rule {
            criteria: vec![
                criterion("class-equals", "Chrome_WidgetWin_1").unwrap(),
                criterion("title-contains", "Gmail").unwrap(),
            ],
            properties: Properties::default(),
            ..Rule::default()
        };
        assert_eq!(
            two.describe(),
            r#"class equals "Chrome_WidgetWin_1" and title contains "Gmail""#
        );
    }

    // --------------------------------------------------- the monitor and the rectangle

    #[test]
    fn the_monitor_and_the_rectangle_are_merged_first_writer_wins_like_every_other_seed() {
        // Word for word the workspace/width/column test above: a value is taken from
        // the first rule that wrote one, and a later rule cannot take it back.
        let set = vec![
            Rule {
                criteria: vec![criterion("class-starts-with", "Chrome").unwrap()],
                properties: Properties {
                    output: Some(r"\\.\DISPLAY1".to_string()),
                    float_size: Some((1200, 800)),
                    ..Properties::default()
                },
                ..Rule::default()
            },
            Rule {
                criteria: vec![criterion("exe-ends-with", "chrome.exe").unwrap()],
                properties: Properties {
                    output: Some(r"\\.\DISPLAY2".to_string()),
                    float_size: Some((640, 480)),
                    float_pos: Some((100, 80)),
                    ..Properties::default()
                },
                ..Rule::default()
            },
        ];
        let out = evaluate(&id("Chrome_WidgetWin_1", r"C:\chrome.exe", "tab"), &set);
        assert_eq!(
            out.output.as_deref(),
            Some(r"\\.\DISPLAY1"),
            "the first writer wins"
        );
        assert_eq!(
            out.float_size,
            Some((1200, 800)),
            "the first writer wins here too"
        );
        assert_eq!(
            out.float_pos,
            Some((100, 80)),
            "a property the first rule left alone is still the second rule's to set"
        );
        assert_eq!(
            out.diagnostic().map(|(_, applied)| applied),
            Some("open-on-output, floating-size, floating-position".to_string())
        );
    }
}
