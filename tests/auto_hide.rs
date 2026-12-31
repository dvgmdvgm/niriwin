//! **An edge that hides itself** (ADR 0023): the file's key, the space it does not take, and when it comes
//! out and goes back. Below the pixels; the painters' half is `tests/auto_hide_frames.rs`.

use niriwin::model::config::Config;
use niriwin::model::drawers::{Drawers, Kind, Why};
use niriwin::model::ids::MonitorId;
use niriwin::model::settings::{edit, save, Value};
use niriwin::model::shell_config::Side::{self, Bottom, Left, Right, Top};
use niriwin::model::shell_config::SIDES;
use niriwin::model::shell_layout::{appbar_wants, at_edge, layout, layout_out, reserved, Monitor};
use niriwin::model::skin::SKINS;

const SCREEN: (f32, f32) = (2000.0, 1000.0);
const ALL: &str = "[shell.top]\nstate = \"band\"\nauto-hide = true\n[shell.left]\nstate = \"band\"\nauto-hide = true\n[shell.right]\nstate = \"rim\"\nauto-hide = true\n[shell.bottom]\nstate = \"band\"\nauto-hide = true\n";

fn cfg(text: &str) -> Config {
    let c = Config::parse(text);
    assert!(c.diagnostics.is_empty(), "{:?}", c.diagnostics);
    c
}

fn mon() -> Monitor {
    Monitor::new(SCREEN.0, SCREEN.1, 1.0)
}

// ---- the key ----

#[test]
fn an_old_file_hides_nothing() {
    for text in ["", "[bar]\nheight = 40\n", "[shell]\nkind = \"frame\"\n", "[shell.top]\nstate = \"band\"\n"] {
        assert!(SIDES.iter().all(|s| !cfg(text).worn().edge(*s).auto_hide), "{text:?}");
    }
}

#[test]
fn the_key_is_read_edited_and_saved_in_place() {
    let text = "[shell.top] # the bar\nthickness = 38 # mine\n";
    let mut c = cfg(text);
    assert!(edit(&mut c, "shell.top.auto-hide", &Value::Flag(true)));
    assert!(c.shell_settings().edge(Top).auto_hide);
    let out = save(&c, text).expect("written");
    assert!(out.contains("# the bar") && out.contains("thickness = 38 # mine") && out.contains("auto-hide = true"), "{out}");
    let back = cfg(&out);
    assert_eq!(back.shell_settings(), c.shell_settings());
    assert_eq!(save(&back, &out).as_deref(), Some(&*out), "a second save changes nothing");
    assert!(!Config::parse("[shell.top]\nauto-hide = 3\n").diagnostics.is_empty(), "a value it does not take is said");
}

/// It is the edge's, not the skin's (ADR 0024): set under one, it holds under every other.
#[test]
fn it_holds_under_every_skin() {
    let mut c = Config::default();
    c.frame.skin = niriwin::model::skin::Skin::Notch;
    assert!(edit(&mut c, "shell.top.auto-hide", &Value::Flag(true)));
    for skin in SKINS {
        c.frame.skin = skin;
        assert!(c.worn().edge(Top).auto_hide, "{skin:?}");
    }
}

// ---- the space ----

#[test]
fn a_hidden_edge_takes_no_space_and_a_plain_one_beside_it_does() {
    let s = cfg("[shell.top]\nauto-hide = true\n[shell.left]\nstate = \"band\"\n").worn();
    assert_eq!(reserved(&s, &mon()), [0.0, 60.0, 0.0, 0.0]);
    let wants = appbar_wants(&[(MonitorId(1), (0, 0, 2000, 1000), 96)], &s, 1.0);
    assert_eq!(wants.iter().map(|w| w.side).collect::<Vec<_>>(), [Left]);
    assert!(appbar_wants(&[(MonitorId(1), (0, 0, 2000, 1000), 96)], &cfg(ALL).worn(), 1.0).is_empty());
}

