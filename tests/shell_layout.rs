//! **The shell's one layout function** (unified-shell ticket 05): edge rectangles, the hole and
//! the work-area reservation from the settings and one monitor; the floating rule; the taskbar rule.

use niriwin::model::config::Config;
use niriwin::model::shell_config::{EdgeState, ShellSettings, Side};
use niriwin::model::shell_layout::{floating, hides_taskbar, layout, Monitor};

use Side::{Bottom, Left, Right, Top};

fn settings(toml: &str) -> ShellSettings {
    Config::parse(toml).shell_settings()
}

fn mon(dpi: f32, ui: f32) -> Monitor {
    Monitor { ui_scale: ui, ..Monitor::new(2000.0, 1000.0, dpi / 96.0) }
}

fn rect(l: &niriwin::model::shell_layout::Layout, s: Side) -> Option<(f32, f32, f32, f32)> {
    l.edges[s as usize].map(|b| (b.l, b.t, b.r, b.b))
}

#[test]
fn the_bar_layout_is_one_band_on_top() {
    let l = layout(&settings("[shell]\nkind = \"bar\"\n"), &mon(96.0, 1.0));
    assert_eq!(l.reserve, [32.0, 0.0, 0.0, 0.0]);
    assert_eq!((l.hole.l, l.hole.t, l.hole.r, l.hole.b), (0.0, 32.0, 2000.0, 1000.0));
    assert_eq!(rect(&l, Top), Some((0.0, 0.0, 2000.0, 32.0)));
    assert_eq!(rect(&l, Left), None);
}

#[test]
fn the_frame_layout_at_several_dpis_and_ui_scales() {
    for (dpi, ui) in [(96.0, 1.0), (144.0, 1.0), (120.0, 0.9), (192.0, 1.5)] {
        let l = layout(&settings("[shell]\nkind = \"frame\"\n"), &mon(dpi, ui));
        let s = dpi / 96.0 * ui;
        // The sides follow both scales; the bar's own height only the DPI.
        let top = (32.0 * dpi / 96.0).max(10.0 * s);
        assert_eq!(l.reserve, [top, 60.0 * s, 10.0 * s, 10.0 * s], "dpi {dpi} ui {ui}");
        assert_eq!((l.hole.l, l.hole.t, l.hole.r, l.hole.b), (60.0 * s, top, 2000.0 - 10.0 * s, 1000.0 - 10.0 * s));
        assert_eq!(rect(&l, Left), Some((0.0, top, 60.0 * s, 1000.0 - 10.0 * s)));
        assert_eq!(rect(&l, Bottom), Some((0.0, 1000.0 - 10.0 * s, 2000.0, 1000.0)));
        assert_eq!(l.rounding, 25.0 * s);
    }
}

#[test]
fn a_custom_top_band_without_rim() {
    let s = settings("[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nthickness = 40\n");
    let l = layout(&s, &mon(144.0, 1.0));
    // An override is the bar's height: DPI alone.
    assert_eq!(l.reserve, [60.0, 0.0, 0.0, 0.0]);
    assert_eq!(l.hole.t, 60.0);
    assert_eq!(l.hole.l, 0.0);
}

#[test]
fn a_custom_band_on_the_bottom_and_a_rim_on_the_right() {
    let s = settings("[shell]\nkind = \"custom\"\n[shell.bottom]\nstate = \"band\"\n[shell.right]\nstate = \"rim\"\n");
    let l = layout(&s, &mon(96.0, 2.0));
    assert_eq!(l.reserve, [0.0, 0.0, 20.0, 32.0]);
    assert_eq!(rect(&l, Bottom), Some((0.0, 968.0, 2000.0, 1000.0)));
    assert_eq!(rect(&l, Right), Some((1980.0, 0.0, 2000.0, 968.0)));
}

#[test]
fn off_edges_reserve_nothing() {
    let l = layout(&settings("[shell]\nkind = \"custom\"\n"), &mon(96.0, 1.0));
    assert_eq!(l.reserve, [0.0; 4]);
    assert_eq!(l.edges, [None; 4]);
}

fn with(shape: &str, kind: &str, extra: &str) -> ShellSettings {
    settings(&format!("[bar]\nshape = \"{shape}\"\n[shell]\nkind = \"{kind}\"\n{extra}"))
}

#[test]
fn a_floating_shape_floats_only_as_a_lone_band() {
    for preset in ["islands", "rail"] {
        assert!(floating(&with(preset, "bar", ""), Top), "{preset} lone");
        // With the frame's rims present the same top edge is a plank.
        assert!(!floating(&with(preset, "frame", ""), Top), "{preset} in the frame");
        // A rim anywhere, even on its own, ends floating.
        assert!(!floating(&with(preset, "bar", "[shell.bottom]\nstate = \"rim\"\n"), Top));
    }
    assert!(!floating(&with("plank", "bar", ""), Top));
    // Not a band edge, not floating.
    assert!(!floating(&with("islands", "bar", ""), Left));
}

#[test]
fn explicit_hide_taskbar_wins_then_the_tray_widget_then_the_taskbars_side() {
    let none = [false; 4];
    let bottom = {
        let mut e = none;
        e[Bottom as usize] = true;
        e
    };
    assert!(!hides_taskbar(Some(false), true, bottom, Bottom));
    assert!(hides_taskbar(Some(true), false, none, Bottom));
    assert!(hides_taskbar(None, true, none, Bottom));
    assert!(hides_taskbar(None, false, bottom, Bottom));
    assert!(!hides_taskbar(None, false, bottom, Top));
    assert!(!hides_taskbar(None, false, none, Bottom));
}

#[test]
fn edge_states_come_from_the_settings() {
    let s = settings("[shell]\nkind = \"frame\"\n");
    assert_eq!(s.edge(Right).state, EdgeState::Rim);
}

#[test]
fn each_edge_has_its_own_thickness() {
    let s = settings("[shell]\nkind = \"frame\"\n[shell.right]\nthickness = 10\n[shell.bottom]\nthickness = 20\n");
    let l = layout(&s, &mon(96.0, 1.0));
    assert_eq!((l.reserve[Right as usize], l.reserve[Bottom as usize]), (10.0, 20.0));
    assert_eq!((l.hole.r, l.hole.b), (1990.0, 980.0));
    let m = l.measure();
    assert_eq!((m.thickness, m.bottom), (10.0, 20.0));
    assert_eq!(m.hole(2000.0, 1000.0), l.hole);
    assert_eq!(m.insets(), [60.0, 32.0, 10.0, 20.0]);
}
