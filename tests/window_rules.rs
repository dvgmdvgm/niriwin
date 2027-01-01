//! Window rules: the pure matcher, and `exclude` at the seam.
//!
//! Two halves, and the spec asks for both. The matcher is a **pure function** - identity
//! plus a rule set in, a verdict and a property set out - and is called straight from a
//! test, exactly as the handoff's format and parse functions are. `exclude` is external
//! behaviour and goes through the seam: domain events in, placement intents out, no
//! private field read, nothing slept on, no Win32 name anywhere.
//!
//! What is *not* here, deliberately: regular expressions and a `NOT` section. They are
//! additive slots, so in this version they are keys the program has no word for - and a
//! rule that uses one is dropped whole, which is asserted below.

use std::collections::BTreeMap;

use niriwin::model::actions::{self, Action};
use niriwin::model::attrs::{Identity, WindowAttrs, WS_CAPTION, WS_THICKFRAME};
use niriwin::model::bar::{BarSnapshot, Pip};
use niriwin::model::config::{Config, DefaultWidth, Output};
use niriwin::model::events::{Chord, DomainEvent, MonitorDesc};
use niriwin::model::geom::Rect;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::input::{WIN, SHIFT, VK_DOWN, VK_T, VK_UP};
use niriwin::model::intents::{Diagnostic, PlacementIntent, Target};
use niriwin::model::layout::{Layout, Seat};
use niriwin::model::predicate::RefusalReason;
use niriwin::model::rules::{criterion, evaluate, Properties, Rule};
use niriwin::model::width::{AssignedWidth, WidthPreset};

const MON: MonitorId = MonitorId(1);
/// The second screen, and the whole reason `open-on-workspace` answers with a monitor
/// as well as an index: named workspaces are dealt out per monitor at startup.
const MON2: MonitorId = MonitorId(2);
const ONE: Rect = Rect::new(0.0, 0.0, 2560.0, 1440.0);
const WORK: Rect = Rect::new(0.0, 0.0, 2560.0, 1400.0);
const BOTH: Rect = Rect::new(0.0, 0.0, 5120.0, 1440.0);

fn identity(class: &str, exe: &str, title: &str) -> Identity {
    Identity {
        class: Some(class.to_string()),
        exe: Some(exe.to_string()),
        title: Some(title.to_string()),
    }
}

/// One rule, from the flat keys a user writes. `None` for a key this version has no word
/// for is the *caller's* problem everywhere: here it panics, because a test that meant to
/// build a rule and silently built a narrower one proves nothing.
fn rule(pairs: &[(&str, &str)], properties: Properties) -> Rule {
    Rule {
        criteria: pairs
            .iter()
            .map(|(k, v)| criterion(k, v).unwrap_or_else(|| panic!("no criterion for {k}")))
            .collect(),
        any_of: Vec::new(), exceptions: Vec::new(), parent_any_of: Vec::new(), origin: None,
        properties,
        // A group name decides nothing about which windows are caught, so every rule
        // built here is nameless: the name's whole job is tested where it is read.
        name: None,
    }
}

fn excluding(pairs: &[(&str, &str)]) -> Rule {
    rule(
        pairs,
        Properties {
            exclude: true,
            ..Properties::default()
        },
    )
}

// ------------------------------------------------------------------- the pure matcher

#[test]
fn all_eight_operators_over_all_three_fields() {
    let id = identity(
        "Chrome_WidgetWin_1",
        r"C:\Program Files\Google\Chrome\chrome.exe",
        "Inbox - Gmail",
    );
    // Four operators, and the same four negated: eight, as flat keys, per field.
    let hits = [
        ("class-equals", "Chrome_WidgetWin_1"),
        ("class-contains", "WidgetWin"),
        ("class-starts-with", "Chrome"),
        ("class-ends-with", "_1"),
        ("class-not-equals", "Notepad"),
        ("class-not-contains", "Notepad"),
        ("class-not-starts-with", "Notepad"),
        ("class-not-ends-with", "Notepad"),
        ("exe-equals", r"C:\Program Files\Google\Chrome\chrome.exe"),
        ("exe-contains", "Google"),
        ("exe-starts-with", r"C:\Program Files"),
        ("exe-ends-with", "chrome.exe"),
        ("exe-not-ends-with", "notepad.exe"),
        ("title-equals", "Inbox - Gmail"),
        ("title-contains", "Gmail"),
        ("title-starts-with", "Inbox"),
        ("title-ends-with", "Gmail"),
        ("title-not-contains", "Drafts"),
    ];
    for (key, needle) in hits {
        assert!(
            criterion(key, needle).expect(key).matches(&id),
            "{key} = {needle:?} should have matched"
        );
    }

    let misses = [
        ("class-equals", "Chrome"),
        ("class-contains", "Firefox"),
        ("class-starts-with", "WidgetWin"),
        ("class-ends-with", "Chrome"),
        ("class-not-equals", "Chrome_WidgetWin_1"),
        ("class-not-contains", "WidgetWin"),
        ("class-not-starts-with", "Chrome"),
        ("class-not-ends-with", "_1"),
        ("exe-equals", "chrome.exe"),
        ("title-not-contains", "Gmail"),
    ];
    for (key, needle) in misses {
        assert!(
            !criterion(key, needle).expect(key).matches(&id),
            "{key} = {needle:?} should not have matched"
        );
    }
}

#[test]
fn matching_is_case_insensitive_on_both_sides() {
    let id = identity("Chrome_WidgetWin_1", r"C:\Chrome\CHROME.EXE", "Gmail");
    assert!(criterion("class-equals", "chrome_widgetwin_1")
        .unwrap()
        .matches(&id));
    assert!(criterion("exe-ends-with", "chrome.exe")
        .unwrap()
        .matches(&id));
    assert!(criterion("title-contains", "GMAIL").unwrap().matches(&id));
}

#[test]
fn criteria_join_by_and_and_a_second_rule_is_how_or_is_written() {
    let chrome = identity("Chrome_WidgetWin_1", r"C:\chrome.exe", "Gmail");
    let notepad = identity("Notepad", r"C:\Windows\notepad.exe", "untitled");

    // One rule, two criteria: *and*. There is no other join anywhere.
    let both = excluding(&[
        ("class-starts-with", "Chrome"),
        ("exe-ends-with", "chrome.exe"),
    ]);
    assert!(both.matches(&chrome));
    assert!(!both.matches(&notepad));
    let half = excluding(&[
        ("class-starts-with", "Chrome"),
        ("exe-ends-with", "firefox.exe"),
    ]);
    assert!(!half.matches(&chrome), "one criterion true is not a match");

    // Two rules: *or*. Both windows are caught, and neither rule was widened to do it.
    let set = vec![
        excluding(&[("class-equals", "Chrome_WidgetWin_1")]),
        excluding(&[("class-equals", "Notepad")]),
    ];
    assert!(evaluate(&chrome, &set).exclude);
    assert!(evaluate(&notepad, &set).exclude);
    assert_eq!(evaluate(&chrome, &set).matched.len(), 1);
}

#[test]
fn a_negation_against_a_field_that_could_not_be_read_does_not_match() {
    // Class unread, executable read. "Not Notepad" about a window nobody can name is a
    // guess, and issue 08's rule is that an unreadable property refuses rather than
    // guesses - so the negation is false, exactly like the plain form.
    let blind = Identity {
        class: None,
        exe: Some(r"C:\game.exe".to_string()),
        title: None,
    };
    assert!(!criterion("class-not-equals", "Notepad")
        .unwrap()
        .matches(&blind));
    assert!(!criterion("class-equals", "Notepad")
        .unwrap()
        .matches(&blind));
    assert!(!criterion("title-not-contains", "Gmail")
        .unwrap()
        .matches(&blind));
    // The field that *was* read still answers, so a rule is not blinded as a whole.
    assert!(criterion("exe-ends-with", "game.exe")
        .unwrap()
        .matches(&blind));

    // And that is the whole difference between unread and empty: a window with no
    // caption has a title, and a negation against it answers normally.
    let untitled = Identity {
        class: Some("Game".to_string()),
        exe: None,
        title: Some(String::new()),
    };
    assert!(criterion("title-not-contains", "Gmail")
        .unwrap()
        .matches(&untitled));
}

#[test]
fn the_verdict_carries_the_criteria_of_every_rule_that_spoke() {
    let id = identity("Notepad", r"C:\Windows\notepad.exe", "untitled");
    let none = evaluate(&id, &[]);
    assert!(!none.exclude);
    assert_eq!(none.diagnostic(), None, "no rule spoke, no line to write");

    // A rule that caught the window but set nothing this version knows still says so:
    // a person debugging a rule needs to see that it fired.
    let quiet = evaluate(
        &id,
        &[rule(&[("class-equals", "Notepad")], Properties::default())],
    );
    assert_eq!(
        quiet.diagnostic(),
        Some((
            r#"class equals "Notepad""#.to_string(),
            "nothing".to_string()
        ))
    );

    let loud = evaluate(&id, &[excluding(&[("exe-ends-with", "notepad.exe")])]);
    assert_eq!(
        loud.diagnostic(),
        Some((
            r#"executable ends with "notepad.exe""#.to_string(),
            "exclude".to_string()
        ))
    );
}

// ----------------------------------------------------- the inverted tolerance, in TOML

/// Every diagnostic the parse produced, as `(variant, key)` pairs a test can read.
fn verdicts(text: &str) -> Vec<(&'static str, String)> {
    Config::parse(text)
        .diagnostics
        .iter()
        .map(|d| match d {
            Diagnostic::ConfigIgnored { key } => ("ignored", key.clone()),
            Diagnostic::RuleDropped { key } => ("dropped", key.clone()),
            other => ("unexpected", format!("{other:?}")),
        })
        .collect()
}

#[test]
fn an_unknown_key_inside_match_drops_the_whole_rule() {
    // The inversion: elsewhere an unknown key is stepped over because ignoring it
    // *weakens* the file; inside `match` it would *widen* the catch, and a rule meant
    // for one program would silently catch every window on the desktop.
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        exclude = true
        match = { class-equals = "Notepad", app-id = "notepad" }
        "#,
    );
    assert!(cfg.rules.is_empty(), "the rule is gone, not narrowed");
    assert_eq!(
        verdicts(
            r#"
        [[window-rule]]
        exclude = true
        match = { class-equals = "Notepad", app-id = "notepad" }
        "#
        ),
        vec![("dropped", "window-rule.match.app-id".to_string())]
    );
}

