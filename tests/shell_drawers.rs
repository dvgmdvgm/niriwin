//! **Drawers in the shell's layout** (unified-shell ticket 07): anchors, fillets, input regions,
//! one drawer per edge, hover only over the empty part of an edge.

use niriwin::model::config::Config;
use niriwin::model::drawers::{Drawers, Kind};
use niriwin::model::frame::{Box2, Cmd};
use niriwin::model::bar_widgets::Zone::{Center, Left as Start, Right as End};
use niriwin::model::shell_config::Side::{self, Bottom, Left, Right, Top};
use niriwin::model::shell_layout::{drawer_outline, drawer_rest, fixed_rest_in, input_regions, layout, Layout, Monitor};

fn frame() -> Layout {
    let s = Config::parse("[shell]\nkind = \"frame\"\n").shell_settings();
    layout(&s, &Monitor::new(2000.0, 1000.0, 1.0))
}

fn b(l: f32, t: f32, r: f32, bt: f32) -> Box2 {
    Box2::new(l, t, r, bt)
}

fn fillets(o: &[Cmd]) -> usize {
    o.iter().filter(|c| matches!(c, Cmd::Arc { cw: false, .. })).count()
}

#[test]
fn todays_default_edges_reproduce_todays_frame_placement() {
    let l = frame(); // hole (60, 32, 1990, 990)
    assert_eq!(fixed_rest_in(&l, Top, Center, 800.0, 400.0), b(625.0, 32.0, 1425.0, 432.0));
    assert_eq!(fixed_rest_in(&l, Bottom, Center, 600.0, 300.0), b(725.0, 690.0, 1325.0, 990.0));
    assert_eq!(fixed_rest_in(&l, Right, Center, 200.0, 300.0), b(1790.0, 361.0, 1990.0, 661.0));
    assert_eq!(fixed_rest_in(&l, Right, Center, 70.0, 300.0), b(1920.0, 361.0, 1990.0, 661.0));
    assert_eq!(fixed_rest_in(&l, Bottom, End, 300.0, 200.0), b(1690.0, 790.0, 1990.0, 990.0));
    assert_eq!(fixed_rest_in(&l, Right, Start, 300.0, 120.0), b(1690.0, 32.0, 1990.0, 152.0));
}

#[test]
fn a_fixed_drawer_moved_to_another_edge_is_centred_there() {
    let l = frame();
    assert_eq!(fixed_rest_in(&l, Left, Center, 300.0, 200.0), b(60.0, 411.0, 360.0, 611.0));
}

#[test]
fn a_widgets_drawer_grows_out_of_the_widgets_edge_centred_on_the_widget() {
    let l = frame();
    assert_eq!(drawer_rest(&l, Top, 400.0, 300.0, 1500.0), b(1300.0, 32.0, 1700.0, 332.0));
    assert_eq!(drawer_rest(&l, Left, 300.0, 200.0, 500.0), b(60.0, 400.0, 360.0, 600.0));
    assert_eq!(drawer_rest(&l, Bottom, 400.0, 300.0, 1500.0), b(1300.0, 690.0, 1700.0, 990.0));
    // Kept inside the hole.
    assert_eq!(drawer_rest(&l, Top, 400.0, 300.0, 10.0).l, 60.0);
}

#[test]
fn a_drawer_on_the_edge_is_filleted_into_it_and_one_off_the_edge_is_not() {
    let l = frame();
    let band = drawer_rest(&l, Top, 400.0, 300.0, 1000.0); // into the top band
    let rim = drawer_rest(&l, Right, 200.0, 300.0, 500.0); // into the right rim
    let lone = b(800.0, 400.0, 1000.0, 600.0);
    assert_eq!(fillets(&drawer_outline(&l, &band).unwrap()), 2);
    assert_eq!(fillets(&drawer_outline(&l, &rim).unwrap()), 2);
    assert_eq!(fillets(&drawer_outline(&l, &lone).unwrap()), 0);
}

#[test]
fn input_regions_are_the_edges_that_are_on_plus_the_drawers_out() {
    let l = frame();
    let none = input_regions(&l, &[]);
    assert_eq!(none.len(), 4);
    assert!(none.contains(&l.edges[Top as usize].unwrap()));
    let d = b(625.0, 32.0, 1425.0, 432.0);
    let some = input_regions(&l, &[d]);
    assert_eq!(some.len(), 5);
    assert!(some.contains(&d));
    // Hidden behind its band, a drawer takes nothing.
    assert_eq!(input_regions(&l, &[b(625.0, -400.0, 1425.0, 0.0)]).len(), 4);
    // Off edges take nothing.
    let bar = Config::parse("[shell]\nkind = \"bar\"\n").shell_settings();
    assert_eq!(input_regions(&layout(&bar, &Monitor::new(2000.0, 1000.0, 1.0)), &[]).len(), 1);
}

