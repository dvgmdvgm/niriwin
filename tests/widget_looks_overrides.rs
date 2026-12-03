//! **A widget overrides tokens of its own** (widget-looks ticket 04, seam 1): the resolved look is
//! preset -> shell tokens -> widget overrides; a hand-written override that names an unknown or
//! non-overridable token is a file error; the writer is sparse.

use niriwin::model::bar_style::{ActiveMark, Font};
use niriwin::model::bar_widgets::look_of;
use niriwin::model::config::Config;
use niriwin::model::shell_config::{self, Side};

const FILE: &str = r#"
[shell]
kind = "custom"
[shell.left]
state = "band"
widgets = [
  { kind = "workspaces", zone = "left", look = { active = "underline", font = "mono" } },
  { kind = "workspaces", zone = "right" },
]
"#;

fn left(cfg: &Config) -> Vec<niriwin::model::bar_widgets::Widget> {
    cfg.shell_settings().edge(Side::Left).widgets.clone()
}

#[test]
fn an_override_changes_only_its_widget() {
    let cfg = Config::parse(FILE);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let (shell, ws) = (cfg.shell_settings().tokens, left(&cfg));
    assert_eq!(shell.active, ActiveMark::Fill, "preset A");
    let (own, plain) = (look_of(&shell, &ws[0]), look_of(&shell, &ws[1]));
    assert_eq!((own.active, own.font), (ActiveMark::Underline, Font::Mono));
    assert_eq!(plain, shell, "a widget without overrides draws the shell's look");
}

#[test]
fn a_shell_token_change_reaches_every_widget_that_does_not_override_it() {
    let cfg = Config::parse(&format!("{FILE}\n[bar]\nactive = \"stripe\"\nfont-size = 14\n"));
    let (shell, ws) = (cfg.shell_settings().tokens, left(&cfg));
    assert_eq!(look_of(&shell, &ws[1]).active, ActiveMark::Stripe);
    assert_eq!(look_of(&shell, &ws[0]).active, ActiveMark::Underline, "its own wins");
    assert_eq!(look_of(&shell, &ws[0]).font_size, 14, "what it does not override follows the shell");
}

#[test]
fn an_unknown_or_non_overridable_token_is_a_file_error_naming_widget_and_token() {
    for bad in ["colour", "shape", "opacity", "background"] {
        let cfg = Config::parse(&format!(
            "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nwidgets = [ {{ kind = \"clock\", zone = \"left\" }}, {{ kind = \"clock\", zone = \"right\", look = {{ {bad} = 1 }} }} ]\n"
        ));
        let said: Vec<String> = cfg.diagnostics.iter().map(|d| format!("{d:?}")).collect();
        assert!(said.iter().any(|d| d.contains("widgets[1].look.") && d.contains(bad)), "{bad}: {said:?}");
        assert!(cfg.shell_settings().edge(Side::Top).widgets[1].look.is_empty(), "{bad} is not applied");
    }
}

#[test]
fn a_bad_value_for_an_overridable_token_is_a_file_error_too() {
    let cfg = Config::parse("[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nwidgets = [ { kind = \"clock\", look = { active = \"wiggly\" } } ]\n");
    assert!(!cfg.diagnostics.is_empty());
}

#[test]
fn overrides_survive_a_write_and_read_and_a_token_equal_to_the_shells_is_not_written() {
    let mut cfg = Config::parse(FILE);
    let text = shell_config::resolved_value(&cfg, "shell.left.widgets").unwrap();
    assert!(text.contains("look = { active = \"underline\", font = \"mono\" }"), "{text}");
    assert_eq!(text.matches("look").count(), 1, "the untouched widget writes none");
    // The shell now underlines too: the override of `active` equals it and is not written.
    let mut shell = cfg.bar_style.clone();
    shell.active = ActiveMark::Underline;
    cfg.bar_style = shell;
    let sparse = shell_config::resolved_value(&cfg, "shell.left.widgets").unwrap();
    assert!(sparse.contains("look = { font = \"mono\" }"), "{sparse}");
    // Round trip through the edit door.
    let mut back = Config::parse("[shell]\nkind = \"custom\"\n[shell.left]\nstate = \"band\"\n");
    assert!(shell_config::edit(&mut back, "shell.left.widgets", &text));
    assert_eq!(left(&back), left(&Config::parse(FILE)));
}
