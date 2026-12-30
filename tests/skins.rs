//! **The shell's skins, below the pixels** (ADR 0019): the key and its door, what a skin does to the
//! tokens and the palette, and the promise that a skin at rest draws no frame.

use niriwin::model::bar_style::{self as bs, ActiveMark, Tint};
use niriwin::model::config::{Config, Palette};
use niriwin::model::drawers::{Drawers, Kind, Why};
use niriwin::model::settings::{self, contrast_ratio, palette_presets, Value};
use niriwin::model::shell_palette::resolve;
use niriwin::model::skin::{Life, Skin, BIRTH_MS, SKINS};

#[test]
fn the_file_names_a_skin_and_the_configurator_edits_it() {
    assert_eq!(Config::default().frame.skin, Skin::Amber);
    let mut cfg = Config::parse("[shell]\nskin = \"glass\"\n");
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    assert_eq!(cfg.frame.skin, Skin::Glass);
    assert!(settings::edit(&mut cfg, "frame.skin", &Value::Chosen("amber")));
    assert_eq!(cfg.frame.skin, Skin::Amber);
    let bad = Config::parse("[shell]\nskin = \"sundial\"\n");
    assert_eq!((bad.frame.skin, bad.diagnostics.len()), (Skin::Amber, 1));
}

#[test]
fn next_goes_round_every_skin() {
    let seen: Vec<Skin> = std::iter::successors(Some(Skin::Amber), |k| Some(k.next())).take(8).collect();
    assert_eq!((&seen[..7], seen[7]), (&SKINS[..], Skin::Amber));
}

#[test]
fn amber_changes_nothing() {
    let mut cfg = Config::default();
    cfg.bar_style.active = ActiveMark::Stripe;
    cfg.bar_style.background = Tint::Rgb(0x123456);
    assert_eq!(Skin::Amber.dress(&cfg.bar_style), cfg.bar_style);
    assert_eq!(Skin::Amber.palette(&cfg.palette), cfg.palette);
    let c = cfg.bar_style.colours(&cfg.palette, None);
    let t = resolve(&cfg, None);
    assert_eq!((t.background, t.accent, t.muted), (c.background, c.accent, cfg.palette.muted));
}

/// Every palette a user can pick, on every skin: ink and accent are readable.
#[test]
fn every_ink_reads_on_every_skin() {
    let mut palettes: Vec<Palette> = palette_presets().iter().map(|p| p.palette).collect();
    palettes.push(Palette { accent: 0xFFFFFF, ..Palette::default() });
    palettes.push(Palette { accent: 0x000000, ..Palette::default() });
    for skin in [Skin::Glass] {
        for p in &palettes {
            let mut cfg = Config { palette: *p, ..Config::default() };
            cfg.frame.skin = skin;
            let t = resolve(&cfg, None);
            let off = |c: u32| contrast_ratio(c, t.background);
            assert!(off(t.foreground) >= 10.0, "{skin:?} ink");
            assert!(off(t.quiet) >= 4.5, "{skin:?} quiet {:06X}: {}", t.quiet, off(t.quiet));
            assert!(off(t.accent) >= 3.6 && off(t.alarm) >= 3.6, "{skin:?} accent {:06X}", t.accent);
            assert!(contrast_ratio(t.on_accent, t.accent) >= 3.0, "{skin:?} on accent {:06X}", t.accent);
        }
    }
}

#[test]
fn a_skin_takes_the_ground_and_leaves_the_users_accent_and_sizes() {
    let mut cfg = Config::default();
    cfg.palette.accent = 0xE0_50_60;
    cfg.bar_style = bs::BarStyle { font_size: 15, background: Tint::Rgb(0xFFFFFF), hairline: true, ..cfg.bar_style };
    cfg.frame.skin = Skin::Glass;
    let t = resolve(&cfg, None);
    assert_eq!(t.background, 0x16181D, "a background token does not paint the glass white");
    assert_eq!(t.accent, 0xE05060);
    let s = Skin::Glass.dress(&cfg.bar_style);
    assert_eq!((s.font_size, s.hairline, s.inactive_fill), (15, false, false));
}

#[test]
fn a_skin_at_rest_asks_for_no_frame() {
    let mut l = Life::default();
    assert!(!l.moving(0.0));
    l.birth(100.0);
    assert!(l.moving(200.0) && !l.moving(100.0 + BIRTH_MS));
}

#[test]
fn reduced_motion_keeps_the_matter_still() {
    let mut l = Life::default();
    l.still = true;
    l.birth(0.0);
    assert!(!l.moving(1.0));
    assert_eq!(l.born(1.0), 1.0);
}