#[test]
fn regex_and_a_not_section_are_slots_this_version_drops_the_rule_over() {
    // Not "build a regular expression": this version has no word for either key, and
    // the inverted tolerance answers for both without a line of code of their own.
    for text in [
        r#"
        [[window-rule]]
        exclude = true
        match = { class-matches = "^Chrome_.*$" }
        "#,
        r#"
        [[window-rule]]
        exclude = true
        match = { class-equals = "Notepad", not = "anything" }
        "#,
    ] {
        assert!(Config::parse(text).rules.is_empty());
        assert!(matches!(verdicts(text).as_slice(), [("dropped", _)]));
    }
}

#[test]
fn an_unknown_key_beside_match_is_named_and_the_rule_lives() {
    let text = r#"
        [[window-rule]]
        exclude = true
        open-on-mars = "olympus"
        match = { class-equals = "Notepad" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules.len(), 1, "the rule survives its unknown property");
    assert!(cfg.rules[0].properties.exclude);
    assert_eq!(
        verdicts(text),
        vec![("ignored", "window-rule.open-on-mars".to_string())]
    );
}

#[test]
fn a_predicate_property_on_a_title_rule_is_kept() {
    // Latched per window at birth (`Intake::latch`), so a churning
    // title cannot flip the verdict - nothing to step over.
    let text = r#"
        [[window-rule]]
        exclude = true
        match = { class-equals = "Chrome_WidgetWin_1", title-contains = "YouTube" }
        "#;
    let cfg = Config::parse(text);
    assert!(cfg.rules[0].properties.exclude);
    assert!(verdicts(text).is_empty());
}

#[test]
fn the_section_and_the_criteria_survive_both_toml_spellings() {
    let inline = Config::parse(
        r#"
        [[window-rule]]
        exclude = true
        match = { exe-ends-with = "game.exe" }
        "#,
    );
    let sectioned = Config::parse(
        r#"
        [[window-rule]]
        exclude = true

        [window-rule.match]
        exe-ends-with = "game.exe"
        "#,
    );
    assert_eq!(inline.rules, sectioned.rules);
    assert_eq!(inline.rules.len(), 1);
}

// ------------------------------------------------------- the group name (43)

#[test]
fn duplicate_names_are_the_grouping_mechanism_and_never_an_error() {
    // "The same instruction for five programs" is five rules, because criteria are
    // joined by *and* and disjunction is a second rule. The name is what lets a person
    // see the five as the one instruction they meant - so two rules carrying one name is
    // the mechanism working, and the reader has nothing to say about it.
    let text = r#"
        [[window-rule]]
        name = "no strip"
        exclude = true
        match = { exe-ends-with = "game.exe" }

        [[window-rule]]
        name = "no strip"
        exclude = true
        match = { class-equals = "SDL_app" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules.len(), 2);
    assert_eq!(cfg.rules[0].name.as_deref(), Some("no strip"));
    assert_eq!(cfg.rules[1].name.as_deref(), Some("no strip"));
    assert!(
        verdicts(text).is_empty(),
        "a duplicate name is not a collision and the reader says nothing about it"
    );
    // And it decides nothing: both rules still catch by their own criteria alone.
    assert!(evaluate(&identity("SDL_app", r"C:\x\other.exe", "t"), &cfg.rules).exclude);
}

#[test]
fn a_rule_with_no_name_is_legal_and_stands_alone() {
    let text = r#"
        [[window-rule]]
        name = "no strip"
        exclude = true
        match = { exe-ends-with = "game.exe" }

        [[window-rule]]
        exclude = true
        match = { class-equals = "SDL_app" }

        [[window-rule]]
        name = "   "
        exclude = true
        match = { class-equals = "Blank" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules.len(), 3);
    assert_eq!(cfg.rules[1].name, None, "no key at all is no name");
    assert_eq!(
        cfg.rules[2].name, None,
        "a blank name is no name either, and the key is named"
    );
    assert_eq!(verdicts(text), vec![("ignored", "window-rule.name".to_string())]);
    // The nameless rules are rules like any other.
    assert!(evaluate(&identity("SDL_app", r"C:\x\a.exe", "t"), &cfg.rules).exclude);
    assert!(evaluate(&identity("Blank", r"C:\x\a.exe", "t"), &cfg.rules).exclude);
}

#[test]
fn a_name_never_reaches_a_diagnostic() {
    // A diagnostic prints the criteria, which identify the rule unambiguously and cannot
    // go stale; a name can be changed to anything at any time and decides nothing.
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        name = "no strip"
        exclude = true
        match = { class-equals = "SDL_app" }
        "#,
    );
    assert_eq!(cfg.rules[0].describe(), "class equals \"SDL_app\"");
    let caught = evaluate(&identity("SDL_app", r"C:\x\a.exe", "t"), &cfg.rules);
    let (matched, applied) = caught.diagnostic().expect("the rule fired");
    assert_eq!(matched, "class equals \"SDL_app\"");
    assert_eq!(applied, "exclude");
    assert!(
        !matched.contains("no strip") && !applied.contains("no strip"),
        "neither half of the log line carries the group name"
    );
}

// ------------------------------------------------------------------ `exclude`, at the seam

struct Bench {
    layout: Layout,
    clock: u64,
    /// What each monitor's bar is showing right now, replayed from the snapshots the
    /// model published. The **only** seam that says what is *in* a column - a column is
    /// one entry on the bar however many windows it holds - and the whole of how the
    /// named column below is observed without reading a private field.
    bars: BTreeMap<MonitorId, BarSnapshot>,
    /// Every window's last target. A window that got a rectangle is on the desktop; one
    /// moved without a size is parked, which is what a non-visible tab is.
    placed: BTreeMap<WindowId, Target>,
    /// The device names `open-on-output` resolves against - empty until a test names
    /// one with [`Bench::outputs`], exactly as no monitor answers to anything before
    /// `[[workspace]]` or a rule ever asks.
    outputs: Vec<Output>,
}

fn screen(id: MonitorId, x: f64) -> MonitorDesc {
    MonitorDesc {
        id,
        bounds: Rect::new(x, ONE.y, ONE.w, ONE.h),
        work_area: Rect::new(x, WORK.y, WORK.w, WORK.h),
        scale: 1.0,
        primary: id == MON,
        key: None,
    }
}

impl Bench {
    fn new() -> Bench {
        Bench::screens(vec![screen(MON, 0.0)], ONE)
    }

    /// Two screens side by side, for the half of `open-on-workspace` that is about
    /// *which* monitor rather than which index.
    fn pair() -> Bench {
        Bench::screens(vec![screen(MON, 0.0), screen(MON2, 2560.0)], BOTH)
    }

    fn screens(monitors: Vec<MonitorDesc>, desktop: Rect) -> Bench {
        let mut b = Bench {
            layout: Layout::new(64),
            clock: 0,
            bars: BTreeMap::new(),
            placed: BTreeMap::new(),
            outputs: Vec::new(),
        };
        b.feed(DomainEvent::Topology {
            monitors,
            desktop,
            at_ms: 0,
        });
        b
    }

    fn at(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn feed(&mut self, event: DomainEvent) -> Vec<PlacementIntent> {
        let out = self.layout.handle(&event);
        for i in &out {
            match i {
                PlacementIntent::Batch(b) => {
                    for e in b.entries() {
                        self.placed.insert(e.id, e.target);
                    }
                }
                PlacementIntent::Bar(s) => {
                    self.bars.insert(s.monitor, s.clone());
                }
                PlacementIntent::Release { id } => {
                    self.placed.remove(id);
                }
                _ => {}
            }
        }
        out
    }

    /// The columns of one workspace, as the bar draws them: one entry per column, each
    /// listing the distinct programs standing in it. What the bar makes of a column
    /// beyond that - dots, frames, which window a click lands on - is
    /// `tests/bar_snapshot.rs`'s, and reading it here would tie this file to it.
    fn columns(&self, monitor: MonitorId, ws: usize) -> Vec<Vec<String>> {
        self.bars
            .get(&monitor)
            .and_then(|s| s.pills.get(ws))
            .map(|p| {
                p.columns
                    .iter()
                    .map(|c| match c {
                        Pip::Same { exe, .. } => vec![exe.clone().unwrap_or_default()],
                        Pip::Mixed { exes, .. } => {
                            exes.iter().map(|e| e.clone().unwrap_or_default()).collect()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The rectangle this window last landed at - `float_window`'s own funnel, read the
    /// way `resync` reads it, no private field.
    fn frame(&self, id: u64) -> Rect {
        match self.placed.get(&WindowId(id)) {
            Some(Target::MoveAndSize(r)) => *r,
            other => panic!("window {id} carries no rectangle: {other:?}"),
        }
    }

    /// The windows standing on the desktop, in id order. A non-visible tab is not here:
    /// it is parked, and parking is a move without a size.
    fn on_desktop(&self) -> Vec<u64> {
        self.placed
            .iter()
            .filter(|(_, t)| t.carries_size())
            .map(|(id, _)| id.0)
            .collect()
    }

    /// One window, read afresh - which is what every event and every rescan is.
    fn observe(&mut self, id: u64, identity: Identity) -> Vec<PlacementIntent> {
        self.observe_on(id, identity, MON)
    }

    /// The same, on the monitor the window physically opened on - the last step of the
    /// birth order, and the one every step above is measured against.
    fn observe_on(
        &mut self,
        id: u64,
        identity: Identity,
        monitor: MonitorId,
    ) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::WindowObserved {
            attrs: attrs(id, identity),
            frame: observed(),
            minimized: false,
            monitor,
            at_ms,
        })
    }

    /// A **dialog**: owned by another window and without a thick frame, which is two of
    /// the placement predicate's own reasons to float it. The window a `floating = false`
    /// rule is written for, and the one shape the ordinary `observe` cannot make.
    fn observe_dialog(&mut self, id: u64, identity: Identity) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        let mut attrs = attrs(id, identity);
        attrs.has_owner = true;
        attrs.style = WS_CAPTION;
        self.feed(DomainEvent::WindowObserved {
            attrs,
            frame: observed(),
            minimized: false,
            monitor: MON,
            at_ms,
        })
    }

    /// A name, from config, exactly as `shell::config_io` deals them out.
    fn name(&mut self, monitor: MonitorId, idx: usize, name: &str) {
        self.layout.name_workspace(monitor, idx, name);
    }

    /// Windows gave this window the foreground: the model's focus and its active
    /// monitor both come from reality, and neither is adoption's to set.
    fn activate(&mut self, id: u64, monitor: MonitorId) {
        let at_ms = self.at();
        self.feed(DomainEvent::FocusObserved {
            id: WindowId(id),
            monitor,
            has_owner: false,
            at_ms,
        });
    }

    fn press(&mut self, modifiers: u32, vk: u32) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::Key {
            chord: Chord { vk, modifiers },
            at_ms,
        })
    }

    /// The user's own verb, found in the live chord table rather than spelled out: the
    /// chords moved once already (ticket 33) and this test is about none of them.
    fn verb(&mut self, action: Action) -> Vec<PlacementIntent> {
        for modifiers in 0..16u32 {
            for vk in 0..=0xFFu32 {
                let chord = Chord { vk, modifiers };
                if self.layout.bindings().action(chord) == Some(action) {
                    return self.press(modifiers, vk);
                }
            }
        }
        panic!("{action} is not in the default table");
    }

    /// Reality authors existence: the window is gone.
    fn vanish(&mut self, id: u64) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::WindowVanished {
            id: WindowId(id),
            at_ms,
        })
    }

