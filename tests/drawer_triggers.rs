//! **Drawer triggers and the hover delay** (shell-taskbar ticket 06): a hover drawer opens only
//! inside its trigger, and only after the pointer has rested there for the delay.

use niriwin::model::config::Config;
use niriwin::model::drawers::{Drawers, Zones};
use niriwin::model::frame::Box2;
use niriwin::model::settings::{self, Value};
use niriwin::model::shell_config::Side::{self, Bottom, Left, Right, Top};
const SCREEN: (f32, f32) = (2000.0, 1000.0);

/// Drawers set up from `[shell]` text, the dashboard resting at `rest` (device px).
fn setup(text: &str, rest: Box2) -> Drawers {
    let s = Config::parse(&format!("[shell]\ndashboard = true\n{text}")).shell_settings();
    let mut d = Drawers::new(1.0);
    d.apply_shell(&s);
    d.set_triggers(&Zones { dashboard: rest, ..Default::default() }, SCREEN, 1.0);
    d
}

/// The pointer at `along` on `side`'s edge at `now`: did the dashboard open?
fn hover(d: &mut Drawers, side: Side, along: f32, now: f64) -> bool {
    d.over = Some(side);
    d.along = Some(along);
    d.hover_edge_moved(Some(side), false, now);
    d.dashboard.is_open()
}

fn rest() -> Box2 {
    Box2::new(800.0, 32.0, 1200.0, 400.0)
}

#[test]
fn span_zone_edge_and_area_on_the_top_edge() {
    // Span (the default): the drawer's own extent.
    for (along, opens) in [(799.0, false), (800.0, true), (1199.0, true), (1200.0, false)] {
        let mut d = setup("dashboard-hover-delay = 0\n", rest());
        assert_eq!(hover(&mut d, Top, along, 0.0), opens, "span {along}");
    }
    // Zone: the centre third of the edge.
    for (along, opens) in [(600.0, false), (700.0, true), (1300.0, true), (1400.0, false)] {
        let mut d = setup("dashboard-trigger = \"zone\"\ndashboard-hover-delay = 0\n", rest());
        assert_eq!(hover(&mut d, Top, along, 0.0), opens, "zone {along}");
    }
    // Edge: all of it.
    for along in [0.0, 1999.0] {
        let mut d = setup("dashboard-trigger = \"edge\"\ndashboard-hover-delay = 0\n", rest());
        assert!(hover(&mut d, Top, along, 0.0), "edge {along}");
    }
    // Area: offset and length from the left.
    for (along, opens) in [(99.0, false), (100.0, true), (499.0, true), (500.0, false)] {
        let mut d = setup("dashboard-trigger = \"area\"\ndashboard-trigger-area = [100, 400]\ndashboard-hover-delay = 0\n", rest());
        assert_eq!(hover(&mut d, Top, along, 0.0), opens, "area {along}");
    }
}

#[test]
fn an_area_counts_from_the_top_on_a_vertical_edge_and_from_the_left_on_a_bottom_one() {
    let text = "dashboard-trigger = \"area\"\ndashboard-trigger-area = [100, 200]\ndashboard-hover-delay = 0\n";
    for (side, along, opens) in [(Left, 99.0, false), (Left, 150.0, true), (Right, 299.0, true), (Right, 300.0, false), (Bottom, 150.0, true)] {
        let mut d = setup(&format!("dashboard-edge = \"{}\"\n{text}", side.word()), rest());
        assert_eq!(hover(&mut d, side, along, 0.0), opens, "{side:?} {along}");
    }
    // The span of a left-edge drawer runs down the edge.
    let mut d = Drawers::new(1.0);
    d.apply_shell(&Config::parse("[shell]\ndashboard = true\ndashboard-edge =\"left\"\ndashboard-hover-delay = 0\n").shell_settings());
    d.set_triggers(&Zones { dashboard: Box2::new(60.0, 300.0, 400.0, 500.0), ..Default::default() }, SCREEN, 1.0);
    assert!(!hover(&mut d, Left, 299.0, 0.0));
    assert!(hover(&mut d, Left, 300.0, 1.0));
}

#[test]
fn a_logical_px_area_is_scaled_to_the_monitor() {
    let mut d = Drawers::new(1.0);
    d.apply_shell(&Config::parse("[shell]\ndashboard = true\ndashboard-trigger =\"area\"\ndashboard-trigger-area = [100, 100]\ndashboard-hover-delay = 0\n").shell_settings());
    d.set_triggers(&Zones::default(), SCREEN, 2.0);
    assert!(!hover(&mut d, Top, 199.0, 0.0));
    assert!(hover(&mut d, Top, 200.0, 1.0));
}

#[test]
fn outside_the_trigger_opens_nothing_and_a_widget_slot_inside_it_still_wins() {
    let mut d = setup("dashboard-trigger = \"edge\"\ndashboard-hover-delay = 0\n", rest());
    d.over = Some(Top);
    d.along = Some(900.0);
    d.hover_edge_moved(Some(Top), true, 0.0);
    assert!(!d.dashboard.is_open(), "over a widget's slot");
    let mut d = setup("dashboard-hover-delay = 0\n", rest());
    assert!(!hover(&mut d, Top, 100.0, 0.0), "the empty edge outside the span");
}

