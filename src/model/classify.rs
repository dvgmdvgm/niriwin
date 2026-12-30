//! **Classifying a window: one call.**
//!
//! Four steps used to be the caller's to sequence by memory - evaluate the rules,
//! observe the attributes through the predicates, resolve the names the rules left
//! behind, apply the change - and a caller could perform three of them and think it
//! done. [`classify`] performs the first three; what comes back is a decision the
//! fourth step reads, and there is nothing left for a caller to remember.
//!
//! The two predicate interfaces - selection and placement - are untouched by this
//! module and become internal to it: nothing outside calls [`Intake::observe`] any
//! more, and nothing outside pairs it with [`rules::evaluate`] by hand.
//!
//! **The directory holds config types, and never a second model type beside
//! [`Workspaces`].** A named workspace resolves against `Workspaces` - the module's one
//! live model type - a named column against config's `[[column]]` list, and a named
//! output against config's own `Output` list: two config types beside the one model
//! type, and neither drags the layout's state along (`niriwin-rules/01`). A second
//! *model* type here would mean the call is really the layout in disguise, and the
//! ticket says so in as many words: needing one is a decision record, not a parameter.

use crate::model::attrs::WindowAttrs;
use crate::model::config::{self, NamedColumn, Output};
use crate::model::ids::{MonitorId, WindowId};
use crate::model::intents::Diagnostic;
use crate::model::predicate::{Intake, IntakeChange};
use crate::model::rules::{self, Applied, Rule};
use crate::model::workspace::Workspaces;

/// **The names a rule may point at, and the whole of what resolving one needs.**
/// `pub(crate)`, and only because [`Workspaces`] is: the directory is a model type held
/// by reference, not a value the shell ever builds.
pub(crate) struct Directory<'a> {
    /// So `open-on-workspace` resolves to a place - a monitor *and* an index, because
    /// named workspaces are dealt out per monitor. Also what `open-on-output` resolves
    /// an *index* against, once the monitor itself is found: a rule naming only a
    /// monitor is born on that monitor's active workspace.
    pub workspaces: &'a Workspaces,
    /// So `open-in-column` resolves to the declaration config made. Only half the
    /// resolution: whether a column of the name is *standing* is answered later, on the
    /// target workspace, and "it is not" is the ordinary first window of the day.
    pub columns: &'a [NamedColumn],
    /// So `open-on-output` resolves to a monitor, by the device name the shell
    /// enumerates - the same list `[[workspace]] open-on-output` resolves against
    /// (`config::place_workspaces`), and the same case-insensitive match
    /// (`config::matches_output`).
    pub outputs: &'a [Output],
}

/// One window, classified: what the rules said, what changed about it, where its
/// seeding names pointed, and what the resolution owed.
#[derive(Clone, Debug)]
pub struct Classified {
    pub id: WindowId,
    /// The window's executable, carried from the attributes so the applying step does
    /// not receive them a second time. One read: the seat's reality check and the
    /// managed record are the same string.
    pub exe: Option<String>,
    /// The rule set's verdict, unresolved names included - the predicate properties are
    /// already spent inside [`Intake::observe`], the seeding ones are read below.
    pub caught: Applied,
    /// `Some` only when the verdict differs from the previous observation.
    pub change: Option<IntakeChange>,
    /// `open-on-workspace`, resolved.
    pub workspace: Option<(MonitorId, usize)>,
    /// `open-in-column`, resolved to the declaration the name points at.
    pub column: Option<NamedColumn>,
    /// What the resolution owed: a name nobody answers to is stepped over and said out
    /// loud. Handed to the caller rather than emitted here, because the caller knows the
    /// one thing that silences it - a seat, which does not consult the rules at all.
    pub said: Vec<Diagnostic>,
}

impl Classified {
    /// **The user's own float/unfloat gesture**, which is not a rule's doing: no rule
    /// spoke, so no name was named and nothing is owed. The one construction of a
    /// decision that did not come from [`classify`].
    pub fn gesture(id: WindowId, exe: Option<String>, change: IntakeChange) -> Classified {
        Classified {
            id,
            exe,
            caught: Applied::default(),
            change: Some(change),
            workspace: None,
            column: None,
            said: Vec::new(),
        }
    }
}