#[test]
fn a_band_slides_whole_and_away_there_is_nothing_of_it() {
    let s = cfg(ALL).worn();
    let away = layout_out(&s, &mon(), [0.0; 4]);
    assert_eq!(away.edges, [None; 4], "no line is left at the edge");
    assert_eq!((away.hole.l, away.hole.t, away.hole.r, away.hole.b), (0.0, 0.0, 2000.0, 1000.0));
    assert_eq!(layout_out(&s, &mon(), [1.0; 4]), layout(&s, &mon()));
    let half = layout_out(&s, &mon(), [0.5, 1.0, 1.0, 0.5]);
    let at = |side: Side| half.edges[side as usize].map(|b| (b.l, b.t, b.r, b.b)).unwrap();
    assert_eq!(at(Top), (0.0, -16.0, 2000.0, 16.0));
    assert_eq!(at(Bottom), (0.0, 984.0, 2000.0, 1016.0));
    assert_eq!(at(Left), (0.0, 16.0, 60.0, 984.0), "a side band begins where the top one ends now");
}

// ---- coming out and going back ----

fn drawers(text: &str) -> Drawers {
    let mut d = Drawers::new(1.0);
    d.apply_shell(&cfg(text).worn());
    d
}

const THICK: [f32; 4] = [32.0, 60.0, 10.0, 32.0];

/// The pointer at `at` at `now`; whether `side` is on its way out.
fn point(d: &mut Drawers, side: Side, at: Option<(f32, f32)>, now: f64) -> bool {
    d.hover_bands(at, SCREEN, 1.0, THICK, false, now);
    d.band_out(side)
}

fn edge_of(side: Side) -> (f32, f32) {
    match side {
        Top => (1000.0, 0.0),
        Bottom => (1000.0, 999.0),
        Left => (0.0, 500.0),
        Right => (1999.0, 500.0),
    }
}

#[test]
fn a_plain_edge_is_always_out_and_watches_nothing() {
    let mut d = drawers("");
    assert_eq!(d.bands(0.0), [1.0; 4]);
    assert!(!d.hides() && !d.watching_bands());
    assert!(point(&mut d, Top, Some((1000.0, 500.0)), 0.0));
}

#[test]
fn every_edge_waits_the_hover_delay_comes_out_and_goes_when_left() {
    for side in SIDES {
        let mut d = drawers(ALL);
        assert_eq!(d.bands(0.0)[side as usize], 0.0, "{side:?} begins away");
        assert!(!point(&mut d, side, Some(edge_of(side)), 0.0), "{side:?} waits");
        assert!(d.watching_bands(), "a pointer at rest is looked at again");
        assert!(!point(&mut d, side, Some(edge_of(side)), 149.0));
        assert!(point(&mut d, side, Some(edge_of(side)), 150.0), "{side:?} comes out");
        assert!(d.moving(200.0) && d.bands(5000.0)[side as usize] == 1.0);
        let on = |k: f32| match side {
            Top => (1000.0, k),
            Bottom => (1000.0, 1000.0 - k),
            Left => (k, 500.0),
            Right => (2000.0 - k, 500.0),
        };
        assert!(point(&mut d, side, Some(on(THICK[side as usize] - 1.0)), 5000.0), "{side:?} stays under the pointer");
        assert!(!point(&mut d, side, Some(on(THICK[side as usize] + 2.0)), 5100.0), "{side:?} goes when left");
        assert_eq!(d.bands(9000.0)[side as usize], 0.0);
        assert!(!d.watching_bands() && !d.moving(9000.0), "away, it asks for no frame");
    }
}

#[test]
fn a_pointer_that_only_crosses_the_edge_brings_nothing() {
    let mut d = drawers(ALL);
    point(&mut d, Top, Some((1000.0, 0.0)), 0.0);
    point(&mut d, Top, Some((1000.0, 300.0)), 60.0);
    assert!(!point(&mut d, Top, Some((1000.0, 0.0)), 160.0), "the wait begins again");
    assert!(!point(&mut d, Top, None, 400.0), "nor one gone to another monitor");
}

#[test]
fn a_corner_belongs_to_the_hot_corner() {
    for at in [(0.0, 0.0), (1999.0, 0.0), (0.0, 999.0), (1999.0, 999.0)] {
        let mut d = drawers(ALL);
        for now in [0.0, 200.0, 400.0] {
            d.hover_bands(Some(at), SCREEN, 1.0, THICK, false, now);
        }
        assert!(SIDES.iter().all(|s| !d.band_out(*s)), "{at:?}");
    }
}