#[test]
fn a_drawer_waits_for_the_delay_leaving_cancels_and_its_own_delay_wins() {
    // The shell's 150 ms by default.
    let mut d = setup("", rest());
    assert!(!hover(&mut d, Top, 900.0, 0.0));
    assert!(!hover(&mut d, Top, 901.0, 149.0));
    assert!(hover(&mut d, Top, 902.0, 150.0));
    // Leaving before it has passed cancels; coming back starts over.
    let mut d = setup("", rest());
    hover(&mut d, Top, 900.0, 0.0);
    hover(&mut d, Top, 100.0, 100.0);
    assert!(!hover(&mut d, Top, 900.0, 200.0));
    assert!(!hover(&mut d, Top, 900.0, 349.0));
    assert!(hover(&mut d, Top, 900.0, 350.0));
    // A pointer at rest opens it on the clock alone, and the clock knows when.
    let mut d = setup("", rest());
    hover(&mut d, Top, 900.0, 1000.0);
    assert_eq!(d.next_deadline(), Some(1150.0));
    d.tick(1150.0);
    assert!(d.dashboard.is_open());
    // The shell's delay, and a drawer's own over it.
    let mut d = setup("hover-delay = 400\n", rest());
    hover(&mut d, Top, 900.0, 0.0);
    assert!(!hover(&mut d, Top, 900.0, 399.0));
    let mut d = setup("hover-delay = 400\ndashboard-hover-delay = 50\n", rest());
    hover(&mut d, Top, 900.0, 0.0);
    assert!(hover(&mut d, Top, 900.0, 50.0));
}

#[test]
fn a_hover_widget_panel_waits_for_the_shell_delay_too() {
    let mut d = Drawers::new(1.0);
    d.apply_shell(&Config::parse("[shell]\nhover-delay = 200\n").shell_settings());
    assert!(!d.panel_ready(Some((Top, 1)), 0.0));
    assert!(!d.panel_ready(Some((Top, 1)), 199.0));
    assert!(d.panel_ready(Some((Top, 1)), 200.0));
    // Another widget starts the wait again; leaving cancels.
    assert!(!d.panel_ready(Some((Top, 2)), 300.0));
    assert!(!d.panel_ready(None, 350.0));
    assert!(!d.panel_ready(Some((Top, 2)), 400.0));
    assert!(d.panel_due(600.0) && !d.panel_due(599.0));
}

#[test]
fn the_keys_round_trip_surgically_and_an_old_file_writes_nothing_new() {
    let old = "[shell]\nkind = \"frame\"\n";
    let cfg = Config::parse(old);
    let s = cfg.shell_settings();
    assert_eq!(s.hover_delay, 150.0);
    assert!(s.drawers.iter().all(|d| d.trigger == niriwin::model::shell_config::Trigger::Span && d.hover_delay.is_none()));
    let out = settings::save(&cfg, old).unwrap();
    assert!(!out.contains("trigger") && !out.contains("hover-delay"), "{out}");

    let mut cfg = Config::parse(old);
    assert!(settings::edit(&mut cfg, "shell.osd-trigger", &Value::Chosen("area")));
    assert!(!settings::edit(&mut cfg, "shell.osd-trigger", &Value::Chosen("anywhere")));
    assert!(settings::edit(&mut cfg, "shell.osd-trigger-area", &Value::Text("[10, 300]".into())));
    assert!(!settings::edit(&mut cfg, "shell.osd-trigger-area", &Value::Text("[10]".into())));
    assert!(settings::edit(&mut cfg, "shell.osd-hover-delay", &Value::Text("80".into())));
    assert!(settings::edit(&mut cfg, "shell.hover-delay", &Value::Text("250".into())));
    let out = settings::save(&cfg, old).unwrap();
    for want in ["osd-trigger = \"area\"", "osd-trigger-area = [10, 300]", "osd-hover-delay = 80", "hover-delay = 250"] {
        assert!(out.contains(want), "{want}\n{out}");
    }
    assert!(!out.contains("dashboard-trigger"), "{out}");
    let back = Config::parse(&out);
    assert!(back.diagnostics.is_empty(), "{:?}", back.diagnostics);
    let (a, b) = (cfg.shell_settings(), back.shell_settings());
    assert_eq!(a, b);
    assert_eq!((b.hover_delay, b.drawers[3].hover_delay, b.drawers[3].trigger_area), (250.0, Some(80.0), (10.0, 300.0)));
}

#[test]
fn a_drawer_that_never_hovers_refuses_the_trigger_keys() {
    let cfg = Config::parse("[shell]
launcher-trigger = \"edge\"
session-hover-delay = 10
osd-trigger = \"edge\"
");
    let bad: Vec<String> = cfg.diagnostics.iter().map(|d| format!("{d:?}")).collect();
    assert_eq!(bad.iter().filter(|d| d.contains("launcher") || d.contains("session")).count(), 2, "{bad:?}");
    assert!(!bad.iter().any(|d| d.contains("osd")), "{bad:?}");
}
