//! **A crowded zone collapses into "+N"** (one-shell ticket 06): the widgets that do not fit the
//! band stand behind a pill at the end of their zone; a click on the pill opens a drawer out of
//! the band with those widgets, and a click on one of them does what a click on it would. Drawn
//! offscreen by the monitor's own entry, pressed through the catcher's input. Needs a hardware
//! Direct3D device, as the goldens do.

use std::sync::Mutex;

use niriwin::model::actions::Action;
use niriwin::model::bar::{BarSnapshot, ShelfView};
use niriwin::model::bar_widgets::Button;
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::drawers::Kind;
use niriwin::model::events::{BarSpot, DomainEvent, OverlaySurface};
use niriwin::model::ids::MonitorId;
use niriwin::model::intents::Motion;
use niriwin::shell::frame::{self, panels, Hit};
use niriwin::shell::gpu::Gpu;

static ONE: Mutex<()> = Mutex::new(());
const W: i32 = 250;
const H: i32 = 240;

/// Six clocks in one zone of a 36 px top band, 250 px wide: they cannot all stand. The last is the
/// one with a binding.
const TOML: &str = "[shell]\nkind = \"custom\"\n[shell.top]\nstate = \"band\"\nthickness = 36\nwidgets = [\n\
  { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" },\n\
  { kind = \"clock\", zone = \"left\" }, { kind = \"clock\", zone = \"left\" },\n\
  { kind = \"clock\", zone = \"left\", left = \"toggle-overview\" },\n]\n";

fn acts(events: Vec<DomainEvent>) -> Vec<Action> {
    events
        .into_iter()
        .filter_map(|e| match e {
            DomainEvent::Overlay { event, .. } => match event.surface {
                OverlaySurface::Bar { spot: BarSpot::Act(a), .. } => Some(a),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn a_click_on_the_plus_n_pill_opens_a_drawer_whose_widgets_act() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let _ = niriwin::shell::icon_font::resolve();
    niriwin::shell::widgets::preset::fix_clock("14:32");
    let gpu = Gpu::create(&std::env::temp_dir()).expect("this test needs a hardware Direct3D device");
    let monitor = MonitorId(2200);
    let cfg = Config::parse(TOML);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    niriwin::shell::bar::configure(&cfg);
    niriwin::shell::bar::show(BarSnapshot {
        monitor,
        pills: vec![],
        floats: vec![],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 0 }),
        motion: Motion::Workspace { dy: 0.0 },
    });
    niriwin::shell::motion::set_anim_scale(0.0);
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.settings.shell = cfg.shell_settings();
        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
    }
    let paint = |now: f64| gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, now)).expect("a frame");
    paint(0.0);
    // The band holds some of the clocks and the pill behind them; the bound one is not among them.
    let rects = niriwin::shell::widgets::preset::widget_rects(monitor);
    let (pill, shown) = rects.split_last().expect("slots");
    assert!(shown.len() < 5 && shown.iter().all(|(i, _)| *i < 5), "the clocks that fit stand, the last waits: {rects:?}");
    assert_eq!(pill.0, shown.len(), "the pill is named by the first widget behind it");
    let (l, t, r, b) = pill.1;
    let (x, y) = ((l + r) as f32 / 2.0, (t + b) as f32 / 2.0);

    // Clicking the pill opens the overflow drawer, with a row for each hidden widget.
    assert!(frame::edge_input(monitor, x, y, Button::Left));
    assert_eq!(frame::widget_kind(), Some(Kind::Overflow));
    paint(1_000_000.0);
    let hidden = 5 - shown.len() + 1;
    let rows: Vec<u8> = frame::state().mons[0]
        .hits
        .iter()
        .filter_map(|(_, h)| match h {
            Hit::Panel(panels::Ctl::Overflow(i)) => Some(*i),
            _ => None,
        })
        .collect();
    assert_eq!(rows.len(), hidden, "a row for each widget that did not fit: {rows:?}");
    assert!(rows.contains(&5), "the bound clock is one of them");

    // Clicking its row does what clicking the widget does, and the drawer goes.
    panels::click(panels::Ctl::Overflow(5));
    assert_eq!(acts(frame::pump(0)), vec![Action::ToggleOverview]);
    assert_eq!(frame::widget_kind(), None, "the drawer closes");
    // The pill again: it opens, and a second press closes it.
    assert!(frame::edge_input(monitor, x, y, Button::Left));
    assert_eq!(frame::widget_kind(), Some(Kind::Overflow));
    assert!(frame::edge_input(monitor, x, y, Button::Left));
    assert_eq!(frame::widget_kind(), None);
    // The pill has no binding of its own: a middle press is its own, an unbound wheel the frame's.
    assert!(frame::edge_input(monitor, x, y, Button::Middle));
    assert!(acts(frame::pump(0)).is_empty());
    assert!(!frame::edge_input(monitor, x, y, Button::WheelUp));
    niriwin::shell::motion::set_anim_scale(1.0);
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

#[test]
fn the_overflow_drawer_lists_each_hidden_widget_by_name() {
    let names: Vec<String> =
        panels::plan(Kind::Overflow, "4:clock,5:power").items.into_iter().filter(|i| i.hit.is_some()).map(|i| i.name).collect();
    assert_eq!(names, ["Clock", "Power"]);
}
