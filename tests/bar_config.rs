//! **`[bar]` in the file** (ADR 0008): the preset, its tokens, the widget list - read, edited
//! through the configurator's one door, and written back surgically.

use niriwin::model::bar_style::{self, Preset, Shape, Theme, Tint};
use niriwin::model::bar_widgets::{self, Button, Kind, Widget, Zone};
use niriwin::model::config::Config;
use niriwin::model::intents::Diagnostic;
use niriwin::model::settings::{self, Value};

fn ignored(cfg: &Config) -> Vec<String> {
    cfg.diagnostics
        .iter()
        .filter_map(|d| match d {
            Diagnostic::ConfigIgnored { key } => Some(key.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_file_without_bar_keys_draws_the_bar_as_it_was() {
    let cfg = Config::parse("");
    assert_eq!(cfg.bar_preset, Preset::Amber);
    assert_eq!(cfg.bar_style, bar_style::preset(Preset::Amber, Theme::Dark));
    assert_eq!(cfg.top_height(), 32.0);
    assert_eq!(cfg.bar_widgets, None);
    assert_eq!(cfg.widgets(), bar_widgets::default_widgets(Config::default().shelf.button));
}

#[test]
fn a_preset_gives_its_tokens_and_height_and_a_token_beside_it_wins_wherever_it_stands() {
    let cfg = Config::parse("[bar]\nradius = 3\npreset = \"amber\"\nshape = \"islands\"\naccent = \"#112233\"\n");
    assert_eq!(cfg.bar_preset, Preset::Amber);
    assert_eq!(cfg.top_height(), 32.0);
    assert_eq!(cfg.bar_style.shape, Shape::Islands);
    assert_eq!(cfg.bar_style.radius, 3, "written before the preset, still overrides it");
    assert_eq!(cfg.bar_style.accent, Tint::Rgb(0x11_22_33));
    assert!(ignored(&cfg).is_empty(), "{:?}", ignored(&cfg));

    let cfg = Config::parse("[bar]\npreset = \"A\"\nheight = 40\n");
    assert_eq!(cfg.bar_preset, Preset::Amber);
    assert_eq!(cfg.top_height(), 40.0, "an explicit height beats the board's");
}

#[test]
fn a_bad_token_or_preset_is_named_and_the_rest_stands() {
    let cfg = Config::parse("[bar]\npreset = \"islands\"\nshape = \"hexagon\"\nopacity = 7\nhairline = false\nsparkle = 1\n");
    assert_eq!(cfg.bar_preset, Preset::Amber);
    assert!(!cfg.bar_style.hairline);
    let mut bad = ignored(&cfg);
    bad.sort();
    assert_eq!(bad, vec!["bar.opacity", "bar.preset", "bar.shape", "bar.sparkle"]);
}

#[test]
fn widgets_are_read_in_order_with_their_clicks() {
    let cfg = Config::parse(
        r#"[bar]
widgets = [
  { kind = "clock", zone = "right", right = "toggle-overview", wheel-up = "focus-workspace 2" },
  { kind = "workspaces", zone = "left" },
  { kind = "custom", zone = "center", label = "Term", command = "wt.exe" },
  { kind = "teapot" },
]
"#,
    );
    let w = cfg.widgets();
    assert_eq!(w.iter().map(|w| w.kind).collect::<Vec<_>>(), vec![Kind::Clock, Kind::Workspaces, Kind::Custom]);
    assert_eq!(w[0].action(Button::Right).map(|a| a.as_str()), Some("toggle-overview"));
    assert_eq!(w[0].action(Button::WheelUp).map(|a| a.as_str()), Some("focus-workspace"));
    assert_eq!(w[2].command, "wt.exe");
    assert_eq!(ignored(&cfg), vec!["bar.widgets[3].kind"]);
}

#[test]
fn widgets_may_also_be_written_as_tables() {
    let cfg = Config::parse("[[bar.widgets]]\nkind = \"power\"\nzone = \"left\"\n");
    assert_eq!(cfg.widgets(), vec![Widget::new(Kind::Power, Zone::Left)]);
}

fn edited(text: &str, edits: &[(&str, Value)]) -> (Config, String) {
    let mut cfg = Config::parse(text);
    for (id, v) in edits {
        assert!(settings::edit(&mut cfg, id, v), "{id} refused {v:?}");
    }
    let out = settings::save(&cfg, text).expect("the file parses");
    (cfg, out)
}

#[test]
fn choosing_a_preset_resets_every_token_and_saves_only_what_differs_from_the_board() {
    let (cfg, out) = edited(
        "# mine\n[bar]\nradius = 2\n",
        &[("bar.preset", Value::Chosen("amber")), ("bar.gap", Value::Text("9".into()))],
    );
    assert_eq!(cfg.bar_style.radius, 0, "the preset reset the token the file had");
    assert!(out.starts_with("# mine\n"), "{out}");
    let back = Config::parse(&out);
    assert_eq!(back.bar_preset, Preset::Amber);
    assert_eq!(back.bar_style, cfg.bar_style);
    assert_eq!(back.top_height(), 32.0);
    assert!(out.contains("gap = 9"), "{out}");
    assert!(!out.contains("shadow"), "a token equal to the board's is not written: {out}");
}

#[test]
fn a_widget_list_edit_is_saved_whole_and_reads_back() {
    let mut list = bar_widgets::board_layout(Preset::Amber);
    list[0].on[Button::Middle as usize] = Some(niriwin::model::actions::Action::ToggleOverview);
    let (cfg, out) = edited("[bar]\nenabled = true\n", &[("bar.widgets", Value::Widgets(list.clone()))]);
    assert_eq!(cfg.widgets(), list);
    // The list is written edge by edge (`[bar]` is an old section): the edges say it again.
    let placed: Vec<_> = Config::parse(&out).shell_settings().edges.iter().flat_map(|e| e.widgets.clone()).collect();
    assert_eq!(placed, list, "{out}");
    // Back to the plain bar removes nothing by hand: it writes the plain list.
    let (cfg, _) = edited(&out, &[(settings::BAR_DEFAULT_LAYOUT, Value::Pressed)]);
    assert_eq!(cfg.bar_widgets, None);
}

#[test]
fn the_boards_layout_button_writes_the_presets_arrangement() {
    let (cfg, _) = edited("", &[("bar.preset", Value::Chosen("A")), (settings::BAR_BOARD_LAYOUT, Value::Pressed)]);
    assert_eq!(cfg.widgets(), bar_widgets::board_layout(Preset::Amber));
}

#[test]
fn an_untouched_file_is_not_rewritten_by_the_bar() {
    let text = "[shell.tokens]\npreset = \"amber\"\nfont-size = 11\n";
    let cfg = Config::parse(text);
    assert_eq!(settings::save(&cfg, text).as_deref(), Some(text));
    // The old `[bar]` is saved as `[shell.tokens]`, and then left alone.
    let old = "[bar]\npreset = \"amber\"\nfont-size = 11\n";
    let out = settings::save(&Config::parse(old), old).unwrap();
    assert!(out.contains("[shell.tokens]") && !out.contains("[bar]"), "{out}");
    assert_eq!(Config::parse(&out).bar_style, cfg.bar_style);
    assert_eq!(settings::save(&Config::parse(&out), &out).as_deref(), Some(&*out));
}

#[test]
fn every_bar_key_is_read_by_the_file_and_has_a_settings_row() {
    for id in settings::bar_keys() {
        assert!(settings::kind_of(&id).is_some(), "{id} has no kind");
        let entry = settings::entries().iter().find(|e| e.id == id);
        assert!(entry.is_some(), "{id} has no configurator row");
        let name = id.strip_prefix("bar.").unwrap();
        let cfg = Config::default();
        let spelled = settings::value_of(&cfg, &id).expect("a value").spelled();
        let text = format!("[bar]\n{name} = {spelled}\n");
        let read = Config::parse(&text);
        assert!(ignored(&read).is_empty(), "{id}: the file refuses its own spelling `{spelled}`: {:?}", ignored(&read));
    }
}

#[test]
fn the_top_edges_thickness_is_its_own_or_the_presets_whole_logical_pixels() {
    let mut cfg = Config::default();
    cfg.shell_file.thickness[0] = Some(40.0);
    assert_eq!(cfg.shell_settings().top_thickness(), 40);
    cfg.shell_file.thickness[0] = None;
    assert_eq!(cfg.shell_settings().top_thickness(), bar_style::preset_height(cfg.bar_preset) as u32);
}