#[test]
fn a_skins_drawer_springs_out_past_its_mark_and_goes_back_without_one() {
    for skin in SKINS.into_iter().skip(1) {
        let mut d = Drawers::new(1.0);
        d.motions = skin.drawers();
        let (out, back) = skin.drawers().expect("a skin's own");
        d.open(Kind::Dashboard, Why::Asked { visited: false }, 0.0);
        let run: Vec<f64> = (0..=100).map(|i| d.dashboard.shown.at(out.ms * i as f64 / 100.0)).collect();
        let top = run.iter().cloned().fold(0.0, f64::max);
        assert!((1.01..1.12).contains(&top), "{skin:?} passes its mark, a little: {top}");
        assert_eq!((run[0], run[100]), (0.0, 1.0));
        assert!(run.windows(2).all(|w| (w[1] - w[0]).abs() < 0.12), "{skin:?} never jumps");
        d.close(Kind::Dashboard, 5000.0);
        let run: Vec<f64> = (0..=100).map(|i| d.dashboard.shown.at(5000.0 + back.ms * i as f64 / 100.0)).collect();
        assert!(run.windows(2).all(|w| w[1] <= w[0]) && run[100] == 0.0, "{skin:?} goes straight back");
    }
}

/// A shell of its own has its own colours: words and quiet words read on the ground, ink reads on the accent.
#[test]
fn every_shell_of_its_own_can_be_read() {
    for skin in SKINS.into_iter().filter(|k| k.own()) {
        let c = skin.colours();
        assert!(contrast_ratio(c.ink, c.ground) >= 10.0, "{skin:?} ink");
        assert!(contrast_ratio(c.dim, c.ground) >= 4.5, "{skin:?} quiet ink {}", contrast_ratio(c.dim, c.ground));
        assert!(contrast_ratio(c.on, c.accent) >= 6.0, "{skin:?} on the accent");
        let mut cfg = Config::default();
        cfg.frame.skin = skin;
        assert_eq!(resolve(&cfg, None).background, c.ground);
    }
}

/// The settings window writes its buttons in the ground on the accent, on every shell.
#[test]
fn the_settings_window_can_be_read_on_every_shell_of_its_own() {
    for skin in SKINS.into_iter().filter(|k| k.own()) {
        let p = skin.window_palette(&Palette::default());
        assert!(contrast_ratio(p.background, p.accent) >= 4.5, "{skin:?} {:06X}", p.accent);
    }
    assert_eq!(Skin::Amber.window_palette(&Palette::default()), Palette::default());
}

/// It keeps windows out of its own bands, reads everything it shows, and leaves the user's edges in the file:
/// what is edited on it is its own table (ADR 0022, `own_edges`).
#[test]
fn a_shell_of_its_own_wears_its_bands_over_the_users_edges() {
    use niriwin::model::bar_widgets::Kind as W;
    use niriwin::model::shell_config::{EdgeState, Side};
    let text = "[shell]\nskin = \"drops\"\n[shell.bottom]\nstate = \"band\"\nthickness = 90\n[shell.left]\nstate = \"rim\"\n";
    let cfg = Config::parse(text);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let own = cfg.shell_settings();
    assert_eq!((own.edge(Side::Top).state, own.edge(Side::Bottom).state, own.edge(Side::Left).state), (EdgeState::Band, EdgeState::Off, EdgeState::Off), "what the settings window edits");
    let worn = cfg.worn();
    assert_eq!(worn.top_thickness(), 38);
    assert!([Side::Bottom, Side::Left, Side::Right].iter().all(|s| !worn.edge(*s).state.is_on()));
    for k in [W::Tray, W::Media, W::QuickSettings, W::Sysmon] {
        assert!(worn.placed(k), "{k:?} is read");
    }
    for skin in [Skin::Amber, Skin::Glass] {
        let mut cfg = Config::parse(text);
        cfg.frame.skin = skin;
        let users = cfg.shell_settings();
        assert_eq!((users.edge(Side::Bottom).state, users.edge(Side::Left).state), (EdgeState::Band, EdgeState::Rim));
        assert_eq!(cfg.worn(), users, "{skin:?} stands on the user's");
    }
}

/// A shell of its own is asked for what it opens: the pointer resting on its edge opens nothing.
#[test]
fn nothing_of_a_shell_of_its_own_opens_by_hover() {
    let mut d = Drawers::new(1.0);
    d.asked_only = true;
    for t in 0..20 {
        d.hover_edge_moved(Some(niriwin::model::shell_config::Side::Top), false, t as f64 * 100.0);
        d.pointer(Some((400.0, 1.0)), &Default::default(), t as f64 * 100.0);
    }
    assert!(!d.dashboard.is_open() && !d.osd.is_open());
}