    /// The rescan, and the moment the first full observation is over.
    fn tick(&mut self) -> Vec<PlacementIntent> {
        let at_ms = self.at();
        self.feed(DomainEvent::Tick { at_ms })
    }

    /// Is this window on a strip at all? Since ticket 35 a float has a seat too - one
    /// that carries its workspace and nothing else - so the question is asked of the
    /// **assigned width**: a column has one, and a float never does. That is the whole
    /// of "in a column" versus "in the floating layer" from out here.
    fn seated(&self, id: u64) -> bool {
        self.layout
            .seats()
            .iter()
            .any(|s| s.window == WindowId(id) && s.width.is_some())
    }

    /// The floating layer of the workspace this monitor is showing, as the bar draws it.
    /// The seam publishes it in the picture rather than answering a getter, so this is
    /// where a float is observed - a window in a column is never in here.
    fn floats(&self, monitor: MonitorId) -> Vec<u64> {
        self.bars
            .get(&monitor)
            .map(|s| s.floats.iter().map(|(w, _)| w.0).collect())
            .unwrap_or_default()
    }

    /// Where this window sits and how wide its column is, read the way the persistent
    /// strip reads it - no private field, and no accessor invented for a test.
    fn seat(&self, id: u64) -> Seat {
        self.layout
            .seats()
            .into_iter()
            .find(|s| s.window == WindowId(id))
            .unwrap_or_else(|| panic!("window {id} is in no layout at all"))
    }

    /// The config, applied whole - at startup and, from the configurator, mid-session.
    fn configure(&mut self, toml: &str) {
        let cfg = Config::parse(toml);
        self.layout.configure(&cfg, &self.outputs);
    }

    /// The monitors, by the device name `open-on-output` resolves against - set once,
    /// ahead of `configure`, exactly as `shell::config_io` enumerates them once and hands
    /// them to the same call.
    fn outputs(&mut self, outputs: Vec<Output>) {
        self.outputs = outputs;
    }
}

/// One observed window, as every event and every rescan hands it over: tileable in every
/// respect, so that anything else in a test is the rule's doing and never the style bits'.
fn attrs(id: u64, identity: Identity) -> WindowAttrs {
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
        identity,
    }
}

fn adopted(out: &[PlacementIntent], id: u64) -> bool {
    out.contains(&PlacementIntent::Adopt { id: WindowId(id) })
}

fn released(out: &[PlacementIntent], id: u64) -> bool {
    out.contains(&PlacementIntent::Release { id: WindowId(id) })
}

fn refusal(out: &[PlacementIntent]) -> Option<RefusalReason> {
    out.iter().find_map(|i| match i {
        PlacementIntent::Diagnostic(Diagnostic::Refused { reason, .. }) => Some(*reason),
        _ => None,
    })
}

fn rule_applied(out: &[PlacementIntent]) -> Option<(String, String)> {
    out.iter().find_map(|i| match i {
        PlacementIntent::Diagnostic(Diagnostic::RuleApplied {
            matched, applied, ..
        }) => Some((matched.clone(), applied.clone())),
        _ => None,
    })
}

const GAME: &str = r#"
    [[window-rule]]
    exclude = true
    match = { exe-ends-with = "game.exe" }
    "#;

fn game() -> Identity {
    identity("UnrealWindow", r"C:\Games\game.exe", "Level 1")
}

fn editor() -> Identity {
    identity("Notepad", r"C:\Windows\notepad.exe", "untitled")
}

#[test]
fn an_excluded_window_is_never_observed_into_the_layout() {
    let mut b = Bench::new();
    b.configure(GAME);

    let out = b.observe(1, game());
    assert!(!adopted(&out, 1), "a rule refused it before any tier ran");
    assert_eq!(refusal(&out), Some(RefusalReason::ExcludedByRule));
    assert_eq!(
        rule_applied(&out),
        Some((
            r#"executable ends with "game.exe""#.to_string(),
            "exclude".to_string()
        ))
    );
    // No placement is planned for it at all: it has no place in the model to plan for.
    assert!(!out.iter().any(|i| matches!(i, PlacementIntent::Batch(_))));

    // The window beside it is untouched. A rule narrows, it never spreads.
    let out = b.observe(2, editor());
    assert!(adopted(&out, 2));
    assert_eq!(rule_applied(&out), None);
}

// Re-evaluated on every event and never cached: proved at the classification seam
// (`model::classify`), where a window that lost its frame is one line rather than a
// whole `WindowObserved` literal.

#[test]
fn a_rule_that_starts_matching_releases_a_window_that_was_already_managed() {
    let mut b = Bench::new();
    let out = b.observe(1, game());
    assert!(
        adopted(&out, 1),
        "no rules yet, so it is an ordinary window"
    );

    // The configurator applies an edit to the live model - one whole-config event, and
    // no restart and no re-read of the file.
    b.configure(GAME);
    let out = b.observe(1, game());
    assert!(released(&out, 1), "the rule caught a managed window");
    // Release is the existing act - a rule does not invent a new one - and what names
    // the cause is the rule's own line, not a second refusal.
    assert_eq!(
        rule_applied(&out),
        Some((
            r#"executable ends with "game.exe""#.to_string(),
            "exclude".to_string()
        ))
    );

    // ...and stops matching again: adoption is a fresh decision, never a resumption.
    b.configure("");
    let out = b.observe(1, game());
    assert!(adopted(&out, 1));
}

// ------------------------------------- the other two predicate properties (22)

/// The picture-in-picture player that must never become a column - user story 4.
const PIP: &str = r#"
    [[window-rule]]
    floating = true
    match = { class-equals = "MediaPlayerPip" }
    "#;

/// A program with its own rich shortcuts, handed the whole keyboard in one line - user
/// story 5, and the declared escape hatch for the Alt convention.
const RICH: &str = r#"
    [[window-rule]]
    inhibit-binds = true
    match = { exe-ends-with = "game.exe" }
    "#;

fn pip() -> Identity {
    identity("MediaPlayerPip", r"C:\Player\player.exe", "Picture in picture")
}

#[test]
fn a_floating_rule_keeps_a_window_off_the_strip_across_events_and_rescans() {
    let mut b = Bench::new();
    b.configure(PIP);

    let out = b.observe(1, pip());
    assert!(adopted(&out, 1), "floating is a placement, never a refusal");
    assert!(!b.seated(1), "it has no seat: it is not on the strip at all");
    assert_eq!(b.floats(MON), vec![1]);
    assert_eq!(
        rule_applied(&out),
        Some((
            r#"class equals "MediaPlayerPip""#.to_string(),
            "floating".to_string()
        ))
    );

    // The window beside it is an ordinary column: a rule narrows, it never spreads.
    b.observe(2, editor());
    assert!(b.seated(2));

    // Every door the model hears about a window through, and the rule holds at each:
    // another observation of the same window and the rescan tick. The style bits say
    // "tileable" every single time - only the rule says otherwise.
    b.observe(1, pip());
    b.tick();
    b.observe(1, pip());
    assert!(!b.seated(1));
    assert_eq!(b.floats(MON), vec![1]);
}

#[test]
fn a_floating_rule_that_starts_matching_takes_a_window_out_of_the_column_it_was_in() {
    let mut b = Bench::new();
    b.observe(1, pip());
    assert!(b.seated(1), "no rules yet, so it is an ordinary column");

    // The configurator applies an edit to the live model: no restart, no re-read.
    b.configure(PIP);
    let out = b.observe(1, pip());
    assert!(!b.seated(1));
    assert_eq!(b.floats(MON), vec![1]);
    assert!(
        !released(&out, 1),
        "it changed layers, it did not leave the model: release is the other verdict"
    );

    // ...and stops matching again, back into a column of its own.
    b.configure("");
    b.observe(1, pip());
    assert!(b.seated(1));
    assert!(b.floats(MON).is_empty());
}

#[test]
fn the_users_own_float_gesture_is_not_fought_by_the_rule_re_firing() {
    // The one thing that outranks a predicate property, and the reason the property is
    // not a tier of the predicate: the gesture lives where the manual override already
    // lived, and the override is already consulted first.
    let mut b = Bench::new();
    b.configure(PIP);
    b.observe(1, pip());
    assert!(!b.seated(1));

    b.activate(1, MON);
    b.verb(Action::ToggleWindowFloating);
    assert!(b.seated(1), "the user tiled it by hand");

    // The rule re-fires on every one of these and takes none of them back.
    b.observe(1, pip());
    b.tick();
    b.observe(1, pip());
    assert!(b.seated(1));
    assert!(b.floats(MON).is_empty());
}

/// The other value of the same key, and the other direction of the same override: the
/// editor's search dialog, which the placement predicate floats twice over - it is owned
/// and it has no thick frame - and which the person wants in the strip anyway.
const TILED: &str = r##"
    [[window-rule]]
    floating = false
    match = { class-equals = "#32770" }
    "##;

fn dialog() -> Identity {
    identity("#32770", r"C:\Editor\editor.exe", "Find")
}

#[test]
fn a_tiling_rule_pulls_a_dialog_the_predicate_would_float_into_a_column() {
    let mut b = Bench::new();
    b.observe_dialog(1, dialog());
    assert!(!b.seated(1), "no rule yet: an owned frameless window floats");
    assert_eq!(b.floats(MON), vec![1]);

    b.configure(TILED);
    let out = b.observe_dialog(1, dialog());
    assert!(b.seated(1), "the rule outranks every tier of the placement predicate");
    assert!(b.floats(MON).is_empty());
    assert!(
        !released(&out, 1),
        "it changed layers, it did not leave the model"
    );
    assert_eq!(
        rule_applied(&out),
        Some((
            r##"class equals "#32770""##.to_string(),
            "floating".to_string()
        ))
    );

    // Every door the model hears about a window through, and the rule holds at each. The
    // style bits say "float me" every single time - only the rule says otherwise.
    b.observe_dialog(1, dialog());
    b.tick();
    b.observe_dialog(1, dialog());
    assert!(b.seated(1));

    // ...and stops matching again: back to the layer the predicate chose on its own.
    b.configure("");
    b.observe_dialog(1, dialog());
    assert!(!b.seated(1));
    assert_eq!(b.floats(MON), vec![1]);
}

