//! **One palette** (unified-shell ticket 08, one-shell ticket 14): the preset resolves to every token.

use niriwin::model::bar_style::{preset, Preset, Theme};
use niriwin::model::config::Config;
use niriwin::model::shell_palette::{resolve, IconSet, SEGOE, SEGOE_MONO};

const SRC: u32 = 0x8A4B3E;

#[test]
fn preset_a_is_todays_tokens() {
    let cfg = Config::parse("");
    let t = resolve(&cfg, Some(SRC));
    let c = cfg.bar_style.colours(&cfg.palette, None);
    assert_eq!((t.background, t.foreground, t.accent, t.surface, t.stroke, t.on_accent), (c.background, c.foreground, c.accent, c.surface, c.stroke, c.on_accent));
    assert_eq!((t.quiet, t.muted, t.alarm), (c.muted, cfg.palette.muted, cfg.palette.alarm));
    assert_eq!((t.icons, t.font), (IconSet::Segoe, SEGOE));
}

#[test]
fn every_preset_resolves_to_its_own_tokens() {
    for (p, name) in [(Preset::Amber, "amber")] {
        let cfg = Config::parse(&format!("[bar]\npreset = \"{name}\"\n"));
        let t = resolve(&cfg, Some(SRC));
        let c = preset(p, Theme::Dark).colours(&cfg.palette, Some(SRC));
        assert_eq!((t.background, t.foreground, t.accent, t.surface, t.quiet), (c.background, c.foreground, c.accent, c.surface, c.muted), "{name}");
    }
    assert_eq!(resolve(&Config::parse("[bar]\nfont = \"mono\"\n"), Some(SRC)).font, SEGOE_MONO);
}

#[test]
fn a_token_beside_a_preset_overrides_it() {
    let cfg = Config::parse("[bar]\naccent = \"#112233\"\n");
    assert_eq!(resolve(&cfg, Some(SRC)).accent, 0x112233);
}

#[test]
fn the_bars_colours_are_the_one_resolution_even_when_the_wallpaper_accent_arrives() {
    let _one = crate::PROGRAM.lock().unwrap_or_else(|e| e.into_inner());
    let cfg = Config::parse("[bar]
accent = \"wallpaper\"
");
    niriwin::shell::bar::configure(&cfg);
    niriwin::shell::bar::set_wallpaper_accent(Some(0x2468AC));
    let want = resolve(&cfg, Some(0x2468AC)).colours();
    let now = niriwin::shell::bar::style_now().1;
    // The accent is the process's: left set, it recolours the goldens of tests that run later.
    niriwin::shell::bar::set_wallpaper_accent(None);
    niriwin::shell::bar::configure(&Config::default());
    assert_eq!(now, want);
    assert_eq!(want.accent, 0x2468AC);
}

