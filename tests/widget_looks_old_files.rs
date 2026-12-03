//! **Old files draw as today** (widget-looks ticket 01, characterisation): for each file shape the
//! owner has today, the resolved shell - edge states and thicknesses, widgets per edge and zone,
//! style tokens - is pinned in a text next to the file.
//! Later tickets change the model under it; this must not move. `NIRIWIN_BLESS=1` rewrites the texts.

use std::fmt::Write;
use std::path::PathBuf;

use niriwin::model::bar_style::TOKENS;
use niriwin::model::bar_widgets::ZONES;
use niriwin::model::config::Config;
use niriwin::model::shell_config::SIDES;

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/widget_looks")
}

fn describe(text: &str) -> String {
    let cfg = Config::parse(text);
    let s = cfg.shell_settings();
    let mut o = String::new();
    writeln!(o, "preset {}", s.preset.word()).unwrap();
    for side in SIDES {
        let e = s.edge(side);
        writeln!(o, "edge {} {:?} thickness {:?}", side.word(), e.state, e.thickness).unwrap();
        for z in ZONES {
            let ws: Vec<String> = e
                .widgets
                .iter()
                .filter(|w| w.zone == z)
                .map(|w| format!("{:?}{}", w.kind, if w.enabled { "" } else { "(off)" }))
                .collect();
            writeln!(o, "  {z:?}: {}", ws.join(" ")).unwrap();
        }
    }
    for t in TOKENS.iter() {
        writeln!(o, "token {} = {}", t.name, (t.get)(&s.tokens).spelled()).unwrap();
    }
    o
}

fn pinned(name: &str) {
    let toml = std::fs::read_to_string(dir().join(format!("{name}.toml"))).unwrap();
    let got = describe(&toml);
    let expected = dir().join(format!("{name}.expected"));
    if std::env::var_os("NIRIWIN_BLESS").is_some() {
        std::fs::write(&expected, &got).unwrap();
    }
    let want = std::fs::read_to_string(&expected).unwrap().replace("\r\n", "\n");
    assert_eq!(got, want, "{name} no longer resolves as today");
}

#[test]
fn bar_preset_a() { pinned("bar-amber"); }
#[test]
fn the_default_frame() { pinned("frame"); }
#[test]
fn a_custom_layout() { pinned("custom"); }
#[test]
fn a_bar_file_with_the_bar_switched_off() { pinned("bar-off"); }

/// An old file that said "scheme" - on a widget, as the shell's style, and in a `[frame]` colour
/// block - still loads without a word of complaint, every widget is the one Amber look, and a save
/// takes the retired keys out (spec: the widget `variant` and the scheme keys are retired keys).
#[test]
fn the_scheme_keys_of_an_old_file_are_read_silently_and_gone_after_a_save() {
    let old = "[shell]\nstyle = \"scheme\"\nscheme-source = \"#336699\"\nvariant = \"vibrant\"\nmode = \"dark\"\n\
        transparency = true\nopacity = 0.5\n\
        [shell.left]\nstate = \"band\"\nwidgets = [ { kind = \"workspaces\", zone = \"left\", variant = \"scheme\" }, { kind = \"clock\", zone = \"right\" } ]\n\
        [frame]\nscheme-source = \"wallpaper\"\nvariant = \"tonalspot\"\nmode = \"light\"\nopacity = 0.9\ntransparency = false\nscale = 1.25\n";
    let cfg = Config::parse(old);
    assert_eq!(cfg.diagnostics, Vec::new(), "read silently");
    let left = cfg.shell_settings().edge(niriwin::model::shell_config::Side::Left).widgets.clone();
    assert_eq!(left.iter().map(|w| w.kind).collect::<Vec<_>>(), [niriwin::model::bar_widgets::Kind::Workspaces, niriwin::model::bar_widgets::Kind::Clock]);
    assert_eq!(cfg.frame.scale, 1.25, "the keys that are not colour stay");
    let saved = niriwin::model::settings::save(&cfg, old).expect("a save");
    for gone in ["style", "scheme-source", "variant", "mode", "transparency", "opacity"] {
        assert!(!saved.contains(gone), "{gone} is gone after the save:\n{saved}");
    }
    let back = Config::parse(&saved);
    assert_eq!(back.diagnostics, Vec::new());
    assert_eq!(back.shell_settings().edges, cfg.shell_settings().edges, "and the shell is the same");
}