/// **One name, resolved - and the only place the missing-target diagnostic is worded.**
///
/// A name nobody answers to is *stepped over*: not obeyed by inventing the target (a
/// name comes from config and from nowhere else) and not refused either. The window is
/// born by the ordinary rules and the file's mistake is escalated, because it is
/// invisible to the eye and its cause is static.
fn resolve<T>(
    key: &str,
    name: Option<&String>,
    look: impl FnOnce(&str) -> Option<T>,
    said: &mut Vec<Diagnostic>,
) -> Option<T> {
    let name = name?;
    let found = look(name);
    if found.is_none() {
        said.push(Diagnostic::RuleTargetMissing {
            target: format!("{key} \"{name}\""),
        });
    }
    found
}

/// **The one call.** Attributes, rules, directory and the time in; a decision and its
/// diagnostics out.
pub(crate) fn classify(
    intake: &mut Intake,
    attrs: &WindowAttrs,
    rules: &[Rule],
    dir: Directory<'_>,
    at_ms: u64,
) -> Classified {
    // **Re-read on every event and every rescan**, never cached: the whole point of a
    // predicate property is that the window that went fullscreen keeps obeying it.
    let mut caught = rules::evaluate(&attrs.identity, rules);
    // Except what a title rule said: taken in the window's first seconds, then held (`Intake::latch`).
    let held = intake.latch(attrs.id, caught.titled, at_ms);
    // A title rule's layer is latched only when it stands before every live one (`evaluate`), so it comes first.
    caught.floating = held.floating.or(caught.floating);
    caught.fold(held);
    let change = intake.observe(attrs, at_ms, &caught);
    let mut said = Vec::new();
    // `open-on-workspace` outranks `open-on-output` outright: a named workspace already
    // carries a monitor, so the output is not even consulted when a workspace was
    // named - which is also why naming both never owes a diagnostic for the output.
    let workspace = if caught.workspace.is_some() {
        resolve(
            "open-on-workspace",
            caught.workspace.as_ref(),
            |n| dir.workspaces.named(n),
            &mut said,
        )
    } else {
        // A slot lands on the monitor the output names, the primary when it names none -
        // the same default `[[workspace]]` has. Without a slot the output alone answers
        // with that monitor's active workspace.
        let slot = caught.slot;
        match (slot, caught.output.as_ref()) {
            (Some(s), None) => dir
                .outputs
                .iter()
                .find(|o| o.primary)
                .or_else(|| dir.outputs.first())
                .map(|o| (o.id, s)),
            _ => resolve(
                "open-on-output",
                caught.output.as_ref(),
                |n| {
                    dir.outputs
                        .iter()
                        .find(|o| config::matches_output(o, n))
                        .map(|o| (o.id, slot.unwrap_or_else(|| dir.workspaces.active_index(o.id))))
                },
                &mut said,
            ),
        }
    };
    // Case-insensitively, exactly as a workspace name and a monitor name resolve: all
    // three were typed by the same person into the same file.
    let column = resolve(
        "open-in-column",
        caught.column.as_ref(),
        |n| {
            dir.columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(n))
                .cloned()
        },
        &mut said,
    );
    Classified {
        id: attrs.id,
        exe: attrs.identity.exe.clone(),
        caught,
        change,
        workspace,
        column,
        said,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::attrs::{Identity, WS_CAPTION, WS_THICKFRAME};
    use crate::model::config::Config;
    use crate::model::predicate::{Placement, RefusalReason};
    use crate::model::rules::Properties;

    const MON: MonitorId = MonitorId(1);

    /// An ordinary managed window: the tiers say yes about it, so whatever else is
    /// asserted is the rules' doing and not the predicate's.
    fn window(id: u64, identity: Identity) -> WindowAttrs {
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

    fn identity(class: &str, exe: &str, title: &str) -> Identity {
        Identity {
            class: Some(class.to_string()),
            exe: Some(exe.to_string()),
            title: Some(title.to_string()),
        }
    }

    fn chrome() -> Identity {
        identity("Chrome_WidgetWin_1", r"C:\Chrome\chrome.exe", "Inbox")
    }

    /// No layout anywhere: an empty directory is a desk where no name answers.
    fn nowhere() -> Workspaces {
        Workspaces::new()
    }

    fn rules(toml: &str) -> Config {
        Config::parse(toml)
    }

    fn targets(said: &[Diagnostic]) -> Vec<String> {
        said.iter()
            .filter_map(|d| match d {
                Diagnostic::RuleTargetMissing { target } => Some(target.clone()),
                _ => None,
            })
            .collect()
    }

    const WEB: &str = r#"
        [[window-rule]]
        open-on-workspace = "web"
        open-in-column = "work"
        match = { exe-ends-with = "chrome.exe" }
        "#;

    #[test]
    fn one_call_answers_the_verdict_the_names_and_what_they_owe() {
        // Four steps, one call: the rules were evaluated, the predicates ran, and both
        // names were resolved - here against a desk where neither answers.
        let cfg = rules(WEB);
        let mut intake = Intake::new(64);
        let dir = Directory {
            workspaces: &nowhere(),
            columns: &cfg.columns,
            outputs: &[],
};
        let seen = classify(&mut intake, &window(1, chrome()), &cfg.rules, dir, 0);

        assert_eq!(seen.id, WindowId(1));
        assert_eq!(seen.exe.as_deref(), Some(r"C:\Chrome\chrome.exe"));
        assert_eq!(seen.change, Some(IntakeChange::Adopted(Placement::Column)));
        assert_eq!(seen.workspace, None);
        assert_eq!(seen.column, None);
        // The wording, from the one place that words it, in the order the names are read.
        assert_eq!(
            targets(&seen.said),
            vec![
                "open-on-workspace \"web\"".to_string(),
                "open-in-column \"work\"".to_string()
            ]
        );
    }

    #[test]
    fn a_name_that_answers_resolves_and_owes_nothing() {
        let cfg = rules(&format!("{WEB}\n[[column]]\nname = \"work\"\n"));
        let mut ws = Workspaces::new();
        ws.ensure(MON, 1).name = Some("web".to_string());
        let mut intake = Intake::new(64);
        let seen = classify(
            &mut intake,
            &window(1, chrome()),
            &cfg.rules,
            Directory {
                workspaces: &ws,
                columns: &cfg.columns,
                outputs: &[],
},
            0,
        );
        // A place, not a number: the name outranks the active-monitor step whole.
        assert_eq!(seen.workspace, Some((MON, 1)));
        assert_eq!(seen.column.map(|c| c.name), Some("work".to_string()));
        assert_eq!(targets(&seen.said), Vec::<String>::new());
    }

    #[test]
    fn the_rules_are_re_evaluated_on_every_call_and_never_cached() {
        // A rule that starts matching a window already managed releases it, and one
        // that stops matching adopts it back - through the same door every other change
        // of verdict comes through.
        let excluding = vec![Rule {
            criteria: vec![rules::criterion("exe-ends-with", "chrome.exe").unwrap()],
            properties: Properties {
                exclude: true,
                ..Properties::default()
            },
            ..Rule::default()
        }];
        let mut intake = Intake::new(64);
        let w = window(1, chrome());
        let desk = nowhere();
        let empty = || Directory {
            workspaces: &desk,
            columns: &[],
            outputs: &[],
};

        assert_eq!(
            classify(&mut intake, &w, &[], empty(), 0).change,
            Some(IntakeChange::Adopted(Placement::Column))
        );
        // Nothing changed: the predicates ran again in full and said the same thing.
        assert_eq!(classify(&mut intake, &w, &[], empty(), 1).change, None);
        assert_eq!(
            classify(&mut intake, &w, &excluding, empty(), 2).change,
            Some(IntakeChange::Released(RefusalReason::ExcludedByRule))
        );
        assert_eq!(
            classify(&mut intake, &w, &[], empty(), 3).change,
            Some(IntakeChange::Adopted(Placement::Column))
        );

        // The window goes fullscreen and loses the frame that made it tileable. The
        // predicate would now send it to the floating layer; the rule still refuses it,
        // because a predicate property is re-run in full rather than remembered.
        let mut naked = w.clone();
        naked.style = WS_CAPTION;
        assert_eq!(
            classify(&mut intake, &naked, &excluding, empty(), 4).change,
            Some(IntakeChange::Released(RefusalReason::ExcludedByRule))
        );
        // The verdict did not change, so nothing is said twice - only the *recording* is
        // deduplicated, and the predicates ran in full both times.
        assert_eq!(classify(&mut intake, &naked, &excluding, empty(), 5).change, None);
    }

    #[test]
    fn a_title_rule_decides_the_layer_once_and_holds_it_until_the_window_closes() {
        let cfg = rules(
            r#"
            [[window-rule]]
            floating = true
            match = { title-contains = "Picture-in-picture" }
            [[window-rule]]
            exclude = true
            match = { title-contains = "Private" }
            "#,
        );
        let mut intake = Intake::new(64);
        let desk = nowhere();
        let dir = || Directory { workspaces: &desk, columns: &[], outputs: &[] };
        let titled = |id, t: &str| window(id, identity("Chrome_WidgetWin_1", r"C:\Chrome\chrome.exe", t));
        let mut seen = |id, t: &str, at| classify(&mut intake, &titled(id, t), &cfg.rules, dir(), at).change;
        // Born under another title, it is a column until the title matches - then it floats.
        assert_eq!(seen(1, "New tab", 0), Some(IntakeChange::Adopted(Placement::Column)));
        assert_eq!(seen(1, "Picture-in-picture", 1), Some(IntakeChange::Replaced { from: Placement::Column, to: Placement::Floating }));
        // The title churns on; the layer stays.
        assert_eq!(seen(1, "Inbox", 2), None);
        // `exclude` holds the same way.
        assert_eq!(seen(2, "Private browsing", 3), Some(IntakeChange::Refused(RefusalReason::ExcludedByRule)));
        assert_eq!(seen(2, "Inbox", 4), None);
        // Closed: a new window under the same handle starts clean.
        intake.forget(WindowId(2));
        let mut seen = |id, t: &str, at| classify(&mut intake, &titled(id, t), &cfg.rules, dir(), at).change;
        assert_eq!(seen(2, "Inbox", 5), Some(IntakeChange::Adopted(Placement::Column)));
        // A late title is caught within the window's first 3 s (Windows Terminal renames
        // itself a second in); a tab switched to later moves nothing.
        assert_eq!(seen(3, "Inbox", 1_000), Some(IntakeChange::Adopted(Placement::Column)));
        assert_eq!(seen(3, "Picture-in-picture", 3_000), Some(IntakeChange::Replaced { from: Placement::Column, to: Placement::Floating }));
        assert_eq!(seen(4, "Inbox", 10_000), Some(IntakeChange::Adopted(Placement::Column)));
        assert_eq!(seen(4, "Picture-in-picture", 13_001), None);
    }

    #[test]
    fn a_title_alternative_in_match_any_is_latched_like_a_title_rule() {
        let cfg = rules(
            r#"
            [[window-rule]]
            floating = true
            match-any = [ { title-contains = "Picture-in-picture" }, { class-equals = "Nope" } ]
            "#,
        );
        let mut intake = Intake::new(64);
        let desk = nowhere();
        let dir = || Directory { workspaces: &desk, columns: &[], outputs: &[] };
        let titled = |t: &str| window(1, identity("Chrome_WidgetWin_1", r"C:\Chrome\chrome.exe", t));
        let mut seen = |t: &str, at| classify(&mut intake, &titled(t), &cfg.rules, dir(), at).change;
        assert_eq!(seen("New tab", 0), Some(IntakeChange::Adopted(Placement::Column)));
        assert_eq!(seen("Picture-in-picture", 1), Some(IntakeChange::Replaced { from: Placement::Column, to: Placement::Floating }));
        assert_eq!(seen("Inbox", 2), None);
    }

    #[test]
    fn a_title_exception_is_latched_while_its_parent_with_no_title_stays_live() {
        let cfg = rules(
            r#"
            [[window-rule]]
            match = { exe-ends-with = "chrome.exe" }
            [[window-rule.except]]
            floating = true
            match = { title-contains = "Picture-in-picture" }
            "#,
        );
        let flat = rules::flatten(&cfg.rules);
        let mut intake = Intake::new(64);
        let desk = nowhere();
        let dir = || Directory { workspaces: &desk, columns: &[], outputs: &[] };
        let titled = |t: &str| window(1, identity("Chrome_WidgetWin_1", r"C:\Chrome\chrome.exe", t));
        let mut seen = |t: &str, at| classify(&mut intake, &titled(t), &flat, dir(), at).change;
        assert_eq!(seen("New tab", 0), Some(IntakeChange::Adopted(Placement::Column)));
        assert_eq!(seen("Picture-in-picture", 1), Some(IntakeChange::Replaced { from: Placement::Column, to: Placement::Floating }));
        assert_eq!(seen("Inbox", 2), None, "held");
    }

    #[test]
    fn the_layer_is_the_first_rules_in_file_order_whether_or_not_it_reads_a_title() {
        // Rusta: the program tiles, its settings window floats - an exception stands before its parent.
        let exception = |own: &str| format!("[[window-rule]]\nfloating = false\nmatch = {{ exe-ends-with = \"rusta.exe\" }}\n[[window-rule.except]]\n{own}\nmatch = {{ title-contains = \"Settings\" }}\n");
        let after = "[[window-rule]]\nfloating = false\nmatch = { exe-ends-with = \"rusta.exe\" }\n[[window-rule]]\nfloating = true\nmatch = { title-contains = \"Settings\" }\n";
        let desk = nowhere();
        for (toml, want) in [
            (exception("floating = true"), Placement::Floating),
            (exception("floating = true\nsticky = true"), Placement::Floating),
            (after.to_string(), Placement::Column),
        ] {
            let flat = rules::flatten(&rules(&toml).rules);
            let mut intake = Intake::new(64);
            let mut seen = |t: &str, at| {
                let dir = Directory { workspaces: &desk, columns: &[], outputs: &[] };
                classify(&mut intake, &window(1, identity("Zed::Window", r"C:\rusta.exe", t)), &flat, dir, at).change
            };
            assert_eq!(seen("Settings", 0), Some(IntakeChange::Adopted(want)), "{toml}");
            assert_eq!(seen("Rusta", 1), None, "held: {toml}");
        }
    }

    #[test]
    fn inhibit_binds_reaches_a_window_the_same_rule_set_refuses_to_manage() {
        // The case the pair was written for: a full-screen game that is not tiled at all
        // and still wants its own `Alt+Left`. A property that only worked on managed
        // windows would be silent exactly where it is needed.
        let cfg = rules(
            r#"
            [[window-rule]]
            exclude = true
            match = { exe-ends-with = "chrome.exe" }

            [[window-rule]]
            inhibit-binds = true
            match = { exe-ends-with = "chrome.exe" }
            "#,
        );
        let mut intake = Intake::new(64);
        let seen = classify(
            &mut intake,
            &window(1, chrome()),
            &cfg.rules,
            Directory {
                workspaces: &nowhere(),
                columns: &cfg.columns,
                outputs: &[],
},
            0,
        );
        assert_eq!(
            seen.change,
            Some(IntakeChange::Refused(RefusalReason::ExcludedByRule))
        );
        assert!(intake.inhibits_binds(WindowId(1)));
        // Two rules caught it, and the line names both properties in one breath.
        assert_eq!(
            seen.caught.diagnostic().map(|(_, applied)| applied),
            Some("exclude, inhibit-binds".to_string())
        );
    }

    #[test]
    fn a_window_nobody_can_name_is_not_caught_by_a_negation() {
        // A rule written as "everything that is not the launcher". The window whose
        // executable could not be read is refused by the ordinary tiers, never by this.
        let cfg = rules(
            r#"
            [[window-rule]]
            exclude = true
            match = { exe-not-ends-with = "launcher.exe" }
            "#,
        );
        let mut intake = Intake::new(64);
        let seen = classify(
            &mut intake,
            &window(1, Identity::default()),
            &cfg.rules,
            Directory {
                workspaces: &nowhere(),
                columns: &cfg.columns,
                outputs: &[],
},
            0,
        );
        assert!(seen.caught.matched.is_empty(), "no rule spoke about it");
        assert_eq!(seen.change, Some(IntakeChange::Adopted(Placement::Column)));
    }
}
