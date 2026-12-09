//! **The Amber painter on the side and bottom edges** (one-shell ticket 05): in the Bar layout a
//! widget on the left, right or bottom band is drawn by the preset painter (horizontal form on the
//! bottom, vertical on the sides), records its own hit box, and answers presses with its slots.
//! Needs a hardware Direct3D device, as the program does.


use niriwin::model::actions::Action;
use niriwin::model::bar::{pill, BarSnapshot, ShelfView};
use niriwin::model::bar_widgets::Button;
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::events::{BarSpot, DomainEvent, OverlaySurface};
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::shell::bar_data::{self, Data, Media};
use niriwin::shell::frame::{self, LocalTime};
use niriwin::shell::gpu::Gpu;

use crate::PROGRAM as ONE;
const W: i32 = 1000;
const H: i32 = 700;
const T: i32 = 60;

fn gpu() -> Gpu {
    let _ = niriwin::shell::icon_font::resolve();
    frame::fix_time(Some(LocalTime { year: 2026, month: 1, day: 15, weekday: 4, hour: 14, minute: 32 }));
    niriwin::shell::widgets::preset::fix_clock("14:32");
    Gpu::create(&std::env::temp_dir()).expect("a hardware device")
}

fn snap(monitor: MonitorId) -> BarSnapshot {
    let w = |i| WindowId(i);
    BarSnapshot {
        monitor,
        pills: vec![pill("1".into(), true, &[(w(1), vec![None])]), pill("2".into(), false, &[])],
        floats: vec![],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 3 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

const SIDES: [&str; 3] = ["left", "right", "bottom"];
// The monitors here are numbered from 61000: a monitor's widget state outlives a test, and in the one
// test process `shell_golden` draws on 13xx and 14xx after these clicks.

/// The Bar layout with `widgets` (a TOML list body) on `side`, drawn once; the pixels.
fn draw(gpu: &Gpu, monitor: u64, side: &str, widgets: &str) -> Vec<u8> {
    bar_data::freeze(Data { media: Some(Some(Media { title: "Says".into(), artist: "Nils".into(), playing: true, ..Media::default() })), ..Data::default() });
    let toml = format!("[shell]\nkind = \"bar\"\n[shell.{side}]\nstate = \"band\"\nthickness = {T}\nwidgets = [ {widgets} ]\n");
    let cfg = Config::parse(&toml);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let monitor = MonitorId(monitor);
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_desk(None);
    niriwin::shell::bar::show(snap(monitor));
    {
        let mut st = frame::state();
        st.settings.shell = cfg.shell_settings();
        st.snaps = vec![snap(monitor)];

        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
    }
    gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, 0.0)).expect("a frame")
}

fn in_band(side: &str, r: (i32, i32, i32, i32)) -> bool {
    match side {
        "left" => r.2 <= T && r.1 >= 40,
        "right" => r.0 >= W - T && r.1 >= 40,
        _ => r.1 >= H - T,
    }
}

/// The hit box of the one widget put on `side` (the top bar keeps its own default widgets).
fn rect_on(monitor: u64, side: &str) -> Option<(i32, i32, i32, i32)> {
    niriwin::shell::widgets::preset::widget_rects(MonitorId(monitor)).into_iter().map(|(_, r)| r).find(|r| in_band(side, *r))
}

fn px(p: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * W + x) * 4) as usize;
    [p[i], p[i + 1], p[i + 2], p[i + 3]]
}

fn inked(p: &[u8], r: (i32, i32, i32, i32)) -> bool {
    let bg = px(p, r.0, r.1);
    (r.0..r.2).any(|x| (r.1..r.3).any(|y| px(p, x, y) != bg))
}

fn acts() -> Vec<Action> {
    frame::pump(0)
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

fn done() {
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

#[test]
fn a_widget_on_each_edge_is_drawn_by_the_preset_painter_in_its_band_with_a_hit_box() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in SIDES.iter().enumerate() {
        for kind in ["clock", "media", "workspaces", "sysmon", "quick-settings"] {
            let monitor = 61000 + (n * 10) as u64 + kind.len() as u64;
            let p = draw(&gpu, monitor, side, &format!("{{ kind = \"{kind}\", zone = \"center\" }}"));
            let r = rect_on(monitor, side).unwrap_or_else(|| panic!("{kind} on {side}: no hit box in its band"));
            assert!(inked(&p, r), "{kind} on {side} drew nothing");
        }
    }
    done();
}

#[test]
fn a_widget_with_no_icon_shows_a_glyph_on_every_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in SIDES.iter().enumerate() {
        let monitor = 61200 + n as u64;
        let p = draw(&gpu, monitor, side, "{ kind = \"custom\", zone = \"center\", command = \"x\" }");
        let r = rect_on(monitor, side).expect("a hit box");
        assert!(inked(&p, r), "an icon-less button on {side} is blank");
    }
    done();
}

#[test]
fn every_button_and_the_wheel_on_a_widget_of_each_edge_do_what_its_slots_say() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in SIDES.iter().enumerate() {
        let monitor = 61300 + n as u64;
        draw(
            &gpu,
            monitor,
            side,
            "{ kind = \"clock\", zone = \"center\", left = \"toggle-overview\", middle = \"focus-column-left\", right = \"focus-column-right\", wheel-up = \"workspace-up\" }",
        );
        let r = rect_on(monitor, side).expect("a hit box");
        let (x, y) = (((r.0 + r.2) / 2) as f32, ((r.1 + r.3) / 2) as f32);
        let id = MonitorId(monitor);
        for (b, want) in [
            (Button::Left, Action::ToggleOverview),
            (Button::Middle, Action::FocusColumnLeft),
            (Button::Right, Action::FocusColumnRight),
            (Button::WheelUp, Action::WorkspaceUp),
        ] {
            assert!(frame::edge_input(id, x, y, b), "{side}: {b:?} not taken");
            assert_eq!(acts(), vec![want], "{side}: {b:?}");
        }
    }
    done();
}

#[test]
fn an_unbound_click_on_a_workspace_pill_lands_on_it_on_every_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in SIDES.iter().enumerate() {
        let monitor = 61400 + n as u64;
        draw(&gpu, monitor, side, "{ kind = \"workspaces\", zone = \"center\" }");
        let id = MonitorId(monitor);
        let r = rect_on(monitor, side).expect("a hit box");
        let (x, y) = (((r.0 + r.2) / 2) as f32, ((r.1 + r.3) / 2) as f32);
        // Whichever pill is under the centre, the press is the widget's own and is taken.
        assert!(frame::edge_input(id, x, y, Button::Left), "{side}: the pill's own click");
    }
    done();
}