#[test]
fn a_band_on_its_way_back_returns_at_once_under_the_pointer() {
    let mut d = drawers(ALL);
    point(&mut d, Top, Some((1000.0, 0.0)), 0.0);
    point(&mut d, Top, Some((1000.0, 0.0)), 200.0);
    assert!(!point(&mut d, Top, Some((1000.0, 500.0)), 3000.0));
    assert!(point(&mut d, Top, Some((1000.0, 2.0)), 3010.0), "what is still seen of it is under the pointer");
}

#[test]
fn an_open_drawer_and_a_press_in_hand_keep_it_and_bring_out_nothing() {
    let mut d = drawers(ALL);
    d.set_edge(Kind::Calendar, Top);
    d.open(Kind::Calendar, Why::Asked { visited: false }, 0.0);
    assert!(!point(&mut d, Top, Some((1000.0, 500.0)), 300.0), "a drawer opened by a key comes alone");
    d.close(Kind::Calendar, 300.0);
    point(&mut d, Top, Some((1000.0, 0.0)), 1000.0);
    point(&mut d, Top, Some((1000.0, 0.0)), 1200.0);
    d.open(Kind::Calendar, Why::Asked { visited: false }, 1300.0);
    assert!(point(&mut d, Top, Some((1000.0, 300.0)), 2000.0), "the drawer hangs from it");
    assert!(d.watching_bands());
    d.close(Kind::Calendar, 2100.0);
    d.hover_bands(Some((1000.0, 300.0)), SCREEN, 1.0, THICK, true, 2200.0);
    assert!(d.band_out(Top), "a slider or a carried task is in hand");
    assert!(!point(&mut d, Top, Some((1000.0, 300.0)), 2300.0));
    // What came by itself - the volume - keeps nothing.
    point(&mut d, Top, Some((1000.0, 0.0)), 4000.0);
    point(&mut d, Top, Some((1000.0, 0.0)), 4200.0);
    d.set_edge(Kind::Osd, Top);
    d.event_osd(4300.0);
    assert!(!point(&mut d, Top, Some((1000.0, 300.0)), 4400.0));
}

#[test]
fn a_drawer_in_a_skins_own_form_keeps_the_band_it_hangs_from() {
    let c = Config::parse("[shell]\nskin = \"notch\"\ndashboard = true\n[shell.top]\nauto-hide = true\n");
    let mut d = Drawers::new(1.0);
    d.apply_shell(&c.worn());
    point(&mut d, Top, Some((1000.0, 0.0)), 0.0);
    point(&mut d, Top, Some((1000.0, 0.0)), 200.0);
    d.toggle(Kind::Dashboard, 300.0);
    point(&mut d, Top, Some((1000.0, 300.0)), 400.0);
    assert!(d.band_out(Top));
}

#[test]
fn with_animations_off_it_is_there_and_gone_at_once() {
    let mut d = Drawers::new(0.0);
    d.apply_shell(&cfg("[shell]\nhover-delay = 0\n[shell.top]\nauto-hide = true\n").worn());
    assert!(point(&mut d, Top, Some((1000.0, 0.0)), 0.0));
    assert_eq!((d.bands(0.0)[0], d.moving(0.0)), (1.0, false));
    point(&mut d, Top, Some((1000.0, 500.0)), 1.0);
    assert_eq!((d.bands(1.0)[0], d.moving(1.0)), (0.0, false));
}

#[test]
fn switching_it_on_and_off_live_moves_the_band_and_leaves_none_behind() {
    let mut d = drawers("");
    d.apply_shell(&cfg("[shell.top]\nauto-hide = true\n").worn());
    assert_eq!(d.bands(f64::MAX)[0], 0.0);
    d.apply_shell(&cfg("").worn());
    assert_eq!(d.bands(f64::MAX), [1.0; 4]);
    assert!(!d.watching_bands());
}

#[test]
fn the_hook_hears_the_edges_of_every_monitor_and_nothing_between() {
    use niriwin::model::geom::Rect;
    let two = [Rect { x: 0.0, y: 0.0, w: 2000.0, h: 1000.0 }, Rect { x: 0.0, y: -800.0, w: 1200.0, h: 800.0 }];
    for (p, hears) in [((500.0, 500.0), false), ((500.0, 0.0), true), ((500.0, -1.0), true), ((500.0, -400.0), false), ((1999.0, 500.0), true), ((1500.0, -5.0), true)] {
        assert_eq!(at_edge(p, &two), hears, "{p:?}");
    }
}
