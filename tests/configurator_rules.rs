//! **The Rules tab**: the rail's one row per rule, the panel's bands in the order the
//! sibling's own editor reads them, the lock on the Title condition, and the crosshair -
//! what it writes - the pick card's Create and the conditions a pick appends to a rule.
//!
//! Everything the ticket asks for is a **pure function over a `Config`**, and every one of
//! them is called straight from a test here - the way `configurator_live.rs` calls
//! `edit`, and the handoff calls its format and parse functions. That is not a second
//! seam: the widgets, the hit testing and the painting are below the one seam there is
//! and are not tested, and the crosshair's own read of the desktop is one Win32 call that
//! this file never names.
//!
//! The one seam test at the end is here to keep the words "writes a rule" honest: a rule
//! the crosshair wrote is a rule the model obeys on the next observation, with no restart
//! and no file anywhere.
//!
//! Nothing below reads a private field, sleeps, or touches Win32.

use std::collections::BTreeMap;

use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::config::{Config, DefaultWidth};
use niriwin::model::events::{DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::{PlacementIntent, Target};
use niriwin::model::layout::Layout;
use niriwin::model::rules::{Criterion, Field, Op, Properties, Rule};
use niriwin::model::width::WidthPreset;
use niriwin::model::rule_editor::{
    caught_rule, pick_catches, pick_conditions, rule_panels, rules_toml, rule_consequence,
    PickChoice, RuleEffect, RuleUndo, ALWAYS, AT_BIRTH,
};
use niriwin::model::configurator::{Intent, Session};
use niriwin::model::settings::{edit, Value};

const MON: MonitorId = MonitorId(1);
const BOUNDS: Rect = Rect::new(0.0, 0.0, 1208.0, 940.0);
const WORK: Rect = Rect::new(0.0, 0.0, 1208.0, 900.0);
const NOTEPAD: &str = r"C:\Windows\System32\notepad.exe";

fn identity(class: &str, exe: &str, title: &str) -> Identity {
    Identity {
        class: Some(class.to_string()),
        exe: Some(exe.to_string()),
        title: Some(title.to_string()),
    }
}

/// One row of the panel, as the user leaves it: the rule the list points at, and the text
/// typed into the row.
fn row(cfg: &mut Config, index: usize, id: &str, text: &str) -> bool {
    edit(
        cfg,
        id,
        &Value::Ruled {
            index,
            inner: Box::new(Value::Text(text.to_string())),
        },
    )
}

fn tick(cfg: &mut Config, index: usize, id: &str, on: bool) -> bool {
    edit(
        cfg,
        id,
        &Value::Ruled {
            index,
            inner: Box::new(Value::Flag(on)),
        },
    )
}

/// A segmented control's own click - `rule.default-width`, the one row of the rebuilt
/// panel whose value is a word rather than typed text (`spec.md` §6, ticket `28`: "the
/// same segmented control as `window.default-width`").
fn chosen(cfg: &mut Config, index: usize, id: &'static str, word: &'static str) -> bool {
    edit(
        cfg,
        id,
        &Value::Ruled {
            index,
            inner: Box::new(Value::Chosen(word)),
        },
    )
}

/// **The whole condition list, replacing whatever it held** (`spec.md` §6, ticket `28`):
/// the panel's own condition row is four elements - field, operator, "not", needle -
/// already typed, and this is the one door that commits all of them at once, exactly as
/// `click_sub`'s own `spell_conditions` does from the live rows.
fn conditions(cfg: &mut Config, index: usize, rows: &[(Field, Op, bool, &str)]) -> bool {
    edit(
        cfg,
        "rule.conditions",
        &Value::Ruled {
            index,
            inner: Box::new(Value::Conditions(
                rows.iter().map(|(f, o, n, t)| (*f, *o, *n, t.to_string())).collect(),
            )),
        },
    )
}

/// A rule appended whose only condition is `executable equals` this path - the rule the
/// tests below need something to act on; blank writes nothing.
fn exe_rule(cfg: &mut Config, exe: &str) -> bool {
    !exe.trim().is_empty()
        && edit(cfg, "rule.new", &Value::Pressed)
        && conditions(cfg, cfg.rules.len() - 1, &[(Field::Exe, Op::Equals, false, exe)])
}

/// Each rail row as `"<title>\t<action>\n<detail>"` - the rule's [`rule_panels`] entry,
/// read the way the rail draws it.
fn lines(cfg: &Config) -> Vec<String> {
    rule_panels(cfg)
        .into_iter()
        .map(|p| format!("{}\t{}\n{}", p.title, p.action.unwrap_or(""), p.detail))
        .collect()
}

// --------------------------------------------------------------------------------
// The rail: one row per rule (`niriwin-rules/spec.md` R-02)
// --------------------------------------------------------------------------------

#[test]
fn the_rail_is_one_row_per_rule_in_file_order() {
    // `look/27`'s grouping went with the cards that justified it: a row now carries the
    // rule's own name on its first line, so a `[name]` heading would be the same string
    // said twice - and an unselectable row would be a row nothing can move or choose.
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        name = "no strip"
        exclude = true
        match = { exe-ends-with = "game.exe" }

        [[window-rule]]
        exclude = true
        match = { class-equals = "Alone" }
        "#,
    );
    assert_eq!(
        lines(&cfg),
        vec![
            // The name, the action word after a tab, and what the rule does - the
            // consequence line, whatever the rule's criteria name.
            "no strip\tExclude\ndon't manage".to_string(),
            // No name of its own, so the rail says what it catches.
            "class equals \"Alone\"\tExclude\ndon't manage".to_string(),
        ],
    );
}

#[test]
fn every_rail_row_names_the_one_rule_it_is_about() {
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        name = "browsers"
        floating = true
        match = { exe-ends-with = "chrome.exe" }

        [[window-rule]]
        name = "browsers"
        floating = true
        match = { exe-ends-with = "firefox.exe" }
        "#,
    );
    let at: Vec<Option<String>> = rule_panels(&cfg).into_iter().map(|p| p.exe).collect();
    assert_eq!(
        at,
        vec![Some("chrome.exe".to_string()), Some("firefox.exe".to_string())],
        "no row stands for nothing, and none twice"
    );
    assert_eq!(at.len(), cfg.rules.len());
}

#[test]
fn the_action_word_on_a_rail_row_is_the_one_the_action_drop_down_shows() {
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        match = { class-equals = "Plain" }

        [[window-rule]]
        floating = true
        match = { class-equals = "Pip" }

        [[window-rule]]
        exclude = true
        match = { class-equals = "Game" }

        [[window-rule]]
        floating = false
        match = { class-equals = "Dialog" }
        "#,
    );
    let words: Vec<String> = lines(&cfg)
        .iter()
        .map(|l| l.split('\t').nth(1).unwrap_or("").split('\n').next().unwrap_or("").to_string())
        .collect();
    assert_eq!(
        words,
        vec!["", "Float", "Exclude", "Tile"],
        "the column is for rules that say something about the layer; the first says nothing"
    );
}

#[test]
fn a_rule_set_nobody_wrote_lists_nothing() {
    assert!(rule_panels(&Config::default()).is_empty());
}

// --------------------------------------------------------------------------------
// The rail's second line: the panel's own property order, in words (spec.md §6)
// --------------------------------------------------------------------------------

#[test]
fn a_rule_with_no_properties_applies_nothing() {
    assert_eq!(rule_consequence(&Properties::default()), "applies nothing");
}

#[test]
fn the_consequence_line_follows_the_panels_own_card_order() {
    // AT_BIRTH (workspace, width, column) then ALWAYS (don't manage, floating, keyboard
    // to the window) - one cut of the schema, read in both places, and a second
    // ordering is not invented.
    let p = Properties {
        exclude: true,
        floating: Some(true),
        inhibit_binds: true,
        workspace: Some("web".to_string()),
        width: Some(DefaultWidth::Preset(WidthPreset::OneThird)),
        column: Some("work".to_string()),
        ..Properties::default()
    };
    assert_eq!(
        rule_consequence(&p),
        "workspace web, width 1/3, column work, don't manage, floating, keyboard to the window"
    );
    // Each property is named only when the rule actually sets it.
    let half = Properties { floating: Some(true), ..Properties::default() };
    assert_eq!(rule_consequence(&half), "floating");
    // The other end of the same axis is its own consequence, in the person's own words:
    // a rule that pulls a window into the strip does something, and "floating" is not it.
    let tiled = Properties { floating: Some(false), ..Properties::default() };
    assert_eq!(rule_consequence(&tiled), "in a column");
}

