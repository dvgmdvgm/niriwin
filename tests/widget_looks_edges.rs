//! **One thickness per edge, one top-edge switch, one animation scale** (widget-looks ticket 07):
//! an old file reads into the new form, a save writes only the new form, and the result draws
//! what the old file drew. Old files as such are pinned by `widget_looks_old_files.rs`.

use niriwin::model::config::Config;
use niriwin::model::settings::{apply_preset, detect_preset, save, PresetAxis};
use niriwin::model::shell_config::{EdgeState, Side, SIDES};

const OLD: &str = "[shell]\nkind = \"frame\"\n[bar]\nheight = 40\nenabled = false\n\
                   [frame]\nthickness = 14\nbar-width = 72\nanim-scale = 2\nrounding = 30\n";

const OLD_KEYS: [&str; 5] = ["bar.enabled", "bar.height", "frame.thickness", "frame.bar-width", "frame.anim-scale"];

fn drawn(cfg: &Config) -> (Vec<(EdgeState, Option<f64>)>, f64) {
    (SIDES.iter().map(|s| (cfg.shell_settings().edge(*s).state, cfg.shell_settings().edge(*s).thickness)).collect(), cfg.animations.scale)
}

#[test]
fn an_old_file_reads_into_edges_and_the_one_scale() {
    let cfg = Config::parse(OLD);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let s = cfg.shell_settings();
    assert_eq!(s.edge(Side::Top).state, EdgeState::Off, "bar.enabled = false is the top edge off");
    assert_eq!(s.edge(Side::Top).thickness, Some(40.0));
    assert_eq!(s.edge(Side::Left).thickness, Some(72.0));
    assert_eq!((s.edge(Side::Right).thickness, s.edge(Side::Bottom).thickness), (Some(14.0), Some(14.0)));
    assert_eq!(cfg.animations.scale, 2.0);
}

#[test]
fn a_save_writes_only_the_new_form_and_the_result_draws_the_same() {
    let cfg = Config::parse(OLD);
    let out = save(&cfg, OLD).unwrap();
    for key in OLD_KEYS {
        assert!(!out.lines().any(|l| l.trim_start().starts_with(&format!("{key} "))), "{key} came back:\n{out}");
    }
    let back = Config::parse(&out);
    assert!(back.diagnostics.is_empty(), "{:?}\n{out}", back.diagnostics);
    assert_eq!(drawn(&back), drawn(&cfg), "{out}");
    assert_eq!(back.frame.rounding, 30.0, "what is not moved stays");
    // And saving the result again changes nothing.
    assert_eq!(save(&back, &out).unwrap(), out);
}

#[test]
fn a_new_key_beside_an_old_one_wins_wherever_it_stands() {
    for text in [
        "[shell.top]\nthickness = 50\n[bar]\nheight = 40\n",
        "[bar]\nheight = 40\n[shell.top]\nthickness = 50\n",
    ] {
        assert_eq!(Config::parse(text).shell_settings().edge(Side::Top).thickness, Some(50.0), "{text}");
    }
    assert_eq!(Config::parse("[animations]\nscale = 3\n[frame]\nanim-scale = 2\n").animations.scale, 2.0, "last one read");
}

#[test]
fn a_density_preset_sets_the_top_edges_thickness() {
    let mut cfg = Config::default();
    apply_preset(PresetAxis::Density, 0, &mut cfg); // Compact
    assert_eq!(cfg.shell_settings().edge(Side::Top).thickness, Some(24.0));
    assert_eq!(detect_preset(PresetAxis::Density, &cfg), Some(0));
    assert!(!save(&cfg, "").unwrap().contains("[bar]"), "no old key is written");
}