#[test]
fn the_users_own_float_gesture_outranks_a_tiling_rule_too() {
    // The mirror of the PIP case, and the same one line of precedence: the gesture is
    // stored where the override is consulted first, so the rule loses to the hand in
    // both directions.
    let mut b = Bench::new();
    b.configure(TILED);
    b.observe_dialog(1, dialog());
    assert!(b.seated(1));

    b.activate(1, MON);
    b.verb(Action::ToggleWindowFloating);
    assert!(!b.seated(1), "the user floated it by hand");

    b.observe_dialog(1, dialog());
    b.tick();
    b.observe_dialog(1, dialog());
    assert!(!b.seated(1), "the rule re-fires and does not take it back");
    assert_eq!(b.floats(MON), vec![1]);
}

#[test]
fn inhibit_binds_hands_the_foreground_window_every_chord_the_program_owns() {
    let mut b = Bench::new();
    b.configure(RICH);

    let out = b.observe(1, game());
    assert!(b.layout.inhibits_binds(WindowId(1)));
    assert!(
        adopted(&out, 1),
        "the keyboard is handed over; the window is still tiled like any other"
    );
    assert_eq!(
        rule_applied(&out),
        Some((
            r#"executable ends with "game.exe""#.to_string(),
            "inhibit-binds".to_string()
        ))
    );

    // The window beside it keeps every chord ours: a rule narrows, it never spreads.
    b.observe(2, editor());
    assert!(!b.layout.inhibits_binds(WindowId(2)));

    // It stops matching, and hearing comes back with no restart and no re-read - the
    // same door `exclude` changes its mind through.
    b.configure("");
    b.observe(1, game());
    assert!(!b.layout.inhibits_binds(WindowId(1)));

    // And a window that left takes its answer with it, rather than leaving a handle
    // behind for the next window to inherit.
    b.configure(RICH);
    b.observe(1, game());
    assert!(b.layout.inhibits_binds(WindowId(1)));
    b.vanish(1);
    assert!(!b.layout.inhibits_binds(WindowId(1)));
}

// `inhibit-binds` on a window the same rule set refuses to manage: proved at the
// classification seam, which is where both answers are decided.

#[test]
fn there_is_no_verb_for_inhibiting_binds_and_no_per_window_override() {
    // The door is closed **negatively** (ticket 03): a keyboard that is sometimes ours
    // and sometimes not, per window and per moment, is a keyboard nobody can predict.
    // The rule is the only way in, and it says the same thing for as long as it stands.
    assert_eq!(Action::from_name("toggle-binds-inhibit", None), None);
    let named: Vec<&str> = actions::vocabulary()
        .map(|(name, _)| name)
        .filter(|name| name.contains("inhibit") || name.contains("bind"))
        .collect();
    assert!(named.is_empty(), "no verb may name the escape hatch: {named:?}");
}

#[test]
fn the_two_new_predicate_keys_are_read_and_a_malformed_one_is_stepped_over() {
    let cfg = Config::parse(&format!("{PIP}{RICH}"));
    assert_eq!(cfg.rules.len(), 2);
    assert_eq!(cfg.rules[0].properties.floating, Some(true));
    assert!(cfg.rules[1].properties.inhibit_binds);

    // A flag is a flag: anything else is named and stepped over, and the rule lives,
    // because a property that could not be read narrows the rule and never widens it.
    let text = r#"
        [[window-rule]]
        floating = "yes"
        inhibit-binds = 1
        match = { exe-ends-with = "game.exe" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules.len(), 1);
    assert_eq!(cfg.rules[0].properties.floating, None, "a value of the wrong shape leaves the property unset");
    assert!(!cfg.rules[0].properties.inhibit_binds);
    assert_eq!(
        verdicts(text),
        vec![
            ("ignored", "window-rule.floating".to_string()),
            ("ignored", "window-rule.inhibit-binds".to_string()),
        ]
    );
}

// ------------------------------------------------------- the seeding properties (21)

/// The browser opens on `web`, half the strip wide - user stories 1 and 2, as one file.
const WEB: &str = r#"
    [[window-rule]]
    open-on-workspace = "web"
    default-width = "1/2"
    match = { exe-ends-with = "chrome.exe" }
    "#;

fn chrome() -> Identity {
    identity(
        "Chrome_WidgetWin_1",
        r"C:\Chrome\chrome.exe",
        "Inbox - Gmail",
    )
}

fn target_missing(out: &[PlacementIntent]) -> Option<String> {
    out.iter().find_map(|i| match i {
        PlacementIntent::Diagnostic(Diagnostic::RuleTargetMissing { target }) => {
            Some(target.clone())
        }
        _ => None,
    })
}

#[test]
fn a_value_is_taken_from_the_first_rule_that_wrote_one() {
    // The rule set is merged property by property, and for a *value* the first writer
    // wins: or-ing `exclude` says no rule may undo another, and this says none may
    // overwrite another either. What the file says is read top to bottom.
    let set = vec![
        rule(
            &[("class-starts-with", "Chrome")],
            Properties {
                workspace: Some("web".to_string()),
                column: Some("work".to_string()),
                ..Properties::default()
            },
        ),
        rule(
            &[("exe-ends-with", "chrome.exe")],
            Properties {
                workspace: Some("mail".to_string()),
                width: Some(DefaultWidth::Preset(WidthPreset::Half)),
                column: Some("play".to_string()),
                exclude: true,
                floating: Some(true),
                inhibit_binds: true,
                ..Properties::default()
            },
        ),
    ];
    let out = evaluate(&chrome(), &set);
    assert_eq!(
        out.workspace.as_deref(),
        Some("web"),
        "the first writer wins"
    );
    assert_eq!(
        out.width,
        Some(DefaultWidth::Preset(WidthPreset::Half)),
        "a property the first rule left alone is still the second rule's to set"
    );
    assert_eq!(
        out.column.as_deref(),
        Some("work"),
        "the third seeding property is merged by the same rule as the first"
    );
    assert!(out.exclude, "a flag is or-ed, and both rules spoke");
    // ...and the same sentence about the other two flags, which the first rule left
    // alone: the merge is property by property, so a silent rule undoes nothing.
    assert_eq!(out.floating, Some(true));
    assert!(out.inhibit_binds);
    assert_eq!(out.matched.len(), 2);
    // Every key is named in the line, so a person debugging sees what fired.
    assert_eq!(
        out.diagnostic().map(|(_, applied)| applied),
        Some(
            "exclude, floating, inhibit-binds, open-on-workspace, default-width, open-in-column"
                .to_string()
        )
    );
}

#[test]
fn the_two_seeding_keys_are_read_and_a_malformed_one_is_stepped_over() {
    let cfg = Config::parse(WEB);
    assert_eq!(cfg.rules.len(), 1);
    assert_eq!(cfg.rules[0].properties.workspace.as_deref(), Some("web"));
    assert_eq!(
        cfg.rules[0].properties.width,
        Some(DefaultWidth::Preset(WidthPreset::Half)),
        "the same grammar as the global key, because it is the same value"
    );

    // A value of the wrong shape is named and stepped over - the ordinary tolerance,
    // because a property that failed to be read narrows the rule and never widens it.
    let text = r#"
        [[window-rule]]
        open-on-workspace = 3
        default-width = "wide"
        match = { exe-ends-with = "chrome.exe" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules.len(), 1, "the rule survives both");
    assert_eq!(cfg.rules[0].properties.workspace, None);
    assert_eq!(cfg.rules[0].properties.width, None);
    assert_eq!(
        verdicts(text),
        vec![
            ("ignored", "window-rule.open-on-workspace".to_string()),
            ("ignored", "window-rule.default-width".to_string()),
        ]
    );
}

#[test]
fn a_seeding_property_reads_the_title_that_a_predicate_property_may_not() {
    // The difference is not a second rule but the same rule read at one instant: a
    // seeding property is applied once, at birth, so a title that churns afterwards is
    // invisible to it. `exclude` on the same criteria would have been stepped over.
    let text = r#"
        [[window-rule]]
        open-on-workspace = "web"
        match = { title-ends-with = " - YouTube" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules[0].properties.workspace.as_deref(), Some("web"));
    assert!(verdicts(text).is_empty(), "nothing was stepped over");

    let mut b = Bench::new();
    b.name(MON, 1, "web");
    b.configure(text);
    b.observe(
        1,
        identity("Chrome_WidgetWin_1", r"C:\chrome.exe", "cats - YouTube"),
    );
    assert_eq!(b.seat(1).workspace, 1);
    // The same program with another title is an ordinary window.
    b.observe(2, chrome());
    assert_eq!(b.seat(2).workspace, 0);
}

#[test]
fn open_on_workspace_names_the_monitor_as_well_as_the_index() {
    // A named workspace is dealt out per monitor at startup, so `web` is a place and
    // not a number: resolving the name has to beat the active-monitor step whole.
    let mut b = Bench::pair();
    b.name(MON2, 1, "web");
    b.configure(WEB);

    let out = b.observe(1, chrome());
    assert!(adopted(&out, 1));
    assert_eq!(target_missing(&out), None);
    let seat = b.seat(1);
    assert_eq!(
        (seat.monitor, seat.workspace),
        (MON2, 1),
        "born on the other screen's `web`, not on the one it opened on"
    );
    assert_eq!(seat.width, Some(AssignedWidth::Preset(WidthPreset::Half)));

    // The window beside it is untouched: a rule narrows, it never spreads.
    b.observe(2, editor());
    let seat = b.seat(2);
    assert_eq!((seat.monitor, seat.workspace), (MON, 0));
    assert_eq!(seat.width, Some(AssignedWidth::Preset(WidthPreset::OneThird)));
}

/// **A rule aims at the names of the last Apply**, not of the last start: a
/// `[[workspace]]` added from the configurator is a target at once, and one renamed away
/// stops being one at once.
#[test]
fn a_rule_sees_a_workspace_named_or_renamed_by_an_apply_at_once() {
    let mut b = Bench::pair();
    b.outputs(vec![
        Output { name: r"\\.\DISPLAY1".to_string(), id: MON, primary: true, key: None, label: None },
        Output { name: r"\\.\DISPLAY2".to_string(), id: MON2, primary: false, key: None, label: None },
    ]);
    b.configure(WEB);
    let apply = |b: &mut Bench, workspaces: &str| {
        let at_ms = b.at();
        b.feed(DomainEvent::Configured {
            config: Box::new(Config::parse(&format!("{WEB}\n{workspaces}"))),
            at_ms,
        });
    };

    apply(&mut b, "[[workspace]]\nname = \"web\"\nslot = 4\nopen-on-output = '\\\\.\\DISPLAY2'\n");
    let out = b.observe(1, chrome());
    assert_eq!(target_missing(&out), None, "the new name answers the rule");
    let seat = b.seat(1);
    assert_eq!((seat.monitor, seat.workspace), (MON2, 3));

    apply(&mut b, "[[workspace]]\nname = \"mail\"\nslot = 4\nopen-on-output = '\\\\.\\DISPLAY2'\n");
    let out = b.observe(2, chrome());
    assert_eq!(
        target_missing(&out),
        Some("open-on-workspace \"web\"".to_string()),
        "renamed away: `web` answers nobody any more"
    );
    let seat = b.seat(1);
    assert_eq!((seat.monitor, seat.workspace), (MON2, 3), "the first window stayed where it was born");
}