#[test]
fn one_drawer_per_edge_the_newer_closes_the_older() {
    let mut d = Drawers::new(1.0);
    d.toggle(Kind::Utilities, 0.0); // bottom
    d.toggle(Kind::Launcher, 1.0); // bottom
    assert!(d.launcher.is_open() && !d.utilities.is_open());
    d.toggle(Kind::Dashboard, 2.0); // top
    assert!(d.launcher.is_open() && d.dashboard.is_open());
    // A widget's drawer takes its widget's edge.
    d.edges[Kind::Media as usize] = Side::Top;
    d.toggle(Kind::Media, 3.0);
    assert!(d.get(Kind::Media).is_open() && !d.dashboard.is_open());
}

#[test]
fn hover_opens_an_edges_drawer_only_over_its_empty_part() {
    let mut d = Drawers::new(1.0);
    d.hover_edge(Some(Top), true, 0.0);
    assert!(!d.dashboard.is_open(), "over a widget's slot");
    d.hover_edge(None, false, 1.0);
    assert!(!d.dashboard.is_open(), "off every edge");
    d.hover_edge(Some(Top), false, 2.0);
    assert!(d.dashboard.is_open());
    // The drawer moved to the left edge opens from there.
    let mut m = Drawers::new(1.0);
    m.edges[Kind::Dashboard as usize] = Left;
    m.hover_edge(Some(Top), false, 0.0);
    assert!(!m.dashboard.is_open());
    m.hover_edge(Some(Left), false, 1.0);
    assert!(m.dashboard.is_open());
}

#[test]
fn hover_never_sends_away_a_drawer_opened_by_a_click_on_its_edge() {
    let mut d = Drawers::new(1.0);
    d.toggle(Kind::Shelf, 0.0); // a click on the top edge's shelf widget
    // On the way down into it the pointer crosses the top band's empty part.
    d.pointer(Some((900.0, 10.0)), &niriwin::model::drawers::Zones { dashboard: b(560.0, 32.0, 1410.0, 520.0), ..zones() }, 1.0);
    d.hover_edge(Some(Top), false, 2.0);
    assert!(d.get(Kind::Shelf).is_open() && !d.dashboard.is_open());
    // Once it is gone, hover opens the dashboard again.
    d.toggle(Kind::Shelf, 3.0);
    d.hover_edge(Some(Top), false, 4.0);
    assert!(d.dashboard.is_open());
}

#[test]
fn the_osd_is_exempt_from_one_drawer_per_edge() {
    let mut d = Drawers::new(1.0);
    d.toggle(Kind::Session, 0.0); // right, and so is the OSD
    d.event_osd(1.0);
    assert!(d.session.is_open() && d.osd.is_open(), "an OSD event leaves the session drawer open");
    // The other way round too: the session menu does not send a showing OSD away.
    let mut e = Drawers::new(1.0);
    e.event_osd(0.0);
    e.toggle(Kind::Session, 1.0);
    assert!(e.session.is_open() && e.osd.is_open());
}

fn zones() -> niriwin::model::drawers::Zones {
    niriwin::model::drawers::Zones { hole: b(60.0, 32.0, 1910.0, 1070.0), dashboard: b(0.0, 400.0, 400.0, 600.0), slack: 25.0, ..Default::default() }
}

#[test]
fn a_drawer_moved_off_its_default_edge_hovers_by_its_edge_and_closes_on_leaving() {
    let mut d = Drawers::new(1.0);
    d.set_edge(Kind::Dashboard, Left);
    // The old top-band rule no longer opens it.
    d.pointer(Some((900.0, 10.0)), &zones(), 0.0);
    assert!(!d.dashboard.is_open());
    d.hover_edge_moved(Some(Top), false, 0.5);
    assert!(!d.dashboard.is_open());
    d.hover_edge_moved(Some(Left), false, 1.0);
    assert!(d.dashboard.is_open());
    d.over = Some(Left);
    d.pointer(Some((10.0, 100.0)), &zones(), 2.0);
    assert!(d.dashboard.is_open(), "still on its edge");
    d.over = None;
    d.pointer(Some((900.0, 500.0)), &zones(), 3.0);
    assert!(!d.dashboard.is_open());
}

#[test]
fn by_edge_hover_never_opens_by_the_frames_band_rules() {
    let mut d = Drawers::new(1.0);
    d.by_edge = true;
    d.pointer(Some((900.0, 10.0)), &zones(), 0.0);
    assert!(!d.dashboard.is_open());
    d.hover_edge_moved(Some(Top), false, 1.0);
    d.over = Some(Top);
    d.pointer(Some((100.0, 10.0)), &zones(), 2.0);
    assert!(d.dashboard.is_open());
}