// --------------------------------------------------------------------------------
// The panel, cut by authority
// --------------------------------------------------------------------------------

#[test]
fn the_panel_is_cut_by_authority_and_the_cut_is_the_schemas() {
    // The two halves are the two kinds of property and nothing else: what the model
    // authors, read once at birth, against what reality authors, re-evaluated forever.
    // Every property the schema holds is in exactly one half - that is what makes the
    // split exact rather than tidy.
    assert_eq!(AT_BIRTH.len() + ALWAYS.len(), 8);
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");

    for id in AT_BIRTH {
        assert!(
            id.starts_with("rule."),
            "{id} is not a row of the rules panel"
        );
    }
    assert!(row(&mut cfg, 0, "rule.open-on-workspace", "web"));
    assert!(chosen(&mut cfg, 0, "rule.default-width", "1/2"));
    assert!(row(&mut cfg, 0, "rule.open-in-column", "work"));
    let p = &cfg.rules[0].properties;
    assert_eq!(p.workspace.as_deref(), Some("web"));
    assert_eq!(p.width, Some(DefaultWidth::Preset(WidthPreset::Half)));
    assert_eq!(p.column.as_deref(), Some("work"));
    assert!(
        p.predicates().is_empty(),
        "the birth half wrote nothing into the always half"
    );

    for id in ALWAYS {
        assert!(tick(&mut cfg, 0, id, true), "{id} refused a tick");
    }
    let p = &cfg.rules[0].properties;
    assert_eq!(p.predicates(), vec!["exclude", "floating", "inhibit-binds", "sticky", "hold-focus"]);
    assert_eq!(
        (p.workspace.as_deref(), p.column.as_deref()),
        (Some("web"), Some("work")),
        "the always half wrote nothing into the birth half"
    );
    for id in ALWAYS {
        assert!(tick(&mut cfg, 0, id, false));
    }
    assert!(cfg.rules[0].properties.predicates().is_empty());
}

#[test]
fn a_row_about_a_rule_that_is_not_there_changes_nothing() {
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    let before = cfg.rules.clone();
    assert!(!row(&mut cfg, 7, "rule.open-on-workspace", "web"));
    assert!(!tick(&mut cfg, 7, "rule.exclude", true));
    // And a row whose value is not the shape it edits.
    assert!(!edit(&mut cfg, "rule.exclude", &Value::Text("yes".into())));
    assert_eq!(cfg.rules, before);
}

#[test]
fn default_width_takes_a_word_and_takes_it_back() {
    // `rule.default-width` is a drop-down now (`niriwin-rules/spec.md` R-09), and that is
    // what finally gives a rule's width a way back to unset: `(none)` reaches the seam as
    // empty text, exactly as clearing a workspace or a column does. A word the width
    // grammar has never heard of is still refused rather than guessed at.
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    assert!(!chosen(&mut cfg, 0, "rule.default-width", "wide"));
    assert_eq!(cfg.rules[0].properties.width, None);
    assert!(chosen(&mut cfg, 0, "rule.default-width", "2/3"));
    assert_eq!(cfg.rules[0].properties.width, Some(DefaultWidth::Preset(WidthPreset::TwoThirds)));
    assert!(row(&mut cfg, 0, "rule.default-width", "1/2"), "the drop-down's own door");
    assert_eq!(cfg.rules[0].properties.width, Some(DefaultWidth::Preset(WidthPreset::Half)));
    assert!(row(&mut cfg, 0, "rule.default-width", ""), "(none) clears it");
    assert_eq!(cfg.rules[0].properties.width, None);
}

#[test]
fn the_group_name_is_written_and_erased_from_its_own_row() {
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    assert!(row(&mut cfg, 0, "rule.name", "  no strip  "));
    assert_eq!(cfg.rules[0].name.as_deref(), Some("no strip"));
    assert!(row(&mut cfg, 0, "rule.name", ""));
    assert_eq!(cfg.rules[0].name, None);
    assert_eq!(
        lines(&cfg),
        vec!["class equals \"Notepad\"\t\napplies nothing".to_string()],
        "a rule with no name of its own is named in the rail by what it catches"
    );
}

// --------------------------------------------------------------------------------
// The condition list (`spec.md` §6, ticket `28`): a list of rows, not three fields
// --------------------------------------------------------------------------------

#[test]
fn the_condition_list_replaces_whatever_it_held_one_call_no_per_field_parsing() {
    let mut cfg = Config::parse("[[window-rule]]\nexclude = true\n");
    assert!(conditions(
        &mut cfg,
        0,
        &[(Field::Class, Op::EndsWith, true, "_1"), (Field::Exe, Op::Equals, false, "chrome.exe")],
    ));
    assert_eq!(
        cfg.rules[0].describe(),
        "class does not end with \"_1\" and executable equals \"chrome.exe\"",
        "the field and the operator read as words - `Criterion::phrase`, not a parser"
    );
}

/// **The editor is no longer poorer than the file** (`spec.md` §6): the old editor kept
/// at most one criterion per field and silently destroyed a sibling on every edit; a
/// list of rows holds as many as the file allows, on the same field included.
#[test]
fn several_criteria_on_one_field_survive_together() {
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    assert!(conditions(
        &mut cfg,
        0,
        &[
            (Field::Class, Op::EndsWith, true, "_1"),
            (Field::Class, Op::StartsWith, false, "Chrome"),
            (Field::Exe, Op::Equals, false, "chrome.exe"),
        ],
    ));
    assert_eq!(cfg.rules[0].criteria.len(), 3, "no sibling on `class` was destroyed");
}

#[test]
fn a_criterion_built_from_the_rows_own_four_elements_matches_the_file() {
    // No string for the row to parse (`spec.md` §6, ticket `28`: "negation cannot be
    // typed at all" is the defect this retires) - a row hands over field, operator,
    // "not" and needle already typed, and `Criterion::new` builds exactly what the
    // equivalent file key would have.
    for (key, field, op, negated) in [
        ("exe-equals", Field::Exe, Op::Equals, false),
        ("class-not-contains", Field::Class, Op::Contains, true),
        ("title-starts-with", Field::Title, Op::StartsWith, false),
        ("exe-not-ends-with", Field::Exe, Op::EndsWith, true),
    ] {
        // A TOML *literal* string, because a Windows path is nothing but invalid escapes
        // in a basic one.
        let file = format!("[[window-rule]]\nmatch = {{ {key} = '{NOTEPAD}' }}\n");
        let read = Config::parse(&file);
        assert_eq!(read.rules.len(), 1, "{key}");
        assert_eq!(Criterion::new(field, op, negated, NOTEPAD), read.rules[0].criteria[0], "{key}");
    }
}

#[test]
fn removing_one_condition_from_the_list_never_touches_its_siblings() {
    let mut cfg = Config::parse(
        "[[window-rule]]\nmatch = { class-equals = \"Notepad\", exe-ends-with = \"x.exe\" }\n",
    );
    assert!(conditions(&mut cfg, 0, &[(Field::Exe, Op::EndsWith, false, "x.exe")]));
    assert_eq!(cfg.rules[0].describe(), "executable ends with \"x.exe\"");
    // A rule with no conditions at all catches every window, which is what "no
    // conditions" means and how "any window" is written (spec.md §6).
    assert!(conditions(&mut cfg, 0, &[]));
    assert_eq!(cfg.rules[0].describe(), "any window");
}

#[test]
fn a_condition_whose_needle_is_still_empty_names_nothing_to_keep() {
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    assert!(conditions(
        &mut cfg,
        0,
        &[(Field::Class, Op::Equals, false, "Notepad"), (Field::Exe, Op::Equals, false, "")],
    ));
    assert_eq!(cfg.rules[0].criteria.len(), 1, "the empty row named nothing to keep");
}

// --------------------------------------------------------------------------------
// A title beside a predicate property (latched per window, never locked)
// --------------------------------------------------------------------------------