#[test]
fn a_rules_default_width_outranks_the_global_key_for_the_windows_it_catches() {
    let mut b = Bench::new();
    b.configure(&format!("[window]\ndefault-width = \"2/3\"\n{WEB}"));
    b.name(MON, 1, "web");

    b.observe(1, chrome());
    assert_eq!(
        b.seat(1).width,
        Some(AssignedWidth::Preset(WidthPreset::Half)),
        "the rule's own width"
    );
    // ...and the global key keeps its meaning for everything else.
    b.observe(2, editor());
    assert_eq!(
        b.seat(2).width,
        Some(AssignedWidth::Preset(WidthPreset::TwoThirds))
    );
}

#[test]
fn a_name_nobody_answers_to_is_stepped_over_and_escalated() {
    // Not a refusal and not an invention: the workspace is not created (a name comes
    // from `[[workspace]]` and from nowhere else), the window is born by the ordinary
    // rules, and the file's mistake is said out loud - it is invisible to the eye.
    let mut b = Bench::new();
    b.configure(WEB);
    let out = b.observe(1, chrome());
    assert!(adopted(&out, 1));
    assert_eq!(
        target_missing(&out),
        Some("open-on-workspace \"web\"".to_string())
    );
    let seat = b.seat(1);
    assert_eq!((seat.monitor, seat.workspace), (MON, 0));
    // The half of the rule that *could* be applied still was: properties are merged
    // one at a time, and one missing target does not silence the rule.
    assert_eq!(seat.width, Some(AssignedWidth::Preset(WidthPreset::Half)));
}

#[test]
fn both_properties_fire_once_at_adoption_and_are_never_re_asserted() {
    let mut b = Bench::new();
    b.name(MON, 1, "web");
    b.configure(WEB);
    b.observe(1, chrome());
    assert_eq!(b.seat(1).workspace, 1);
    // An ordinary window on the workspace above, so that the numbering below is the
    // numbering the user sees: an empty unnamed workspace nobody is looking at is
    // pruned by the invariant, and a test measuring against it would measure a shift.
    b.observe(2, editor());
    assert_eq!(b.seat(2).workspace, 0);

    // The user then looks at `web`, widens the window by hand, and moves it off again.
    b.press(WIN, VK_DOWN);
    b.activate(1, MON);
    b.press(WIN, VK_T);
    b.press(WIN | SHIFT, VK_DOWN);
    let moved = b.seat(1);
    assert_eq!(moved.workspace, 2, "the user's own move, one below `web`");
    assert_eq!(
        moved.width,
        Some(AssignedWidth::Preset(WidthPreset::TwoThirds)),
        "one rung above the rule's half"
    );

    // Nothing the program hears afterwards puts it back: another observation of the
    // same window, a workspace switch, and the rescan tick.
    b.observe(1, chrome());
    b.press(WIN, VK_UP);
    b.tick();
    b.observe(1, chrome());
    let now = b.seat(1);
    assert_eq!(
        (now.monitor, now.workspace, now.width),
        (moved.monitor, moved.workspace, moved.width),
        "the rule spoke once, at birth, and no more"
    );
}

/// **The live case, from `.\data\niriwin.log`**: Windows Terminal is born carrying the
/// command that started it and is renamed `Build Watch` seconds later, so the rule that
/// names its width and its place misses it at birth by a title it does not have yet.
const LATE: &str = r#"
    [[column]]
    name = "work"

    [[window-rule]]
    default-width = "full"
    open-on-workspace = "web"
    open-in-column = "work"
    match = { title-contains = "Build Watch" }
    "#;

fn terminal(title: &str) -> Identity {
    identity("CASCADIA_HOSTING_WINDOW_CLASS", TERM, title)
}

#[test]
fn a_rule_that_starts_matching_later_seeds_the_window_it_missed_at_birth() {
    let mut b = Bench::new();
    b.name(MON, 1, "web");
    b.configure(LATE);

    // Born carrying the command that started it: no rule speaks about this window, so
    // it takes the global default width on the workspace it opened on.
    b.observe(1, terminal(r"D:\bin\watch.exe"));
    let born = b.seat(1);
    assert_eq!((born.monitor, born.workspace), (MON, 0));
    assert_eq!(
        born.width,
        Some(AssignedWidth::Preset(WidthPreset::OneThird)),
        "the global default, because the rule did not catch it"
    );

    // The program renames its own window. Same handle, same everything else - and now
    // the rule matches, so every aspect nobody has touched is the rule's to seed.
    b.observe(1, terminal("* Build Watch"));
    let now = b.seat(1);
    assert_eq!(
        (now.monitor, now.workspace),
        (MON, 1),
        "the rule's own workspace"
    );
    assert_eq!(now.width, Some(AssignedWidth::Preset(WidthPreset::Full)));
    assert_eq!(
        b.columns(MON, 1),
        vec![holding(&[TERM])],
        "and the rule's own column"
    );

    // **And it settles.** The window is observed once a second for as long as it lives;
    // every aspect is now where the rule asked for it, so the next observation moves
    // nothing and says nothing - a rule that tore its window out of its column every
    // second would pass every assertion above.
    let out = b.observe(1, terminal("* Build Watch"));
    assert_eq!(rule_applied(&out), None);
    assert_eq!(
        (b.seat(1).workspace, b.seat(1).width),
        (1, Some(AssignedWidth::Preset(WidthPreset::Full)))
    );
}

#[test]
fn a_hand_on_one_aspect_silences_the_rule_about_that_aspect_and_no_other() {
    let mut b = Bench::new();
    b.name(MON, 1, "web");
    b.configure(LATE);
    b.observe(1, terminal(r"D:\bin\watch.exe"));

    // The user widens the column by hand, while the window is still unnamed and no
    // rule has ever spoken about it.
    b.activate(1, MON);
    b.verb(Action::WidthWider);
    let by_hand = b.seat(1).width;
    assert_ne!(
        by_hand,
        Some(AssignedWidth::Preset(WidthPreset::Full)),
        "a rung short of what the rule asks for"
    );

    b.observe(1, terminal("* Build Watch"));
    let now = b.seat(1);
    assert_eq!(
        now.width, by_hand,
        "the width is the user's now, and the rule stays silent about it forever"
    );
    assert_eq!(
        (now.monitor, now.workspace),
        (MON, 1),
        "the place is untouched by any hand, so it is still the rule's to seed"
    );
}

#[test]
fn a_late_title_seeds_a_floats_rectangle_the_same_way() {
    let mut b = Bench::new();
    b.configure(
        r#"
        [[window-rule]]
        floating = true
        match = { class-equals = "MediaPlayerPip" }

        [[window-rule]]
        floating-size = "1200x800"
        floating-position = "100,80"
        match = { title-contains = "Now playing" }
        "#,
    );
    // The player floats from the first sighting - that half is a predicate property and
    // cannot read a title at all. Its rectangle is its own.
    b.observe_on(1, identity("MediaPlayerPip", r"C:\Player\player.exe", "Idle"), MON);
    assert_eq!(b.floats(MON), vec![1]);

    b.observe_on(
        1,
        identity("MediaPlayerPip", r"C:\Player\player.exe", "Now playing"),
        MON,
    );
    assert_eq!(b.frame(1), Rect::new(100.0, 80.0, 1200.0, 800.0));

    // Settled, for the reason the column above settles: the rectangle is the rule's
    // now, so nothing disturbs the layer a second time.
    let out = b.observe_on(
        1,
        identity("MediaPlayerPip", r"C:\Player\player.exe", "Now playing"),
        MON,
    );
    assert_eq!(rule_applied(&out), None);
}

#[test]
fn the_birth_order_is_seat_then_rule_then_active_monitor_then_physical_position() {
    let mut b = Bench::pair();
    b.name(MON, 1, "web");
    // The successor of an intentional restart, holding a seat for window 1 only.
    b.layout.seed_handoff(
        vec![Seat {
            window: WindowId(1),
            monitor: MON2,
            workspace: 0,
            column: 0,
            entry_x: 0.0,
            width: Some(AssignedWidth::Preset(WidthPreset::Full)),
            exe: None,
            fullscreen: false,
        }],
        Vec::new(),
        Vec::new(),
    );
    b.configure(WEB);

    // **Seat over rule.** A restored window is not being born, and the restart was
    // undertaken so that the layout would survive it whole - hand-set width included.
    let out = b.observe(1, chrome());
    let seat = b.seat(1);
    assert_eq!(
        (seat.monitor, seat.workspace),
        (MON2, 0),
        "the seat's place"
    );
    assert_eq!(seat.width, Some(AssignedWidth::Preset(WidthPreset::Full)));
    assert_eq!(
        target_missing(&out),
        None,
        "a seated window never asks the rule at all"
    );

    // **Rule over active monitor.** The gate is closed and the user is working on the
    // second screen, and the window physically opens there too - and still the rule's
    // named workspace on the *first* screen wins.
    b.tick();
    b.activate(1, MON2);
    b.observe_on(2, chrome(), MON2);
    assert_eq!((b.seat(2).monitor, b.seat(2).workspace), (MON, 1));

    // **Active monitor over physical position**, unchanged by any of this: a window no
    // rule caught, opening on the first screen while the user works on the second.
    b.observe_on(3, editor(), MON);
    assert_eq!(b.seat(3).monitor, MON2);
}

/// `open-on-pointer-monitor`: a slot that names no monitor is the slot of the screen the
/// pointer is on, not the primary's. A named output still wins. Off, the primary as before.
#[test]
fn with_open_on_pointer_monitor_a_slot_without_an_output_follows_the_pointer() {
    for (on, expect) in [(true, MON2), (false, MON)] {
        let mut b = Bench::pair();
        b.outputs(vec![
            Output { name: r"\\.\DISPLAY1".into(), id: MON, primary: true, key: None, label: None },
            Output { name: r"\\.\DISPLAY2".into(), id: MON2, primary: false, key: None, label: None },
        ]);
        b.configure(&format!(
            "[layout]\nopen-on-pointer-monitor = {on}\n\n[[window-rule]]\nopen-on-workspace-slot = 7\nmatch = {{ exe-ends-with = \"chrome.exe\" }}\n"
        ));
        b.observe(1, editor());
        b.tick();
        b.activate(1, MON);
        b.layout.note_pointer_monitor(MON2);
        b.observe_on(2, chrome(), MON);
        assert_eq!((b.seat(2).monitor, b.seat(2).workspace), (expect, 6), "option {on}");
        // The title arrives late (Notepad++ names the file a moment after it is born) and
        // the rules are asked again: the slot stays the one of the screen it opened on.
        b.observe_on(2, identity("Chrome_WidgetWin_1", r"C:\Chrome\chrome.exe", "notes.txt"), MON);
        assert_eq!((b.seat(2).monitor, b.seat(2).workspace), (expect, 6), "option {on}, re-asked");
    }
}