#[test]
fn a_switch_change_alone_reaches_every_drawer_through_the_apply_seam() {
    for kind in ["frame", "bar"] {
        let off = Config::parse(&format!("[shell]\nkind = \"{kind}\"\nlauncher = false\ndashboard = false\n")).shell_settings();
        let mut d = Drawers::new(1.0);
        d.apply_shell(&off);
        d.toggle(Kind::Launcher, 0.0);
        assert!(!d.launcher.is_open(), "the chord, {kind}");
        d.hover_edge_moved(Some(Top), false, 1.0);
        d.hover_edge(Some(Top), false, 1.0);
        assert!(!d.dashboard.is_open(), "hover, {kind}");
        // And on again.
        // (The Bar's own set has no fixed drawers: a switch in the file turns each on.)
        let on = Config::parse(&format!("[shell]\nkind = \"{kind}\"\nlauncher = true\ndashboard = true\n")).shell_settings();
        d.apply_shell(&on);
        d.toggle(Kind::Launcher, 2.0);
        assert!(d.launcher.is_open());
    }
}

#[test]
fn a_drawer_off_never_opens_by_hover() {
    let mut d = Drawers::new(1.0);
    d.enabled[0] = false;
    d.by_edge = true;
    d.hover_edge_moved(Some(Top), false, 0.0);
    assert!(!d.dashboard.is_open());
}

#[test]
fn a_drawer_is_placed_by_its_edge_zone_and_anchor_flush_and_inside_the_hole() {
    use niriwin::model::bar_widgets::Zone::{Center, Left as Start, Right as End};
    use niriwin::model::frame::Edge;
    use niriwin::model::shell_layout::drawer_place;
    let l = frame(); // hole (60, 32, 1990, 990)
    let (w, h) = (300.0, 200.0);
    // The right-hand clock: the end zone aligns the drawer's end with the clock's end...
    assert_eq!(drawer_place(&l.hole, Top, End, (1600.0, 1680.0), w, h), (b(1380.0, 32.0, 1680.0, 232.0), Edge::Top));
    // ...and a clock pressed against the end of the edge opens flush with it, no gap.
    assert_eq!(drawer_place(&l.hole, Top, End, (1900.0, 1980.0), w, h), (b(1690.0, 32.0, 1990.0, 232.0), Edge::Top));
    assert_eq!(drawer_place(&l.hole, Top, Start, (70.0, 150.0), w, h).0, b(60.0, 32.0, 360.0, 232.0));
    // Start aligns starts; centre centres.
    assert_eq!(drawer_place(&l.hole, Top, Start, (200.0, 280.0), w, h).0, b(200.0, 32.0, 500.0, 232.0));
    assert_eq!(drawer_place(&l.hole, Top, Center, (900.0, 1100.0), w, h).0, b(850.0, 32.0, 1150.0, 232.0));
    // Every edge x zone x anchor near either corner: inside the hole, flush with the band, out of its edge.
    for side in [Top, Bottom, Left, Right] {
        let horizontal = matches!(side, Top | Bottom);
        let (lo, hi) = if horizontal { (l.hole.l, l.hole.r) } else { (l.hole.t, l.hole.b) };
        let mid = (lo + hi) / 2.0;
        for zone in [Start, Center, End] {
            for anchor in [(lo - 40.0, lo + 40.0), (hi - 40.0, hi + 40.0), (mid - 40.0, mid + 40.0)] {
                let (r, e) = drawer_place(&l.hole, side, zone, anchor, w, h);
                assert!(r.l >= l.hole.l && r.t >= l.hole.t && r.r <= l.hole.r && r.b <= l.hole.b, "{side:?} {zone:?} {anchor:?}: {r:?}");
                let flush = match side { Top => r.t == l.hole.t, Bottom => r.b == l.hole.b, Left => r.l == l.hole.l, Right => r.r == l.hole.r };
                assert!(flush, "{side:?} {zone:?} {anchor:?}");
                let want = match side { Top => Edge::Top, Bottom => Edge::Bottom, Left => Edge::Left, Right => Edge::Right };
                assert_eq!(e, want);
            }
        }
    }
}

#[test]
fn a_fixed_drawer_opens_from_its_zone_of_the_edge() {
    let l = frame(); // hole (60, 32, 1990, 990)
    assert_eq!(fixed_rest_in(&l, Top, Start, 600.0, 300.0), b(60.0, 32.0, 660.0, 332.0), "the launcher at top/start");
    assert_eq!(fixed_rest_in(&l, Top, Center, 800.0, 400.0), b(625.0, 32.0, 1425.0, 432.0));
    assert_eq!(fixed_rest_in(&l, Top, End, 600.0, 300.0), b(1390.0, 32.0, 1990.0, 332.0));
}

#[test]
fn a_widget_panel_out_asks_for_no_cursor_poll() {
    use niriwin::model::drawers::Why;
    let mut d = Drawers::new(1.0);
    d.open(Kind::Calendar, Why::Asked { visited: false }, 0.0);
    assert!(d.get(Kind::Calendar).is_open());
    assert!(!d.watching(), "a hover-opened widget panel is closed by the catcher's mouse-leave, never by reading the cursor");
}