#[test]
fn a_title_and_a_predicate_property_sit_in_one_rule_from_either_end() {
    let title = &[(Field::Title, Op::Contains, false, "YouTube")][..];
    let mut cfg = Config::parse("[[window-rule]]
floating = true
");
    assert!(conditions(&mut cfg, 0, title), "a title beside floating");
    let mut cfg = Config::parse("[[window-rule]]
match = { title-contains = \"YouTube\" }
");
    for id in ALWAYS {
        assert!(tick(&mut cfg, 0, id, true), "{id} beside a title");
    }
    assert_eq!(cfg.rules[0].properties.predicates().len(), ALWAYS.len());
    // And the file keeps the pair it is written back as.
    let back = Config::parse(&rules_toml(&cfg));
    assert_eq!(back.rules[0].properties, cfg.rules[0].properties);
}

// --------------------------------------------------------------------------------
// The named column: kept and marked when nobody declared it, escalated at adoption
// --------------------------------------------------------------------------------
//
// **The editor's own half - a name absent from `[[column]]` kept in the drop-down and
// marked `unfamiliar` - is `contain_choice`'s own test**, in `configurator.rs`
// (`spec.md` §6, ticket `28`: `rule.open-in-column` is now a drop-down over the
// declared names, obeying the same containment rule `Control::Records`' own output
// drop-down already does). What is left for this file, whose job is the model rather
// than the widget, is the other half: the same name reaching the layout unresolved.

#[test]
fn an_undeclared_column_reaches_the_layout_which_escalates_it_at_adoption() {
    let mut cfg = Config::parse(
        "[[column]]\nname = \"work\"\n\n[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n",
    );
    assert!(row(&mut cfg, 0, "rule.open-in-column", "typo"));
    assert_eq!(cfg.rules[0].properties.column.as_deref(), Some("typo"));

    let mut bench = Bench::new(cfg);
    let out = bench.observe(1);
    assert!(
        out.iter().any(|i| matches!(
            i,
            PlacementIntent::Diagnostic(d) if format!("{d:?}").contains("open-in-column")
        )),
        "the layout escalates the same name at adoption"
    );
}

// --------------------------------------------------------------------------------
// A rule with one executable condition
// --------------------------------------------------------------------------------

#[test]
fn an_exe_rule_has_one_criterion_executable_equals_and_says_nothing_else() {
    let mut cfg = Config::default();
    assert!(exe_rule(&mut cfg, NOTEPAD));
    assert_eq!(cfg.rules.len(), 1);
    // `describe` humanizes the field and the operator; an executable criterion names
    // its needle by file name alone (`spec.md` §6) - the full path still stands in the
    // matcher itself, asserted below.
    assert_eq!(cfg.rules[0].describe(), "executable equals \"notepad.exe\"");
    assert_eq!(
        cfg.rules[0].properties,
        Default::default(),
        "a rule that says nothing yet: the panel is where it is told what to do"
    );
    assert_eq!(cfg.rules[0].name, None);
    // The full path, not the file name - two programs of one name in two directories are
    // two programs, and `exe-ends-with` is how a rule asks for the short form.
    assert!(cfg.rules[0].matches(&identity("Notepad", NOTEPAD, "untitled")));
    assert!(!cfg.rules[0].matches(&identity("Notepad", r"C:\other\notepad.exe", "untitled")));
    // A second pick is a second rule, in file order, and never a replacement.
    assert!(exe_rule(&mut cfg, r"C:\x\game.exe"));
    assert_eq!(cfg.rules.len(), 2);
    // A window nobody could name the executable of writes no rule at all.
    assert!(!exe_rule(&mut cfg, "   "));
    assert_eq!(cfg.rules.len(), 2);
}

/// **The card's link** (`spec.md` §6, ticket `29`): the rule it points at is the first
/// one in file order that caught the window - order is semantics, and the first rule to
/// write a value is the one whose word stands - and there is no link at all when nothing
/// caught it.
#[test]
fn the_card_links_to_the_first_rule_in_file_order_that_caught_the_window() {
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        match = { class-equals = "Chrome" }

        [[window-rule]]
        match = { exe-ends-with = "notepad.exe" }

        [[window-rule]]
        match = { class-equals = "Notepad" }
        "#,
    );
    assert_eq!(caught_rule(&cfg, &identity("Notepad", NOTEPAD, "untitled")), Some(1));
    assert_eq!(caught_rule(&cfg, &identity("Vim", r"C:\x\vim.exe", "t")), None);
    // A rule with no criteria catches every window, so it is a link like any other.
    let any = Config::parse("[[window-rule]]\nfloating = true\n");
    assert_eq!(caught_rule(&any, &identity("Vim", r"C:\x\vim.exe", "t")), Some(0));
}

// --------------------------------------------------------------------------------
// Copy as TOML: the way out
// --------------------------------------------------------------------------------

/// **The whole rule set, as `[[window-rule]]` blocks** (`spec.md` §6, ticket `29`) - a
/// pure output function, asserted by reading its own output back: a person pastes this
/// over the section in the file, and the file has to mean exactly what the program was
/// holding.
#[test]
fn copy_as_toml_round_trips_the_whole_rule_set_through_the_parser() {
    let mut cfg = Config::parse(
        r#"
        [[window-rule]]
        name = "no strip"
        exclude = true
        floating = true
        inhibit-binds = true
        match = { exe-not-ends-with = "launcher.exe", class-starts-with = "Unreal" }

        [[window-rule]]
        open-on-workspace = "web"
        open-in-column = "work"
        default-width = "1/2"
        match = { title-contains = "Gmail" }

        [[window-rule]]
        floating = true

        [[window-rule]]
        floating = true
        open-on-output = '\\.\DISPLAY2'
        floating-size = "1200x800"
        floating-position = "100,80"
        match = { class-equals = "MediaPlayerPip" }

        [[window-rule]]
        floating = false
        match = { class-equals = "Dialog" }
        "#,
    );
    // A rule the crosshair wrote in this session - the copy carries the file's rules and
    // this one alike, which is what "instead of the section, not in addition to it" needs.
    assert!(exe_rule(&mut cfg, NOTEPAD));
    let text = rules_toml(&cfg);
    let back = Config::parse(&text);
    assert_eq!(back.rules, cfg.rules, "the copy means what the program held:\n{text}");
    assert!(
        back.diagnostics.is_empty(),
        "and the parser has nothing to complain about:\n{text}\n{:?}",
        back.diagnostics
    );
    // A backslash in a path is the writer's problem, not a hand-rolled formatter's: the
    // quoting it chose is whatever keeps the path *itself* intact through the parser.
    assert!(
        back.rules[5].matches(&identity("Notepad", NOTEPAD, "untitled")),
        "the full path survives the trip out and back:\n{text}"
    );
    // The monitor and the rectangle make the same trip, and a device path carries four
    // backslashes through the writer's own quoting without a hand-rolled escape anywhere.
    assert_eq!(back.rules[3].properties.output.as_deref(), Some(r"\\.\DISPLAY2"));
    assert_eq!(back.rules[3].properties.float_size, Some((1200, 800)));
    assert_eq!(back.rules[3].properties.float_pos, Some((100, 80)));
    // Both values of the one key survive the trip: `false` is an instruction, so a writer
    // that dropped it would silently turn a tiling rule into a rule about nothing.
    assert_eq!(back.rules[4].properties.floating, Some(false));
    assert!(text.contains("floating = false"), "{text}");
    assert_eq!(text.matches("[[window-rule]]").count(), 6);
    // A rule with no criteria writes no `match` at all: the file says "any window" by
    // silence, and the third rule above is exactly that.
    assert_eq!(text.matches("match").count(), 5, "{text}");
    // Nothing anywhere marks a rule as absent from the file (`spec.md` §6): the whole
    // set is copied at once, which is what makes the distinction unnecessary.
    assert_eq!(rules_toml(&Config::default()), "");
}

// --------------------------------------------------------------------------------
// The seam: a rule written here is a rule the model obeys
// --------------------------------------------------------------------------------

fn attrs(id: u64) -> WindowAttrs {
    WindowAttrs {
        id: WindowId(id),
        readable: true,
        is_window: true,
        is_shell_window: false,
        style: WS_THICKFRAME | WS_CAPTION,
        ex_style: 0,
        has_owner: false,
        visible: true,
        cloaked: false,
        target_elevated: false,
        self_elevated: false,
        identity: identity("Notepad", NOTEPAD, "untitled"),
    }
}

struct Bench {
    layout: Layout,
    placed: BTreeMap<WindowId, Target>,
    clock: u64,
}

impl Bench {
    fn new(cfg: Config) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            placed: BTreeMap::new(),
            clock: 1_000,
        };
        b.layout.configure(&cfg, &[]);
        b.feed(DomainEvent::Topology {
            monitors: vec![MonitorDesc {
                id: MON,
                bounds: BOUNDS,
                work_area: WORK,
                scale: 1.0,
                primary: true,
                key: None,
            }],
            desktop: BOUNDS,
            at_ms: 0,
        });
        b
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            if let PlacementIntent::Batch(batch) = i {
                for e in batch.entries() {
                    self.placed.insert(e.id, e.target);
                }
            }
        }
        out
    }

    fn configure(&mut self, cfg: &Config) {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::Configured {
            config: Box::new(cfg.clone()),
            at_ms,
        });
    }

    fn observe(&mut self, id: u64) -> Vec<PlacementIntent> {
        self.clock += 1;
        let at_ms = self.clock;
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id),
            frame: Rect::new(0.0, 100.0, 300.0, 300.0),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }
}