// ---------------------------------------------------------- the named column (23)

const TERM: &str = r"C:\Windows\System32\term.exe";
const NOTEPAD: &str = r"C:\Windows\notepad.exe";

/// A terminal and an editor - two unrelated programs, two different rules, one name -
/// ending up in one column that travels together. User stories 12 and 13, as one file.
const TOGETHER: &str = r#"
    [[column]]
    name = "work"
    display = "tabbed"

    [[window-rule]]
    open-in-column = "work"
    match = { exe-ends-with = "term.exe" }

    [[window-rule]]
    open-in-column = "work"
    match = { exe-ends-with = "notepad.exe" }
    "#;

fn term() -> Identity {
    identity("ConsoleWindowClass", TERM, "bash")
}

/// One column holding these programs, in the order the bar lists them.
fn holding(programs: &[&str]) -> Vec<String> {
    programs.iter().map(|p| p.to_string()).collect()
}

#[test]
fn two_rules_naming_one_column_put_their_windows_in_it() {
    // The only reason a name exists: two windows share a column because two rules named
    // the same column, and never because they resembled each other. There is no
    // implicit grouping by executable anywhere - the third window below proves it, and
    // it is a *third* program only to make the point twice.
    let mut b = Bench::new();
    b.configure(TOGETHER);

    b.observe(1, term());
    let out = b.observe(2, editor());
    assert_eq!(
        b.columns(MON, 0),
        vec![holding(&[TERM, NOTEPAD])],
        "one column, holding two programs in the order they arrived"
    );
    assert_eq!(
        rule_applied(&out),
        Some((
            r#"executable ends with "notepad.exe""#.to_string(),
            "open-in-column".to_string()
        ))
    );

    // A second window of a program that *is* named joins the same column - not because
    // it matches its own kind, but because its rule names the column at its own birth.
    b.observe(3, term());
    assert_eq!(
        b.columns(MON, 0),
        vec![holding(&[TERM, NOTEPAD])],
        "still one column: the third window joined it rather than standing beside it"
    );

    // And a window no rule caught is an ordinary column beside it.
    b.observe(4, chrome());
    assert_eq!(b.columns(MON, 0).len(), 2);
}

#[test]
fn the_declared_display_mode_is_applied_when_the_column_is_born_and_never_again() {
    let mut b = Bench::new();
    b.configure(TOGETHER);
    b.observe(1, term());
    b.observe(2, editor());
    // Born tabbed: exactly one window of the column is on the desktop, and the other is
    // parked - alive, and a non-visible tab rather than a window that left.
    assert_eq!(b.on_desktop(), vec![2]);

    // The user makes the column normal by hand. From here the verb owns the mode.
    b.activate(2, MON);
    b.verb(Action::ToggleTabbed);
    assert_eq!(b.on_desktop(), vec![1, 2]);

    // A window joining afterwards does not flip it back - which is the whole of "the
    // program never switches a display mode by itself", said about a column that a rule
    // rather than a gesture assembled.
    b.observe(3, term());
    assert_eq!(b.on_desktop(), vec![1, 2, 3]);

    // The column dies when emptied, and its name with it: the next windows the rules
    // catch are born into a *fresh* column of that name, tabbed as declared. Nothing of
    // the mode the user set survives the column it was set on.
    for id in [1, 2, 3] {
        b.vanish(id);
    }
    assert!(b.columns(MON, 0).is_empty());
    b.observe(4, term());
    b.observe(5, editor());
    assert_eq!(
        b.columns(MON, 0),
        vec![holding(&[TERM, NOTEPAD])],
        "one column again, born from nothing"
    );
    assert_eq!(b.on_desktop(), vec![5], "and tabbed again, as declared");
}

#[test]
fn a_column_name_nobody_declared_is_stepped_over_and_escalated() {
    // Word for word `open-on-workspace`, and for the same reason: a name comes from
    // config and from nowhere else, so an unknown one cannot conjure a column. The
    // window is born by the ordinary rules and the file's mistake is said out loud.
    let mut b = Bench::new();
    b.configure(
        r#"
        [[window-rule]]
        open-in-column = "work"
        default-width = "1/2"
        match = { exe-ends-with = "term.exe" }
        "#,
    );
    let out = b.observe(1, term());
    assert!(adopted(&out, 1));
    assert_eq!(
        target_missing(&out),
        Some("open-in-column \"work\"".to_string())
    );
    // The half of the rule that could be applied still was, and the window landed in a
    // column of its own rather than nowhere.
    assert_eq!(b.seat(1).width, Some(AssignedWidth::Preset(WidthPreset::Half)));
    b.observe(2, term());
    assert_eq!(
        b.columns(MON, 0).len(),
        2,
        "no column of that name exists to gather them"
    );
}

#[test]
fn one_column_of_a_name_per_workspace_and_never_one_across_them() {
    // Global uniqueness was rejected: a window opened on workspace 2 would fly off to a
    // column standing on workspace 1. The named price is exactly what is asserted here -
    // the same program opened elsewhere starts a second column of that name there.
    let mut b = Bench::new();
    b.configure(TOGETHER);
    b.observe(1, term());

    b.press(WIN, VK_DOWN);
    let out = b.observe(2, editor());
    assert_eq!(
        target_missing(&out),
        None,
        "a named target that is not standing here yet is created silently: the first \
         window of the day is the norm, not a mistake"
    );
    assert_eq!(b.seat(1).workspace, 0);
    assert_eq!(b.seat(2).workspace, 1, "born where it was headed, and only there");
    assert_eq!(b.columns(MON, 0).len(), 1);
    assert_eq!(b.columns(MON, 1).len(), 1);

    // Back on the first workspace the name still answers: the column there never moved.
    b.press(WIN, VK_UP);
    b.observe(3, editor());
    assert_eq!(b.columns(MON, 0), vec![holding(&[TERM, NOTEPAD])]);
}

#[test]
fn a_seated_window_does_not_ask_the_column_rule_at_all() {
    // The rule that makes a restart safe: a window put back is not a window born, so a
    // restart cannot roll a hand-arranged strip back into the one column the file names.
    let mut b = Bench::new();
    b.configure(TOGETHER);
    b.observe(1, term());
    b.layout.seed_handoff(
        vec![Seat {
            window: WindowId(2),
            monitor: MON,
            workspace: 0,
            column: 0,
            entry_x: 900.0,
            width: Some(AssignedWidth::Preset(WidthPreset::Full)),
            exe: None,
            fullscreen: false,
        }],
        Vec::new(),
        Vec::new(),
    );

    let out = b.observe(2, editor());
    assert_eq!(target_missing(&out), None);
    assert_eq!(
        b.columns(MON, 0),
        vec![holding(&[TERM]), holding(&[NOTEPAD])],
        "the seated window kept its own column beside the named one"
    );
    assert_eq!(b.seat(2).width, Some(AssignedWidth::Preset(WidthPreset::Full)));
}

// ------------------------------------------------- the monitor and the rectangle (01)

/// The two screens, by the device name the shell would have enumerated them under.
fn two_outputs() -> Vec<Output> {
    vec![
        Output {
            name: r"\\.\DISPLAY1".to_string(),
            id: MON,
            primary: true,
            key: None,
            label: None,
        },
        Output {
            name: r"\\.\DISPLAY2".to_string(),
            id: MON2,
            primary: false,
            key: None,
            label: None,
        },
    ]
}

/// **The rectangle every `observe_on` reports a window at.** Named because a test now
/// reads it as "the window's own geometry, which no rule touched" - and reads it *here*
/// rather than from `Bench::frame`, because a float the model did not author is never
/// couriered at all. That is the doctrine the rule's own rectangle is an exception to,
/// not an accident of this bench.
fn observed() -> Rect {
    Rect::new(0.0, 100.0, 800.0, 600.0)
}

fn pip_pos() -> Identity {
    identity("MediaPlayerPip", r"C:\Player\player.exe", "Picture in picture")
}

#[test]
fn a_rule_carrying_open_on_output_is_born_on_that_monitors_active_workspace() {
    let mut b = Bench::pair();
    b.outputs(two_outputs());
    b.configure(
        r#"
        [[window-rule]]
        open-on-output = '\\.\DISPLAY2'
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );

    // Opens physically on the first screen; the rule sends it to the second.
    let out = b.observe_on(1, chrome(), MON);
    assert!(adopted(&out, 1));
    assert_eq!(target_missing(&out), None);
    assert_eq!(
        (b.seat(1).monitor, b.seat(1).workspace),
        (MON2, 0),
        "born on the other screen's active workspace"
    );
}

#[test]
fn open_on_workspace_beside_open_on_output_is_answered_by_the_workspace_and_owes_no_output_diagnostic(
) {
    let mut b = Bench::pair();
    b.outputs(two_outputs());
    b.name(MON, 1, "web");
    b.configure(
        r#"
        [[window-rule]]
        open-on-workspace = "web"
        open-on-output = '\\.\DISPLAY2'
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );

    let out = b.observe_on(1, chrome(), MON2);
    assert!(adopted(&out, 1));
    assert_eq!(
        (b.seat(1).monitor, b.seat(1).workspace),
        (MON, 1),
        "the named workspace already carries a monitor, and it wins"
    );
    assert_eq!(
        target_missing(&out),
        None,
        "the output is not even consulted once a workspace answered"
    );
}

#[test]
fn a_rule_aims_at_a_slot_of_its_monitor_and_of_the_primary_when_it_names_none() {
    let mut b = Bench::pair();
    b.outputs(two_outputs());
    b.configure(
        r#"
        [[window-rule]]
        open-on-workspace-slot = 4
        open-on-output = '\\.\DISPLAY2'
        match = { exe-ends-with = "chrome.exe" }

        [[window-rule]]
        open-on-workspace-slot = 3
        match = { exe-ends-with = "notepad.exe" }
        "#,
    );
    let out = b.observe_on(1, chrome(), MON);
    assert!(adopted(&out, 1));
    assert_eq!(target_missing(&out), None);
    assert_eq!((b.seat(1).monitor, b.seat(1).workspace), (MON2, 3), "slot 4 is index 3");

    let out = b.observe_on(2, editor(), MON2);
    assert!(adopted(&out, 2));
    assert_eq!((b.seat(2).monitor, b.seat(2).workspace), (MON, 2), "no monitor: the primary");
}