#[test]
fn a_rule_the_crosshair_wrote_is_a_rule_the_model_obeys() {
    // "Writes a rule" means the live value, which is the same status `[[workspace]]` and
    // `[[column]]` have: the three list-shaped sections of the schema are arrays of
    // tables, have no path to a single value, and are edited live only.
    let mut cfg = Config::default();
    let mut b = Bench::new(cfg.clone());
    b.observe(1);
    assert!(
        b.placed.contains_key(&WindowId(1)),
        "managed before the crosshair"
    );

    assert!(exe_rule(&mut cfg, NOTEPAD));
    assert!(tick(&mut cfg, 0, "rule.exclude", true));
    b.configure(&cfg);
    let out = b.observe(1);
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Release { id } if *id == WindowId(1))),
        "the window the crosshair was pointed at is released on the next event"
    );
}

#[test]
fn the_action_drop_down_reaches_the_running_model_and_takes_itself_back() {
    // The same seam, driven by the control the panel actually shows now: ACTION writes
    // the two flags, so choosing Exclude has to reach the model exactly as ticking the
    // raw flag did - and choosing Tile has to take it back on the very next event, with
    // no restart and no file anywhere. A control that writes to a `Config` nobody applies
    // is the failure mode this whole tab exists to avoid.
    let mut cfg = Config::default();
    let mut b = Bench::new(cfg.clone());
    b.observe(1);
    assert!(b.placed.contains_key(&WindowId(1)), "managed before any rule");

    assert!(exe_rule(&mut cfg, NOTEPAD));
    assert!(pick(&mut cfg, 0, "rule.action", "Exclude"));
    b.configure(&cfg);
    let out = b.observe(1);
    assert!(
        out.iter()
            .any(|i| matches!(i, PlacementIntent::Release { id } if *id == WindowId(1))),
        "Exclude reached the model: the window is let go"
    );

    assert!(pick(&mut cfg, 0, "rule.action", "Tile"));
    b.configure(&cfg);
    b.observe(1);
    assert!(
        b.placed.contains_key(&WindowId(1)),
        "and Tile took it back, on the next observation"
    );
}

#[test]
fn the_rules_a_file_declares_and_the_rules_a_panel_writes_are_one_list() {
    // A rule read from the file and a rule written here are the same shape, so the list
    // shows both and either can be edited into the other.
    let mut cfg = Config::parse("[[window-rule]]\nname = \"no strip\"\nexclude = true\nmatch = { exe-ends-with = \"game.exe\" }\n");
    assert!(exe_rule(&mut cfg, NOTEPAD));
    assert!(row(&mut cfg, 1, "rule.name", "no strip"));
    assert_eq!(
        lines(&cfg),
        vec![
            "no strip\tExclude\ndon't manage".to_string(),
            "no strip\t\napplies nothing".to_string(),
        ],
        "the rule the panel wrote stands in the rail exactly as the file's own does"
    );
    let both: Vec<&Rule> = cfg.rules.iter().collect();
    assert_eq!(both.len(), 2);
}

// --------------------------------------------------------------------------------
// The bands the sibling's own editor reads top to bottom (`niriwin-rules/spec.md` R-04)
// --------------------------------------------------------------------------------

/// A drop-down cell's own click: a name, chosen from a list, reaching the seam as text -
/// the same door `(none)` uses to clear one.
fn pick(cfg: &mut Config, index: usize, id: &str, word: &str) -> bool {
    row(cfg, index, id, word)
}

#[test]
fn action_is_one_word_over_the_two_flags_and_choosing_one_clears_the_other() {
    // R-06. The three words are mutually exclusive *by construction* here rather than by
    // a person remembering to turn one toggle off after turning another on - and the
    // fourth state, the rule saying nothing about the layer, is `(none)` rather than a
    // fourth word. `Tile` writes `floating = false` and is an instruction like the other
    // two; it used to be the name of the silence, and a word that promised the strip
    // while writing nothing is what this asserts is gone.
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    let p = |c: &Config| (c.rules[0].properties.exclude, c.rules[0].properties.floating);
    assert_eq!(p(&cfg), (false, None), "an unset rule says nothing about the layer");

    assert!(pick(&mut cfg, 0, "rule.action", "Float"));
    assert_eq!(p(&cfg), (false, Some(true)));
    assert!(pick(&mut cfg, 0, "rule.action", "Exclude"));
    assert_eq!(p(&cfg), (true, None), "Exclude took Float back");
    assert!(pick(&mut cfg, 0, "rule.action", "Tile"));
    assert_eq!(p(&cfg), (false, Some(false)), "and Tile took Exclude back");

    // `(none)` arrives as empty text, the same clearing click a workspace answers to.
    assert!(pick(&mut cfg, 0, "rule.action", ""));
    assert_eq!(p(&cfg), (false, None), "the predicate has its own verdict back");

    // A word that is not one of the three is refused rather than guessed at.
    assert!(!pick(&mut cfg, 0, "rule.action", "floaty"));
    assert_eq!(p(&cfg), (false, None));
}

#[test]
fn the_monitor_drop_down_writes_a_device_name_and_none_clears_it() {
    // R-07. A name, never an index - the sibling stores a bare `int` whose one
    // precondition, stable enumeration order across reconnects, Windows does not
    // guarantee (`docs/agents/knowledge/rules-editor-sibling-project.md`).
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Notepad\" }\n");
    assert!(pick(&mut cfg, 0, "rule.open-on-output", r"\\.\DISPLAY2"));
    assert_eq!(cfg.rules[0].properties.output.as_deref(), Some(r"\\.\DISPLAY2"));
    assert!(pick(&mut cfg, 0, "rule.open-on-output", ""));
    assert_eq!(cfg.rules[0].properties.output, None);
}

#[test]
fn the_four_float_numbers_are_two_pairs_and_a_cleared_half_clears_its_pair() {
    // R-08. The file spells a size as `"1200x800"` and a position as `"100,80"` -
    // both-or-neither - so half a rectangle has nothing to serialise to and would only be
    // half a promise on screen.
    let mut cfg = Config::parse("[[window-rule]]\nfloating = true\nmatch = { class-equals = \"Pip\" }\n");
    assert!(row(&mut cfg, 0, "rule.floating-w", "1200"));
    assert!(row(&mut cfg, 0, "rule.floating-h", "800"));
    assert_eq!(cfg.rules[0].properties.float_size, Some((1200, 800)));
    assert!(row(&mut cfg, 0, "rule.floating-x", "100"));
    assert!(row(&mut cfg, 0, "rule.floating-y", "80"));
    assert_eq!(cfg.rules[0].properties.float_pos, Some((100, 80)));

    assert!(row(&mut cfg, 0, "rule.floating-h", ""));
    assert_eq!(cfg.rules[0].properties.float_size, None, "a cleared half clears the pair");
    assert_eq!(cfg.rules[0].properties.float_pos, Some((100, 80)), "the other pair stands");

    // Not a number at all: refused, and nothing is written.
    assert!(!row(&mut cfg, 0, "rule.floating-x", "wide"));
    assert_eq!(cfg.rules[0].properties.float_pos, Some((100, 80)));
}

#[test]
fn the_anchor_is_one_word_that_round_trips_and_an_unknown_word_is_refused() {
    use niriwin::model::rules::Anchor;
    let mut cfg = Config::parse("[[window-rule]]\nfloating = true\nfloating-position = \"16,16\"\nmatch = { class-equals = \"Pip\" }\n");
    assert!(row(&mut cfg, 0, "rule.relative-to", "bottom-right"));
    assert_eq!(cfg.rules[0].properties.float_anchor, Some(Anchor::BottomRight));
    assert_eq!(niriwin::model::rule_editor::rule_panels(&cfg)[0].anchor, "bottom-right");

    let text = rules_toml(&cfg);
    assert!(text.contains("relative-to = \"bottom-right\""), "{text}");
    assert_eq!(Config::parse(&text).rules, cfg.rules);

    assert!(!row(&mut cfg, 0, "rule.relative-to", "middle"));
    assert_eq!(cfg.rules[0].properties.float_anchor, Some(Anchor::BottomRight));
    assert!(row(&mut cfg, 0, "rule.relative-to", ""));
    assert_eq!(cfg.rules[0].properties.float_anchor, None);
}

#[test]
fn the_stack_group_is_the_named_column_under_its_new_caption() {
    // R-09. STACK GROUP is `open-in-column` - the autostacking `niriwin-v1/17` settled by
    // *naming* the target column rather than computing it.
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Steam\" }\n");
    assert!(pick(&mut cfg, 0, "rule.open-in-column", "Steam"));
    assert_eq!(cfg.rules[0].properties.column.as_deref(), Some("Steam"));
}

// --------------------------------------------------------------------------------
// The pick card's conditions (`rules-redesign` R-05, D-02)
// --------------------------------------------------------------------------------

fn ticked(program: bool, full_path: bool, class: bool, title: Option<&str>) -> PickChoice {
    PickChoice { program, full_path, class, title: title.map(str::to_string) }
}

#[test]
fn the_program_by_file_name_is_executable_ends_with_a_backslash_and_the_file() {
    // The backslash keeps `mydopus.exe` out of a rule about `dopus.exe`.
    let id = identity("Chrome_WidgetWin_1", NOTEPAD, "Inbox - Gmail");
    assert_eq!(
        pick_conditions(&id, &ticked(true, false, false, None)),
        vec![(Field::Exe, Op::EndsWith, false, r"\notepad.exe".to_string())]
    );
    let rule = Config::parse(&format!("[[window-rule]]\nmatch = {{ exe-ends-with = '{}' }}\n", r"\dopus.exe")).rules;
    assert!(rule[0].matches(&identity("C", r"C:\Apps\dopus.exe", "t")));
    assert!(!rule[0].matches(&identity("C", r"C:\Apps\mydopus.exe", "t")));
}

#[test]
fn the_program_by_full_path_is_executable_equals_the_path() {
    let id = identity("Notepad", NOTEPAD, "untitled");
    assert_eq!(
        pick_conditions(&id, &ticked(true, true, false, None)),
        vec![(Field::Exe, Op::Equals, false, NOTEPAD.to_string())]
    );
}

#[test]
fn class_and_title_are_written_only_when_ticked_and_the_title_is_the_edited_text() {
    let id = identity("Chrome_WidgetWin_1", NOTEPAD, "Inbox - Gmail");
    assert!(pick_conditions(&id, &ticked(false, false, false, None)).is_empty(), "nothing ticked, nothing written");
    assert_eq!(
        pick_conditions(&id, &ticked(true, false, true, Some("Gmail"))),
        vec![
            (Field::Exe, Op::EndsWith, false, r"\notepad.exe".to_string()),
            (Field::Class, Op::Equals, false, "Chrome_WidgetWin_1".to_string()),
            (Field::Title, Op::Contains, false, "Gmail".to_string()),
        ]
    );
    assert!(
        pick_conditions(&id, &ticked(false, false, false, Some("  "))).is_empty(),
        "a blank title is no row - it would catch every window"
    );
}

#[test]
fn a_field_that_could_not_be_read_contributes_no_row_even_when_ticked() {
    let blind = Identity { class: None, exe: Some(NOTEPAD.to_string()), title: Some(String::new()) };
    assert_eq!(
        pick_conditions(&blind, &ticked(true, true, true, Some(""))),
        vec![(Field::Exe, Op::Equals, false, NOTEPAD.to_string())]
    );
    let nothing = Identity { class: None, exe: None, title: None };
    assert!(pick_conditions(&nothing, &ticked(true, false, true, Some("x"))).iter().all(|r| r.0 == Field::Title));
}

#[test]
fn the_would_catch_count_is_the_rule_sets_own_matching_over_the_open_windows() {
    let open = [
        identity("A", NOTEPAD, "one"),
        identity("B", r"C:\other\notepad.exe", "two"),
        identity("C", r"C:\x\mynotepad.exe", "three"),
    ];
    let rows = pick_conditions(&open[0], &ticked(true, false, false, None));
    assert_eq!(pick_catches(&rows, &open), vec![0, 1], "a program of that name anywhere, not a longer name");
    let rows = pick_conditions(&open[0], &ticked(true, true, true, None));
    assert_eq!(pick_catches(&rows, &open), vec![0]);
}

#[test]
fn a_replaced_condition_list_takes_the_place_of_the_old_one_not_a_share_of_it() {
    // The condition-list edit is the whole list: half an old rule left standing beside new
    // conditions is a rule about nothing, so an append is the old list plus the new rows.
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Old\" }\n");
    let rows = pick_conditions(&identity("New", NOTEPAD, "A title"), &ticked(true, false, true, Some("A title")));
    let owned: Vec<(Field, Op, bool, &str)> =
        rows.iter().map(|(f, o, n, t)| (*f, *o, *n, t.as_str())).collect();
    assert!(conditions(&mut cfg, 0, &owned));
    assert_eq!(cfg.rules[0].criteria.len(), 3, "three, not four");
    assert_eq!(
        cfg.rules[0].describe(),
        "executable ends with \"notepad.exe\" and class equals \"New\" and title contains \"A title\""
    );
    assert_eq!(cfg.rules[0].criteria[0].raw(), r"\notepad.exe");
}

// --------------------------------------------------------------------------------
// Cancel (`niriwin-rules/spec.md` R-12)
// --------------------------------------------------------------------------------

#[test]
fn cancel_puts_the_whole_configuration_back_the_way_it_was_written() {
    // Every edit on this window is live the moment it is made, so a Cancel that only
    // closed the window would leave all of them standing in the running program with
    // nothing on screen still saying so. It crosses the seam as one ordinary edit.
    let saved = Config::parse("[[window-rule]]\nname = \"keep\"\nmatch = { class-equals = \"Notepad\" }\n");
    let mut live = saved.clone();
    assert!(row(&mut live, 0, "rule.name", "changed"));
    assert!(tick(&mut live, 0, "rule.floating", true));
    assert_ne!(live, saved);

    assert!(edit(&mut live, "strip.cancel", &Value::Whole(Box::new(saved.clone()))));
    assert_eq!(live, saved, "the configuration as it stood at the last write");

    // The id answers to nothing else: it is not a config key and never reaches the file.
    assert!(!edit(&mut live, "strip.cancel", &Value::Text("saved".into())));
}

// ------------------------------------------------ the open windows a rule catches (rules-redesign/02)

fn open() -> Vec<Identity> {
    vec![
        identity("Chrome_WidgetWin_1", r"C:\Program Files\Google\Chrome\chrome.exe", "Inbox - Gmail"),
        identity("CASCADIA_HOSTING_WINDOW_CLASS", r"C:\Apps\wt.exe", "PowerShell"),
        Identity { class: None, exe: None, title: Some("mystery".into()) },
    ]
}

fn caught_by(match_line: &str) -> Vec<usize> {
    let cfg = Config::parse(&format!("[[window-rule]]\nmatch = {{ {match_line} }}\n"));
    niriwin::model::rule_editor::catches(&cfg.rules[0], &open())
}