#[test]
fn a_name_outranks_a_slot_and_a_slot_on_a_missing_monitor_is_stepped_over() {
    let mut b = Bench::pair();
    b.outputs(two_outputs());
    b.name(MON, 1, "web");
    b.configure(
        r#"
        [[window-rule]]
        open-on-workspace = "web"
        open-on-workspace-slot = 7
        match = { exe-ends-with = "chrome.exe" }

        [[window-rule]]
        open-on-workspace-slot = 7
        open-on-output = '\\.\DISPLAY9'
        match = { exe-ends-with = "notepad.exe" }
        "#,
    );
    b.observe_on(1, chrome(), MON);
    assert_eq!((b.seat(1).monitor, b.seat(1).workspace), (MON, 1));

    let out = b.observe_on(2, editor(), MON);
    assert!(adopted(&out, 2));
    assert_eq!(target_missing(&out), Some(r#"open-on-output "\\.\DISPLAY9""#.to_string()));
    assert_eq!((b.seat(2).monitor, b.seat(2).workspace), (MON, 0));
}

#[test]
fn a_slot_past_the_tenth_is_stepped_over_and_the_rule_stands() {
    let text = r#"
        [[window-rule]]
        open-on-workspace-slot = 11
        default-width = "1/2"
        match = { exe-ends-with = "chrome.exe" }
        "#;
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules.len(), 1);
    assert_eq!(cfg.rules[0].properties.slot, None);
    assert_eq!(
        verdicts(text),
        vec![("ignored", "window-rule.open-on-workspace-slot".to_string())]
    );
    let cfg = Config::parse(
        r#"
        [[window-rule]]
        open-on-workspace-slot = 10
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );
    assert_eq!(cfg.rules[0].properties.slot, Some(9));
}

#[test]
fn an_output_no_monitor_answers_to_is_stepped_over_and_escalated() {
    let mut b = Bench::pair();
    b.outputs(two_outputs());
    b.configure(
        r#"
        [[window-rule]]
        open-on-output = '\\.\DISPLAY9'
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );

    let out = b.observe_on(1, chrome(), MON);
    assert!(adopted(&out, 1));
    assert_eq!(
        target_missing(&out),
        Some(r#"open-on-output "\\.\DISPLAY9""#.to_string()),
        "worded exactly as the unanswered-workspace case is"
    );
    assert_eq!((b.seat(1).monitor, b.seat(1).workspace), (MON, 0));
}

const KEY_LEFT: &str = "SAM LC27G7xT H4ZN700188";
const KEY_RIGHT: &str = "SAM LC27G7xT H4ZNB02126";

/// Windows handed the numbers out the other way round: the right monitor (`MON2`) is
/// `DISPLAY1` today, and `MON` is `DISPLAY2`.
fn keyed_outputs() -> Vec<Output> {
    vec![
        Output { name: r"\\.\DISPLAY2".to_string(), id: MON, primary: true, key: Some(KEY_LEFT.into()), label: None },
        Output { name: r"\\.\DISPLAY1".to_string(), id: MON2, primary: false, key: Some(KEY_RIGHT.into()), label: None },
    ]
}

#[test]
fn a_rule_naming_a_monitor_key_lands_on_that_monitor_whatever_its_device_name_is() {
    let mut b = Bench::pair();
    b.outputs(keyed_outputs());
    b.configure(
        r#"
        [[window-rule]]
        open-on-workspace-slot = 9
        open-on-output = ' sam lc27g7xt h4znb02126 '
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );
    let out = b.observe_on(1, chrome(), MON);
    assert!(adopted(&out, 1));
    assert_eq!(target_missing(&out), None);
    assert_eq!((b.seat(1).monitor, b.seat(1).workspace), (MON2, 8), "the key, not DISPLAY2");
}

#[test]
fn an_old_device_name_rule_still_lands_and_an_absent_key_goes_to_the_primary_with_a_diagnostic() {
    let mut b = Bench::pair();
    b.outputs(keyed_outputs());
    b.configure(
        r#"
        [[window-rule]]
        open-on-output = 'DISPLAY1'
        match = { exe-ends-with = "chrome.exe" }

        [[window-rule]]
        open-on-output = 'SAM LC27G7xT NOPE'
        match = { exe-ends-with = "notepad.exe" }
        "#,
    );
    let out = b.observe_on(1, chrome(), MON);
    assert_eq!(target_missing(&out), None);
    assert_eq!(b.seat(1).monitor, MON2, "DISPLAY1 is still a device name");

    let out = b.observe_on(2, editor(), MON);
    assert_eq!(target_missing(&out), Some(r#"open-on-output "SAM LC27G7xT NOPE""#.to_string()));
    assert_eq!(b.seat(2).monitor, MON, "the primary");
}

#[test]
fn a_named_workspace_by_key_is_placed_on_its_monitor() {
    let mut b = Bench::pair();
    b.outputs(keyed_outputs());
    b.configure(WEB);
    let at_ms = b.at();
    b.feed(DomainEvent::Configured {
        config: Box::new(Config::parse(&format!(
            "{WEB}\n[[workspace]]\nname = \"web\"\nslot = 4\nopen-on-output = '{KEY_RIGHT}'\n"
        ))),
        at_ms,
    });
    let out = b.observe(1, chrome());
    assert_eq!(target_missing(&out), None);
    let seat = b.seat(1);
    assert_eq!((seat.monitor, seat.workspace), (MON2, 3));
}

#[test]
fn two_rules_naming_an_output_the_first_in_file_order_wins() {
    let mut b = Bench::pair();
    b.outputs(two_outputs());
    b.configure(
        r#"
        [[window-rule]]
        open-on-output = '\\.\DISPLAY2'
        match = { class-starts-with = "Chrome" }

        [[window-rule]]
        open-on-output = '\\.\DISPLAY1'
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );

    let out = b.observe_on(1, chrome(), MON);
    assert!(adopted(&out, 1));
    assert_eq!((b.seat(1).monitor, b.seat(1).workspace), (MON2, 0));
}

#[test]
fn a_floated_window_whose_rule_names_size_and_position_is_born_at_that_rectangle() {
    let mut b = Bench::pair();
    let text = r#"
        [[window-rule]]
        floating = true
        floating-size = "1200x800"
        floating-position = "100,80"
        match = { class-equals = "MediaPlayerPip" }
        "#;
    b.configure(text);

    // On the first screen, whose work area starts at (0, 0).
    b.observe_on(1, pip_pos(), MON);
    assert_eq!(b.frame(1), Rect::new(100.0, 80.0, 1200.0, 800.0));

    // On the second, relative to *its* work area rather than the desktop's.
    b.observe_on(2, pip_pos(), MON2);
    assert_eq!(b.frame(2), Rect::new(2660.0, 80.0, 1200.0, 800.0));
}

#[test]
fn a_size_alone_keeps_the_windows_own_origin_and_a_position_alone_keeps_its_own_size() {
    // The window's own rectangle, which no rule names either half of.
    let own = observed();

    let mut sized = Bench::new();
    sized.configure(
        r#"
        [[window-rule]]
        floating = true
        floating-size = "1200x800"
        match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    sized.observe_on(1, pip_pos(), MON);
    let f = sized.frame(1);
    assert_eq!((f.w, f.h), (1200.0, 800.0), "the rule's own size");
    assert_eq!((f.x, f.y), (own.x, own.y), "the window's own origin, untouched");

    let mut positioned = Bench::new();
    positioned.configure(
        r#"
        [[window-rule]]
        floating = true
        floating-position = "100,80"
        match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    positioned.observe_on(1, pip_pos(), MON);
    let f = positioned.frame(1);
    assert_eq!((f.x, f.y), (100.0, 80.0), "the rule's own position");
    assert_eq!((f.w, f.h), (own.w, own.h), "the window's own size, untouched");
}

/// Two monitors of different sizes, the second with a work area that does not start at the
/// desktop's origin: the anchors must read the work area of the monitor the window is born on.
fn unequal_pair() -> Bench {
    let second = MonitorDesc {
        id: MON2,
        bounds: Rect::new(2560.0, 0.0, 1920.0, 1080.0),
        work_area: Rect::new(2560.0, 40.0, 1920.0, 1000.0),
        scale: 1.0,
        primary: false,
        key: None,
    };
    Bench::screens(vec![screen(MON, 0.0), second], Rect::new(0.0, 0.0, 4480.0, 1440.0))
}

#[test]
fn every_anchor_counts_inward_from_its_corner_or_centres_along_its_side_of_the_work_area() {
    // The window keeps its own 800x600; the offsets are 16 and 10.
    let (w, h) = (800.0, 600.0);
    for (mon, work) in [(MON, WORK), (MON2, Rect::new(2560.0, 40.0, 1920.0, 1000.0))] {
        let (right, bottom) = (work.x + work.w - w, work.y + work.h - h);
        let (mid_x, mid_y) = (work.x + (work.w - w) / 2.0, work.y + (work.h - h) / 2.0);
        for (word, want) in [
            ("top-left", (work.x + 16.0, work.y + 10.0)),
            ("top-right", (right - 16.0, work.y + 10.0)),
            ("bottom-left", (work.x + 16.0, bottom - 10.0)),
            ("bottom-right", (right - 16.0, bottom - 10.0)),
            // A side counts inward from itself and centres along itself: the other offset
            // has no side to count from.
            ("top", (mid_x, work.y + 10.0)),
            ("bottom", (mid_x, bottom - 10.0)),
            ("left", (work.x + 16.0, mid_y)),
            ("right", (right - 16.0, mid_y)),
        ] {
            let mut b = unequal_pair();
            b.configure(&format!(
                r#"
                [[window-rule]]
                floating = true
                floating-position = "16,10"
                relative-to = "{word}"
                match = {{ class-equals = "MediaPlayerPip" }}
                "#
            ));
            b.observe_on(1, pip_pos(), mon);
            let f = b.frame(1);
            assert_eq!((f.x, f.y, f.w, f.h), (want.0, want.1, w, h), "{word} on {mon:?}");
        }
    }
}

#[test]
fn a_position_with_no_anchor_is_counted_from_the_top_left_as_it_always_was() {
    let mut b = unequal_pair();
    b.configure(
        r#"
        [[window-rule]]
        floating = true
        floating-position = "100,80"
        match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    b.observe_on(1, pip_pos(), MON2);
    assert_eq!(b.frame(1), Rect::new(2660.0, 120.0, 800.0, 600.0));
}

#[test]
fn the_rectangle_is_inert_for_a_rule_that_does_not_float_the_window() {
    let mut b = Bench::new();
    b.configure(
        r#"
        [[window-rule]]
        floating-size = "1200x800"
        floating-position = "100,80"
        match = { exe-ends-with = "chrome.exe" }
        "#,
    );

    let out = b.observe(1, chrome());
    assert!(adopted(&out, 1));
    assert!(b.seated(1), "an ordinary column: the rule never floated it");
    assert!(
        b.floats(MON).is_empty(),
        "the rectangle is a floating-layer property and this window never entered it"
    );
    // The rule still fired and named both properties - it is inert, not silent.
    assert_eq!(
        rule_applied(&out),
        Some((
            r#"executable ends with "chrome.exe""#.to_string(),
            "floating-size, floating-position".to_string()
        ))
    );
}

// A window nobody can name is not caught by a negation: proved at the
// classification seam.

// ------------------------------------------------------------------------- match-any

const TELEGRAMS: &str = r#"
    [[window-rule]]
    exclude = true
    match = { class-equals = "Qt" }
    match-any = [ { exe-ends-with = "Telegram.exe" }, { exe-ends-with = "Telegram Desktop.exe" } ]
"#;

#[test]
fn match_any_needs_one_alternative_and_all_of_match() {
    let cfg = Config::parse(TELEGRAMS);
    assert!(cfg.diagnostics.is_empty());
    let hit = |class, exe| evaluate(&identity(class, exe, "t"), &cfg.rules).exclude;
    assert!(hit("Qt", r"C:\Telegram.exe"));
    assert!(hit("Qt", r"C:\Telegram Desktop.exe"));
    assert!(!hit("Qt", r"C:\Other.exe"), "none of the alternatives");
    assert!(!hit("Other", r"C:\Telegram.exe"), "match must hold too");
    let sentence = evaluate(&identity("Qt", r"C:\Telegram.exe", "t"), &cfg.rules).matched;
    assert_eq!(
        sentence,
        [r#"class equals "Qt" and (executable ends with "Telegram.exe" or executable ends with "Telegram Desktop.exe")"#]
    );
}

#[test]
fn a_broken_match_any_entry_drops_the_rule_and_an_empty_one_is_absent() {
    for bad in [
        r#"match-any = [ { exe-equals = "a", exe-contains = "b" } ]"#,
        r#"match-any = [ { exe-equals = "a" }, { nope = "b" } ]"#,
        r#"match-any = [ { exe-equals = 3 }, { exe-equals = "b" } ]"#,
        r#"match-any = "exe""#,
    ] {
        let text = format!("[[window-rule]]\nexclude = true\n{bad}\n");
        assert!(Config::parse(&text).rules.is_empty(), "{bad}");
        assert!(matches!(verdicts(&text).as_slice(), [("dropped", k)] if k == "window-rule.match-any"), "{bad}");
    }
    let cfg = Config::parse("[[window-rule]]\nexclude = true\nmatch-any = []\n");
    assert_eq!(cfg.rules.len(), 1);
    assert!(evaluate(&identity("a", "b", "c"), &cfg.rules).exclude);
}

#[test]
fn a_single_match_any_entry_is_a_plain_condition() {
    let cfg = Config::parse("[[window-rule]]\nexclude = true\nmatch-any = [ { exe-equals = \"a.exe\" } ]\n");
    assert!(evaluate(&identity("c", "a.exe", "t"), &cfg.rules).exclude);
    assert!(!evaluate(&identity("c", "b.exe", "t"), &cfg.rules).exclude);
}

#[test]
fn a_title_alternative_latches_its_predicates() {
    let cfg = Config::parse(
        "[[window-rule]]\nfloating = true\nmatch-any = [ { title-contains = \"PiP\" }, { class-equals = \"X\" } ]\n",
    );
    let out = evaluate(&identity("c", "e.exe", "my PiP"), &cfg.rules);
    assert_eq!(out.floating, None, "not live");
    assert_eq!(out.titled.floating, Some(true), "latched");
}

// ------------------------------------------------------------------ exceptions

fn eval(cfg: &Config, class: &str, exe: &str, title: &str) -> niriwin::model::rules::Applied {
    niriwin::model::rules::verdict(&cfg.rules, &identity(class, exe, title))
}

const TELEGRAM: &str = r#"
[[window-rule]]
open-on-workspace = "w3"
default-width = "half"
match = { exe-equals = "Telegram.exe" }

[[window-rule.except]]
floating = true
match = { title-equals = "Media viewer" }

[[window-rule.except]]
exclude = true
match = { title-equals = "Settings" }
"#;

#[test]
fn an_exception_wins_over_its_parent_and_inherits_the_rest() {
    let cfg = Config::parse(TELEGRAM);
    assert_eq!(cfg.rules.len(), 1);
    let viewer = eval(&cfg, "c", "Telegram.exe", "Media viewer");
    assert_eq!(viewer.titled.floating, Some(true), "the exception's verdict, latched");
    assert_eq!(viewer.workspace.as_deref(), Some("w3"), "inherited");
    assert!(viewer.width.is_some());
    let chat = eval(&cfg, "c", "Telegram.exe", "Chat");
    assert_eq!(chat.titled.floating, None);
    assert_eq!(chat.workspace.as_deref(), Some("w3"));
    assert_eq!(eval(&cfg, "c", "Other.exe", "Media viewer").workspace, None, "the parent's criteria are required");
}

#[test]
fn dont_manage_in_an_exception_excludes_and_the_first_exception_wins_a_shared_value() {
    let cfg = Config::parse(TELEGRAM);
    assert!(eval(&cfg, "c", "Telegram.exe", "Settings").titled.exclude);
    let two = Config::parse(
        "[[window-rule]]\nmatch = { exe-equals = \"a\" }\n[[window-rule.except]]\nopen-on-workspace = \"one\"\n[[window-rule.except]]\nopen-on-workspace = \"two\"\n",
    );
    assert_eq!(eval(&two, "c", "a", "t").workspace.as_deref(), Some("one"));
}

#[test]
fn a_broken_exception_drops_itself_and_a_broken_parent_drops_its_exceptions() {
    let bad_exc = "[[window-rule]]\nmatch = { exe-equals = \"a\" }\n[[window-rule.except]]\nmatch-any = [ { nope = \"b\" } ]\n[[window-rule.except]]\nexclude = true\n";
    let cfg = Config::parse(bad_exc);
    assert_eq!(cfg.rules[0].exceptions.len(), 1);
    assert!(matches!(verdicts(bad_exc).as_slice(), [("dropped", k)] if k == "window-rule.except.match-any"));
    let bad_parent = "[[window-rule]]\nmatch = { nope = \"a\" }\n[[window-rule.except]]\nexclude = true\n";
    assert!(Config::parse(bad_parent).rules.is_empty());
}

#[test]
fn except_and_name_inside_an_exception_are_ignored_and_the_file_loads() {
    let text = "[[window-rule]]\nmatch = { exe-equals = \"a\" }\n[[window-rule.except]]\nname = \"x\"\nexclude = true\n[[window-rule.except.except]]\nexclude = true\n";
    let cfg = Config::parse(text);
    assert_eq!(cfg.rules[0].exceptions.len(), 1);
    assert_eq!(cfg.rules[0].exceptions[0].name, None);
    assert!(cfg.rules[0].exceptions[0].exceptions.is_empty());
    let named: Vec<_> = verdicts(text).into_iter().map(|(_, k)| k).collect();
    assert!(named.contains(&"window-rule.except.name".to_string()) && named.contains(&"window-rule.except.except".to_string()), "{named:?}");
    assert!(eval(&cfg, "c", "a", "t").exclude);
}

#[test]
fn both_any_of_lists_are_required_and_the_diagnostic_prints_the_flattened_criteria() {
    let cfg = Config::parse(
        "[[window-rule]]\nmatch-any = [ { exe-equals = \"a\" }, { exe-equals = \"b\" } ]\n[[window-rule.except]]\nexclude = true\nmatch-any = [ { class-equals = \"x\" }, { class-equals = \"y\" } ]\n",
    );
    assert!(eval(&cfg, "y", "b", "t").exclude);
    assert!(!eval(&cfg, "z", "b", "t").exclude);
    assert!(!eval(&cfg, "y", "c", "t").exclude);
    let said = eval(&cfg, "y", "b", "t").matched;
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("class equals \"x\" or class equals \"y\"") && said[0].contains("executable equals \"a\" or"), "{said:?}");
}

#[test]
fn copy_as_toml_round_trips_exceptions() {
    let text = "[[window-rule]]\nname = \"Telegram\"\nopen-on-workspace = \"w3\"\nmatch-any = [ { exe-equals = \"a\" }, { exe-equals = \"b\" } ]\n\n[[window-rule.except]]\nfloating = true\nmatch = { title-equals = \"Media viewer\" }\nmatch-any = [ { class-equals = \"x\" }, { class-equals = \"y\" } ]\n\n[[window-rule.except]]\nexclude = true\n";
    let cfg = Config::parse(text);
    let out = niriwin::model::rule_editor::rules_toml(&cfg);
    assert_eq!(Config::parse(&out).rules, cfg.rules, "{out}");
    assert_eq!(niriwin::model::rule_editor::rules_toml(&Config::parse(&out)), out);
    assert!(out.contains("[[window-rule.except]]"));
}

#[test]
fn a_title_exception_latches_while_its_untitled_parent_stays_live() {
    let cfg = Config::parse(
        "[[window-rule]]\nfloating = false\nmatch = { exe-equals = \"a\" }\n[[window-rule.except]]\nfloating = true\nmatch = { title-equals = \"PiP\" }\n",
    );
    let out = eval(&cfg, "c", "a", "PiP");
    assert_eq!(out.floating, Some(false), "parent live");
    assert_eq!(out.titled.floating, Some(true), "exception latched");
}

/// The workspace is switched away before the window took the rule's size: parked by that
/// smaller size, the rest of it stood on the desktop.
#[test]
fn a_float_a_rule_makes_smaller_parks_off_the_desktop_at_its_own_size() {
    let mut b = Bench::pair();
    b.configure(
        r#"
        [[window-rule]]
        floating = true
        floating-size = "300x200"
        match = { class-equals = "MediaPlayerPip" }
        "#,
    );
    b.observe_on(1, pip_pos(), MON);
    let out = b.verb(Action::FocusWorkspace(1));
    let target = out.iter().rev().find_map(|i| match i {
        PlacementIntent::Batch(batch) => batch.entries().iter().find(|e| e.id == WindowId(1)).map(|e| e.target),
        _ => None,
    });
    let Some(Target::MoveOnly { x, y }) = target else {
        panic!("a float of a hidden workspace must be parked, got {target:?}");
    };
    let r = Rect::new(x, y, observed().w, observed().h);
    assert!(!r.intersects(&BOTH), "parked at {r:?}, on {BOTH:?}");
}