#[test]
fn a_rule_catches_the_open_windows_its_conditions_match() {
    assert_eq!(caught_by(r#"exe-ends-with = "CHROME.exe""#), vec![0]);
    assert_eq!(caught_by(r#"class-equals = "cascadia_hosting_window_class""#), vec![1]);
    // a negation is false on an unread field: window 2 has no class and is not "caught"
    assert_eq!(caught_by(r#"title-not-contains = "gmail""#), vec![1, 2]);
    assert_eq!(caught_by(r#"class-not-equals = "Chrome_WidgetWin_1""#), vec![1]);
    assert_eq!(caught_by(r#"exe-ends-with = "wt.exe", title-contains = "nothing""#), Vec::<usize>::new());
}

#[test]
fn a_rule_with_no_conditions_catches_every_open_window() {
    let cfg = Config::parse("[[window-rule]]
floating = true
");
    assert!(cfg.rules[0].criteria.is_empty());
    assert_eq!(niriwin::model::rule_editor::catches(&cfg.rules[0], &open()), vec![0, 1, 2]);
}

#[test]
fn the_session_hands_out_no_windows_and_passes_through_what_the_shell_fills() {
    use niriwin::model::configurator::{Session, Snapshot};
    let cfg = Config::default();
    let session = Session::new(&cfg);
    assert!(session.snapshot(&cfg).windows.is_empty());
    let snap = Snapshot { windows: open(), ..session.snapshot(&cfg) };
    assert_eq!(snap.windows.len(), 3);
}

#[test]
fn sticky_is_a_layer_word_and_any_other_layer_word_takes_it_back() {
    let mut cfg = Config::parse("[[window-rule]]\nmatch = { class-equals = \"Pip\" }\n");
    let p = |c: &Config| {
        let p = &c.rules[0].properties;
        (p.exclude, p.floating, p.sticky, niriwin::model::rule_editor::rule_action(p))
    };
    assert!(pick(&mut cfg, 0, "rule.action", "Sticky"));
    assert_eq!(p(&cfg), (false, Some(true), true, Some("Sticky")), "a sticky window floats");
    assert!(pick(&mut cfg, 0, "rule.action", "Float"));
    assert_eq!(p(&cfg), (false, Some(true), false, Some("Float")));
    assert!(pick(&mut cfg, 0, "rule.action", "Sticky"));
    assert!(pick(&mut cfg, 0, "rule.action", ""));
    assert_eq!(p(&cfg), (false, None, false, None), "Default clears sticky too");
    // A file that says only `sticky = true` reads as Sticky.
    let cfg = Config::parse("[[window-rule]]\nsticky = true\nmatch = { class-equals = \"Pip\" }\n");
    assert_eq!(p(&cfg).3, Some("Sticky"));
}

#[test]
fn copy_as_toml_round_trips_match_any() {
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        exclude = true
        match = { class-equals = "Qt" }
        match-any = [ { exe-ends-with = "a.exe" }, { title-contains = "b" } ]
        [[window-rule]]
        sticky = true
        match-any = [ { exe-ends-with = "c.exe" } ]
        "#,
    );
    let text = rules_toml(&cfg);
    assert_eq!(text.matches("match-any").count(), 1, "one entry goes into match:\n{text}");
    let back = Config::parse(&text);
    assert!(back.diagnostics.is_empty(), "{text}");
    assert_eq!(back.rules, cfg.rules, "{text}");
}

// --------------------------------------------------------------------------------
// Exceptions on the card (`rule-exceptions/04`)
// --------------------------------------------------------------------------------

const TELEGRAM: &str = r#"
    [[window-rule]]
    name = "Telegram"
    open-on-workspace = "chat"
    default-width = "1/2"
    match = { exe-ends-with = "Telegram.exe" }
    [[window-rule.except]]
    match = { title-contains = "Media viewer" }
    floating = true
    [[window-rule.except]]
    match = { title-contains = "Call" }
    exclude = true
    [[window-rule]]
    match = { class-equals = "Other" }
"#;

fn ruled(index: usize, inner: Value) -> Value {
    Value::Ruled { index, inner: Box::new(inner) }
}

#[test]
fn the_rail_is_one_row_per_tree_and_its_subtitle_counts_the_exceptions() {
    let panels = rule_panels(&Config::parse(TELEGRAM));
    assert_eq!(panels.len(), 2, "one row per tree");
    assert!(panels[0].detail.ends_with(" · 2 exceptions"), "{}", panels[0].detail);
    assert_eq!(panels[0].exceptions.len(), 2);
    assert!(!panels[1].detail.contains("exception"), "none when zero: {}", panels[1].detail);
    let one = Config::parse("[[window-rule]]\nmatch = { class-equals = \"A\" }\n[[window-rule.except]]\nmatch = { title-contains = \"x\" }\n");
    assert!(rule_panels(&one)[0].detail.ends_with(" · 1 exception"), "{}", rule_panels(&one)[0].detail);
}

#[test]
fn an_exception_row_carries_its_own_effects_and_the_parents_as_inherited() {
    let panels = rule_panels(&Config::parse(TELEGRAM));
    let viewer = &panels[0].exceptions[0];
    assert_eq!(viewer.conditions.len(), 1);
    let rows: Vec<_> = viewer.effects.iter().map(|e| (e.effect.key(), e.value.as_str(), e.inherited)).collect();
    assert_eq!(rows, [("Layer", "Float", false), ("Workspace", "chat", true), ("Width", "1/2", true)]);
    assert_eq!(viewer.note, "Same as Telegram · pick a value to change it here");
    assert_eq!(viewer.alone, None);
    assert_eq!(viewer.hint, None);
}

#[test]
fn a_dont_manage_exception_says_nothing_else_applies_instead_of_inherited_rows() {
    let call = &rule_panels(&Config::parse(TELEGRAM))[0].exceptions[1];
    assert_eq!(call.effects.len(), 1, "only its own Layer");
    assert!(!call.effects[0].inherited);
    assert_eq!(call.alone.as_deref(), Some("Nothing else from Telegram applies: the window is left alone"));
}

#[test]
fn adding_an_exception_appends_an_empty_one_with_its_hint() {
    let mut cfg = Config::parse(TELEGRAM);
    assert!(edit(&mut cfg, "rule.new", &ruled(1, Value::Pressed)));
    assert_eq!(cfg.rules.len(), 2);
    assert_eq!(cfg.rules[1].exceptions.len(), 1);
    let added = &rule_panels(&cfg)[1].exceptions[0];
    assert_eq!(added.hint, Some("Add a condition, or pick a window to match its title."));
    assert!(!edit(&mut cfg, "rule.new", &ruled(9, Value::Pressed)), "no such rule");
}

#[test]
fn deleting_an_exception_and_undoing_it_restores_it_in_place_and_the_file_round_trips() {
    let mut cfg = Config::parse(TELEGRAM);
    let before = cfg.rules.clone();
    let mut undo = RuleUndo::new();
    let deleted = undo.delete_exception(&mut cfg, 0, 0).expect("it exists");
    assert_eq!(cfg.rules[0].exceptions.len(), 1);
    assert_eq!(undo.at(), Some(0));
    assert!(Config::parse(&rules_toml(&cfg)).rules == cfg.rules, "the shorter file round-trips");
    let mut pump = Config::parse(TELEGRAM);
    assert!(edit(&mut pump, "rule.delete", &deleted));
    assert_eq!(pump.rules, cfg.rules, "the edit door lands the same result");
    let (at, restored) = undo.undo(&mut cfg).expect("stashed");
    assert_eq!(at, 0);
    assert_eq!(cfg.rules, before);
    assert!(edit(&mut pump, "rule.undo", &restored));
    assert_eq!(pump.rules, before);
    let text = rules_toml(&cfg);
    let back = Config::parse(&text);
    assert!(back.diagnostics.is_empty(), "{text}");
    assert_eq!(back.rules, before, "{text}");
    assert_eq!(undo.delete_exception(&mut cfg, 0, 5), None);
}

// --------------------------------------------------------------------------------
// Editing inside an exception (`rule-exceptions/05`)
// --------------------------------------------------------------------------------

/// An edit of exception `exception` of rule `index`: the parent's `Ruled` around the exception's.
fn in_exception(index: usize, exception: usize, inner: Value) -> Value {
    ruled(index, ruled(exception, inner))
}

#[test]
fn setting_an_exceptions_conditions_changes_only_that_exception_and_is_saved_nested() {
    let mut cfg = Config::parse(TELEGRAM);
    let before = cfg.rules.clone();
    let items = vec![(Field::Title, Op::Contains, false, "Story".to_string()), (Field::Title, Op::Contains, true, "  ".to_string())];
    assert!(edit(&mut cfg, "rule.conditions", &in_exception(0, 1, Value::Conditions(items))));
    assert_eq!(cfg.rules[0].exceptions[0], before[0].exceptions[0], "the other exception");
    assert_eq!(cfg.rules[0].criteria, before[0].criteria, "the parent");
    assert_eq!(cfg.rules[0].exceptions[1].criteria.len(), 1, "the blank row is dropped");
    assert_eq!(rule_panels(&cfg)[0].exceptions[1].conditions[0].needle, "Story");
    let text = rules_toml(&cfg);
    assert!(text.contains("[[window-rule.except]]"), "{text}");
    assert_eq!(Config::parse(&text).rules, cfg.rules, "{text}");
    assert!(!edit(&mut cfg, "rule.conditions", &in_exception(0, 7, Value::Conditions(Vec::new()))), "no such exception");
}

#[test]
fn a_value_on_an_inherited_effect_overrides_it_and_clearing_it_returns_the_parents() {
    let mut cfg = Config::parse(TELEGRAM);
    let rows = |cfg: &Config| rule_panels(cfg)[0].exceptions[0].effects.iter().map(|e| (e.effect.key(), e.value.clone(), e.inherited)).collect::<Vec<_>>();
    assert!(edit(&mut cfg, "rule.open-on-workspace", &in_exception(0, 0, Value::Text("media".into()))));
    assert!(rows(&cfg).contains(&("Workspace", "media".to_string(), false)), "an own effect now");
    assert_eq!(cfg.rules[0].properties.workspace.as_deref(), Some("chat"), "the parent keeps its own");
    let text = rules_toml(&cfg);
    assert_eq!(Config::parse(&text).rules, cfg.rules, "{text}");

    assert!(edit(&mut cfg, "rule.open-on-workspace", &in_exception(0, 0, RuleEffect::Workspace.clearing())));
    assert!(rows(&cfg).contains(&("Workspace", "chat".to_string(), true)), "inherited again, with the parent's value");
    assert!(edit(&mut cfg, "rule.hold-focus", &in_exception(0, 0, Value::Flag(true))));
    assert!(edit(&mut cfg, "rule.hold-focus", &in_exception(0, 0, RuleEffect::HoldFocus.clearing())));
    assert_eq!(Config::parse(TELEGRAM).rules[0].exceptions[0], cfg.rules[0].exceptions[0], "both put back");
}

#[test]
fn from_a_window_into_an_exception_adds_the_class_and_the_title() {
    let mut cfg = Config::parse(TELEGRAM);
    let mut session = Session::new(&cfg);
    let window = identity("Chat", r"C:\Apps\Telegram.exe", "Media viewer - 2024 photo");
    session.apply(&mut cfg, &Intent::StartPickIntoException(0, 0));
    session.apply(&mut cfg, &Intent::Picked(Some(window.clone())));
    let conditions: Vec<_> = rule_panels(&cfg)[0].exceptions[0].conditions.iter().map(|c| c.needle.clone()).collect();
    assert_eq!(conditions, ["Media viewer", "Chat", "Media viewer - 2024 photo"], "the class and the whole title, no program");
    let original = Config::parse(TELEGRAM);
    assert_eq!(cfg.rules[0].exceptions[1], original.rules[0].exceptions[1], "the other exception");
    assert_eq!(cfg.rules[0].criteria, original.rules[0].criteria, "the parent's program stays its own");
    assert_eq!(session.snapshot(&cfg).dirty, 1);

    session.apply(&mut cfg, &Intent::StartPickIntoException(0, 0));
    session.apply(&mut cfg, &Intent::Picked(Some(window)));
    assert_eq!(rule_panels(&cfg)[0].exceptions[0].conditions.len(), 3, "what it has adds nothing");
    assert!(session.snapshot(&cfg).pick_note.is_some());
}

#[test]
fn a_held_pick_into_an_exception_adds_the_class_and_the_title_on_release() {
    let mut cfg = Config::parse(TELEGRAM);
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::HoldPickIntoException(0, 0));
    assert_eq!(session.apply(&mut cfg, &Intent::DropPick).act, Some(niriwin::model::configurator::Act::PickHere));
    session.apply(&mut cfg, &Intent::Picked(Some(identity("Chat", r"C:\Apps\Telegram.exe", "Media viewer - 2024 photo"))));
    let conditions: Vec<_> = rule_panels(&cfg)[0].exceptions[0].conditions.iter().map(|c| c.needle.clone()).collect();
    assert_eq!(conditions, ["Media viewer", "Chat", "Media viewer - 2024 photo"]);
}

#[test]
fn a_pick_into_an_exception_does_not_repeat_the_class_its_rule_already_asks_for() {
    let toml = "[[window-rule]]\nmatch = { class-equals = \"Chat\" }\n[[window-rule.except]]\nfloating = true\n";
    let mut cfg = Config::parse(toml);
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::StartPickIntoException(0, 0));
    session.apply(&mut cfg, &Intent::Picked(Some(identity("Chat", r"C:\Apps\Telegram.exe", "Call"))));
    let conditions: Vec<_> = rule_panels(&cfg)[0].exceptions[0].conditions.iter().map(|c| c.needle.clone()).collect();
    assert_eq!(conditions, ["Call"]);
}

#[test]
fn an_untitled_window_picked_into_an_exception_still_gives_its_class() {
    let mut cfg = Config::parse(TELEGRAM);
    let mut session = Session::new(&cfg);
    session.apply(&mut cfg, &Intent::StartPickIntoException(0, 1));
    session.apply(&mut cfg, &Intent::Picked(Some(identity("Popup", r"C:\Apps\Telegram.exe", ""))));
    let conditions: Vec<_> = rule_panels(&cfg)[0].exceptions[1].conditions.iter().map(|c| c.needle.clone()).collect();
    assert_eq!(conditions, ["Call", "Popup"]);
}

// --------------------------------------------------------------------------------
// The "Or" button and the any-of block (`rule-exceptions/06`)
// --------------------------------------------------------------------------------

const TWO_ROWS: &str = r#"
    [[window-rule]]
    floating = true
    match = { class-equals = "Chat", exe-ends-with = "Telegram.exe" }
    [[window-rule.except]]
    match = { title-contains = "Media viewer" }
"#;

fn entry(f: Field, needle: &str) -> (Field, Op, bool, String) {
    (f, Op::EndsWith, false, needle.to_string())
}

fn needles(rows: &[niriwin::model::rule_editor::ConditionRow]) -> Vec<&str> {
    rows.iter().map(|r| r.needle.as_str()).collect()
}

#[test]
fn or_makes_a_block_of_the_last_row_then_entries_join_it_and_the_file_says_match_any() {
    let mut cfg = Config::parse(TWO_ROWS);
    assert!(edit(&mut cfg, "rule.or", &ruled(0, Value::Pressed)));
    let panel = &rule_panels(&cfg)[0];
    assert_eq!((needles(&panel.conditions), needles(&panel.any_of)), (vec!["Chat"], vec!["Telegram.exe"]));
    assert!(!edit(&mut cfg, "rule.or", &ruled(0, Value::Pressed)), "a block exists: the next entry comes with its value");

    let items = vec![entry(Field::Exe, "Telegram.exe"), entry(Field::Exe, "Telegram Desktop.exe")];
    assert!(edit(&mut cfg, "rule.any-of", &ruled(0, Value::Conditions(items))));
    let text = rules_toml(&cfg);
    assert!(text.contains("match-any"), "{text}");
    assert_eq!(Config::parse(&text).rules, cfg.rules, "{text}");
}

#[test]
fn or_works_in_an_exception_too_and_leaves_the_parent_alone() {
    let mut cfg = Config::parse(TWO_ROWS);
    let before = cfg.rules[0].clone();
    assert!(edit(&mut cfg, "rule.or", &ruled(0, ruled(0, Value::Pressed))));
    let items = vec![(Field::Title, Op::Contains, false, "Media viewer".to_string()), (Field::Title, Op::Contains, false, "Медиа".to_string())];
    assert!(edit(&mut cfg, "rule.any-of", &ruled(0, ruled(0, Value::Conditions(items)))));
    assert_eq!(cfg.rules[0].criteria, before.criteria);
    assert_eq!(cfg.rules[0].any_of, before.any_of);
    let x = &rule_panels(&cfg)[0].exceptions[0];
    assert_eq!((x.conditions.len(), needles(&x.any_of)), (0, vec!["Media viewer", "Медиа"]));
    let text = rules_toml(&cfg);
    assert_eq!(Config::parse(&text).rules, cfg.rules, "{text}");
}

#[test]
fn removing_entries_until_one_is_left_makes_it_a_plain_condition_saved_into_match() {
    let mut cfg = Config::parse(TWO_ROWS);
    edit(&mut cfg, "rule.or", &ruled(0, Value::Pressed));
    let items = vec![entry(Field::Exe, "Telegram.exe"), entry(Field::Exe, "Telegram Desktop.exe")];
    edit(&mut cfg, "rule.any-of", &ruled(0, Value::Conditions(items)));

    assert!(edit(&mut cfg, "rule.any-of-remove", &ruled(0, Value::Selected(0))));
    let panel = &rule_panels(&cfg)[0];
    assert_eq!((needles(&panel.conditions), panel.any_of.len()), (vec!["Chat", "Telegram Desktop.exe"], 0));
    let text = rules_toml(&cfg);
    assert!(!text.contains("match-any"), "{text}");
    assert_eq!(Config::parse(&text).rules, cfg.rules, "{text}");
    assert!(!edit(&mut cfg, "rule.any-of-remove", &ruled(0, Value::Selected(0))), "no block to remove from");
}

// --------------------------------------------------------------------------------
// Exceptions in catches, conflicts, moves and caught-by (`rule-exceptions/07`)
// --------------------------------------------------------------------------------

#[test]
fn catches_tags_each_window_with_the_first_exception_that_takes_it() {
    use niriwin::model::rule_editor::catches_tagged;
    let cfg = Config::parse(TELEGRAM);
    let tg = r"C:\Apps\Telegram.exe";
    let open = [
        identity("C", tg, "Media viewer"),
        identity("C", tg, "Call with Ann"),
        identity("C", tg, "Chats"),
        identity("C", r"C:\Apps\other.exe", "Media viewer"),
    ];
    assert_eq!(catches_tagged(&cfg.rules[0], &open), [(0, Some(0)), (1, Some(1)), (2, None)]);
}

#[test]
fn a_rule_and_its_own_exception_raise_no_conflict_but_another_tree_does() {
    use niriwin::model::rule_editor::rule_conflicts;
    let tg = r"C:\Apps\Telegram.exe";
    let open = [identity("C", tg, "Media viewer")];
    assert_eq!(rule_conflicts(&Config::parse(TELEGRAM), 0, &open), []);
    let toml = format!("{TELEGRAM}\n[[window-rule]]\nfloating = false\nmatch = {{ exe-ends-with = \"Telegram.exe\" }}\n");
    let cfg = Config::parse(&toml);
    let found = rule_conflicts(&cfg, 2, &open);
    assert_eq!(found.len(), 1, "the later tree is overridden by the earlier tree's exception: {found:?}");
    assert_eq!(found[0].by, 0);
    assert_eq!(rule_conflicts(&cfg, 0, &open), [], "and the earlier tree has none");
}

#[test]
fn a_move_carries_the_exceptions() {
    let mut cfg = Config::parse(TELEGRAM);
    assert!(edit(&mut cfg, niriwin::model::rule_editor::RULE_MOVE, &ruled(0, Value::Selected(1))));
    let panels = rule_panels(&cfg);
    assert_eq!(panels[1].exceptions.len(), 2);
    assert_eq!(panels[0].exceptions.len(), 0);
    assert_eq!(Config::parse(&rules_toml(&cfg)).rules[1].exceptions.len(), 2);
}

#[test]
fn caught_by_answers_the_parent_for_a_window_an_exception_caught() {
    let cfg = Config::parse(TELEGRAM);
    assert_eq!(caught_rule(&cfg, &identity("C", r"C:\Apps\Telegram.exe", "Media viewer")), Some(0));
}

// The review's fixes (`rule-exceptions/08`)

#[test]
fn an_earlier_rule_made_only_of_match_any_does_not_swallow_every_later_rule() {
    use niriwin::model::rule_editor::{rule_conflicts, ConflictKind};
    let toml = |later: &str| {
        format!(
            "[[window-rule]]\nfloating = true\nmatch-any = [ {{ exe-ends-with = \"a.exe\" }}, {{ exe-ends-with = \"b.exe\" }} ]\n[[window-rule]]\nfloating = false\nmatch = {{ exe-ends-with = \"{later}\" }}\n"
        )
    };
    assert_eq!(rule_conflicts(&Config::parse(&toml("c.exe")), 1, &[]), [], "c.exe is neither alternative");
    let swallowed = rule_conflicts(&Config::parse(&toml("a.exe")), 1, &[]);
    assert!(matches!(swallowed.as_slice(), [c] if c.kind == ConflictKind::NeverApplies), "a.exe is one: {swallowed:?}");
}

#[test]
fn an_exception_is_checked_against_the_earlier_trees_though_its_parent_sets_nothing() {
    use niriwin::model::rule_editor::rule_conflicts;
    let toml = "[[window-rule]]\nfloating = false\nmatch = { exe-ends-with = \"Telegram.exe\" }\n\
                [[window-rule]]\nmatch = { exe-ends-with = \"Telegram.exe\" }\n\
                [[window-rule.except]]\nfloating = true\nmatch = { title-contains = \"Media\" }\n";
    let cfg = Config::parse(toml);
    let open = [identity("C", r"C:\Apps\Telegram.exe", "Media viewer")];
    let found = rule_conflicts(&cfg, 1, &open);
    assert!(!found.is_empty() && found.iter().all(|c| c.by == 0), "{found:?}");
    assert_eq!(rule_conflicts(&cfg, 0, &open), []);
}

#[test]
fn blanking_one_of_two_any_of_entries_leaves_a_plain_condition_not_a_block_of_one() {
    let mut cfg = Config::parse(TWO_ROWS);
    edit(&mut cfg, "rule.or", &ruled(0, Value::Pressed));
    let two = vec![entry(Field::Exe, "Telegram.exe"), entry(Field::Exe, "Telegram Desktop.exe")];
    edit(&mut cfg, "rule.any-of", &ruled(0, Value::Conditions(two)));
    let blanked = vec![entry(Field::Exe, "Telegram.exe"), entry(Field::Exe, "")];
    assert!(edit(&mut cfg, "rule.any-of", &ruled(0, Value::Conditions(blanked))));
    let panel = &rule_panels(&cfg)[0];
    assert_eq!((needles(&panel.conditions), panel.any_of.len()), (vec!["Chat", "Telegram.exe"], 0));
    let text = rules_toml(&cfg);
    assert_eq!(Config::parse(&text).rules, cfg.rules, "{text}");
}

#[test]
fn an_exception_may_add_an_effect_its_parent_does_not_set_but_not_one_it_already_has() {
    use niriwin::model::rule_editor::exception_effects_available;
    let cfg = Config::parse(TELEGRAM);
    let offered = exception_effects_available(&cfg, &[], &cfg.rules[0], &cfg.rules[0].exceptions[0]);
    assert!(offered.contains(&RuleEffect::Keys) && offered.contains(&RuleEffect::Corners), "{offered:?}");
    assert!(!offered.contains(&RuleEffect::Layer), "its own");
    assert!(!offered.contains(&RuleEffect::Workspace), "inherited: it already has a value to pick");
}

/// The Layer's Fullscreen segment writes `open-fullscreen` on a column, and reads back as itself.
#[test]
fn the_fullscreen_layer_writes_open_fullscreen_and_reads_back() {
    use niriwin::model::rule_editor::{rule_action, ACTIONS, LAYERS};
    use niriwin::model::rules::Properties;
    assert!(LAYERS.iter().any(|(label, word)| *label == "Fullscreen" && *word == "Fullscreen"));
    let p = Properties { fullscreen: true, floating: Some(false), ..Properties::default() };
    assert_eq!(rule_action(&p), Some(ACTIONS[4]));
    let cfg = niriwin::model::config::Config::parse("[[window-rule]]\nopen-fullscreen = true\nmatch = { exe-ends-with = \"game.exe\" }\n");
    assert!(cfg.rules[0].properties.fullscreen);
}
