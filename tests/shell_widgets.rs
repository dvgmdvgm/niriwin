//! **The shell's edges on the monitor's own picture** (unified-shell ticket 11, one-shell ticket 14):
//! the one widget painter draws every edge offscreen and the catcher's input reaches the widgets'
//! bindings. Needs a hardware Direct3D device, as the program does.

use std::sync::Mutex;

use niriwin::model::bar::{pill, BarSnapshot, ShelfView};
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::shell::bar_data::{self, Battery, Data, Media};
use niriwin::shell::frame::{self, LocalTime};
use niriwin::shell::gpu::Gpu;

static ONE: Mutex<()> = Mutex::new(());
const W: i32 = 1000;
const H: i32 = 700;

fn gpu() -> Gpu {
    let _ = niriwin::shell::icon_font::resolve();
    frame::fix_time(Some(LocalTime { year: 2026, month: 1, day: 15, weekday: 4, hour: 14, minute: 32 }));
    Gpu::create(&std::env::temp_dir()).expect("a hardware device")
}

fn data() -> Data {
    Data {
        cpu: Some(12.0),
        ram: Some(41.0),
        battery: Some(Some(Battery { percent: 82, charging: false, minutes_left: Some(220) })),
        volume: Some((64, false)),
        media: Some(Some(Media { title: "Says".into(), artist: "Nils Frahm".into(), playing: true, ..Media::default() })),
        layout: Some("EN".into()),
        ..Data::default()
    }
}

fn snap() -> BarSnapshot {
    let w = |i| WindowId(i);
    BarSnapshot {
        monitor: MonitorId(1),
        pills: vec![pill("1".into(), true, &[(w(1), vec![Some("C:\\Windows\\explorer.exe".into())])]), pill("2".into(), false, &[])],
        floats: vec![(w(9), Some("C:\\Windows\\System32\\notepad.exe".into()))],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 3 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

fn ink(px: &[u8], at: niriwin::model::frame::Box2, bg: [u8; 4]) -> bool {
    (at.t as i32..at.b as i32).any(|y| {
        (at.l as i32..at.r as i32).any(|x| {
            let i = ((y * W + x) * 4) as usize;
            px[i..i + 4] != bg
        })
    })
}

/// The monitor's own entry: a custom shell with a clock bound on the bottom edge and one on the
/// left, drawn by `frame::paint_offscreen`, then pressed through the catcher's input.
#[test]
fn the_monitors_picture_draws_the_other_edges_and_their_presses_reach_the_bindings() {
    use niriwin::model::actions::Action;
    use niriwin::model::bar_widgets::Button;
    use niriwin::model::events::{BarSpot, DomainEvent, OverlaySurface};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let toml = "[shell]\nkind = \"custom\"\n\
        [shell.bottom]\nstate = \"band\"\nthickness = 60\nwidgets = [ { kind = \"clock\", zone = \"center\", left = \"toggle-overview\", wheel-up = \"focus-column-left\" } ]\n\
        [shell.left]\nstate = \"band\"\nthickness = 60\nwidgets = [ { kind = \"clock\", zone = \"center\", right = \"toggle-overview\" } ]\n";
    let s = Config::parse(toml).shell_settings();
    let monitor = MonitorId(777);
    niriwin::shell::bar::show(BarSnapshot { monitor, ..snap() });
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.settings.shell = s;
        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
    }
    let px = gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, 0.0)).expect("a frame");
    let (bottom, left) = {
        let st = frame::state();
        let m = &st.mons[0];
        assert!(m.region.iter().any(|r| r.contains(500.0, H as f32 - 30.0)), "the catcher covers the bottom band");
        assert!(m.region.iter().any(|r| r.contains(30.0, 300.0)), "and the left band");
        let _ = m;
        // The preset painter draws these edges: its hit boxes are the slots.
        let r = niriwin::shell::widgets::preset::widget_rects(monitor);
        let at = |pick: &dyn Fn(&(i32, i32, i32, i32)) -> bool| {
            let (_, (l, t, r, b)) = *r.iter().find(|(_, q)| pick(q)).expect("a slot");
            niriwin::model::frame::Box2::new(l as f32, t as f32, r as f32, b as f32)
        };
        (at(&|q| q.1 >= H - 60), at(&|q| q.2 <= 60))
    };
    assert!(bottom.t >= H as f32 - 60.0, "the clock stands in the bottom band: {bottom:?}");
    let bg = [px[0], px[1], px[2], px[3]];
    assert!(ink(&px, bottom, bg), "ink below the hole");
    let centre = |b: niriwin::model::frame::Box2| ((b.l + b.r) / 2.0, (b.t + b.b) / 2.0);
    let acts = |events: Vec<DomainEvent>| -> Vec<Action> {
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
    };
    let (x, y) = centre(bottom);
    assert!(frame::edge_input(monitor, x, y, Button::Left));
    assert_eq!(acts(frame::pump(0)), vec![Action::ToggleOverview]);
    assert!(frame::edge_input(monitor, x, y, Button::WheelUp));
    assert_eq!(acts(frame::pump(0)), vec![Action::FocusColumnLeft]);
    assert!(frame::edge_input(monitor, x, y, Button::Middle), "an unbound button on a widget is still its own");
    assert!(acts(frame::pump(0)).is_empty());
    assert!(frame::edge_input(monitor, x, y, Button::WheelDown), "an unbound wheel falls to the zone's (brightness-down)");
    let (x, y) = centre(left);
    assert!(frame::edge_input(monitor, x, y, Button::Right));
    assert_eq!(acts(frame::pump(0)), vec![Action::ToggleOverview]);
    assert!(!frame::edge_input(monitor, 500.0, 300.0, Button::Left), "the hole is no widget");
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

/// Today's Bar layout with a clock bound on the left band: the catcher routes a press there to the
/// frame, which answers with the binding (ticket 03: a side band's widget was dead under the bar).
#[test]
fn a_click_on_a_side_band_widget_in_the_bar_layout_reaches_its_binding() {
    use niriwin::model::actions::Action;
    use niriwin::model::bar_widgets::Button;
    use niriwin::model::events::{BarSpot, DomainEvent, OverlaySurface};
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{WM_LBUTTONUP, WM_MOUSEMOVE};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let toml = "[shell]\nkind = \"bar\"\n\
        [shell.left]\nstate = \"band\"\nthickness = 60\nwidgets = [ { kind = \"clock\", zone = \"center\", left = \"toggle-overview\" } ]\n";
    let monitor = MonitorId(778);
    niriwin::shell::bar::show(BarSnapshot { monitor, ..snap() });
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.settings.shell = Config::parse(toml).shell_settings();
        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
    }
    gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, 0.0)).expect("a frame");
    // The clock on the left band (the top bar keeps its own default widgets).
    let (_, (l, t, r, b)) = *niriwin::shell::widgets::preset::widget_rects(monitor).iter().find(|(_, q)| q.2 <= 60 && q.1 >= 40).expect("a slot");
    let (x, y) = ((l + r) as f32 / 2.0, (t + b) as f32 / 2.0);
    let l = LPARAM(((y as isize) << 16) | x as isize);

    assert!(frame::takes_mouse(HWND(std::ptr::null_mut()), WM_LBUTTONUP, l), "the frame takes a press on the band's widget");
    assert!(frame::takes_mouse(HWND(std::ptr::null_mut()), WM_MOUSEMOVE, l), "and its hover");
    assert!(frame::edge_input(monitor, x, y, Button::Left));
    let acts: Vec<Action> = frame::pump(0)
        .into_iter()
        .filter_map(|e| match e {
            DomainEvent::Overlay { event, .. } => match event.surface {
                OverlaySurface::Bar { spot: BarSpot::Act(a), .. } => Some(a),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(acts, vec![Action::ToggleOverview]);
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

/// A custom layout with only a left rim: the rim is drawn and the catcher takes it, though it holds no
/// widget and the top edge is off (unified-shell review, finding 4).
#[test]
fn a_custom_layout_with_only_a_left_rim_draws_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let s = Config::parse("[shell]
kind = \"custom\"
[shell.left]
state = \"rim\"
").shell_settings();
    let monitor = MonitorId(779);
    frame::set_hosting(true);
    niriwin::shell::bar::configure(&Config::parse("[shell]
kind = \"custom\"
[shell.left]
state = \"rim\"
"));
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.settings.shell = s;
        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
    }
    let px = gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, 0.0)).expect("a frame");
    let alpha = |x: i32, y: i32| px[((y * W + x) * 4 + 3) as usize];
    assert!(alpha(4, 300) > 0, "the rim has ink");
    assert_eq!(alpha(500, 300), 0, "the hole has none");
    let rows: Vec<i32> = (0..H).filter(|y| alpha(500, *y) > 0).collect();
    assert_eq!(rows, Vec::<i32>::new(), "the top is off, and nothing else stands in the hole");
    assert!(frame::state().mons[0].region.iter().any(|r| r.contains(4.0, 300.0)), "the catcher takes the rim");
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

/// The top band repaints for every picture it shows: a float or the Shelf count changing is one,
/// the model's motion riding along is not (unified-shell review, finding 9).
#[test]
fn a_snapshot_that_draws_differently_is_a_new_picture() {
    let a = snap();
    let mut floats = snap();
    floats.floats.clear();
    let mut shelf = snap();
    shelf.shelf = Some(ShelfView { at: ShelfButton::Right, count: 4 });
    let mut motion = snap();
    motion.motion = Motion::Workspace { dy: 1.0 };
    assert!(frame::same_picture(&a, &snap()) && frame::same_picture(&a, &motion));
    assert!(!frame::same_picture(&a, &floats) && !frame::same_picture(&a, &shelf));
}

// ---- widget-looks ticket 15: the painters' review items ----


/// The top band is on the monitor's own picture, its widgets on the one painter, its rectangle in
/// the catcher's region and its presses the bindings' (unified-shell ticket 14).
#[test]
fn the_top_band_is_drawn_by_the_picture_and_its_widgets_take_presses() {
    use niriwin::model::actions::Action;
    use niriwin::model::bar_widgets::Button;
    use niriwin::model::events::{BarSpot, DomainEvent, OverlaySurface};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let cfg = Config::parse(
        "[shell.top]\nwidgets = [ { kind = \"clock\", zone = \"center\", left = \"toggle-overview\", wheel-up = \"focus-column-left\" } ]\n",
    );
    let monitor = MonitorId(780);
    niriwin::shell::bar::configure(&cfg);
    niriwin::shell::bar::show(BarSnapshot { monitor, ..snap() });
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        st.settings.shell = cfg.shell_settings();
        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
    }
    let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 0.0);
    let _ = gpu.kit.offscreen(W as u32, H as u32, draw);
    let _px = gpu.kit.offscreen(W as u32, H as u32, draw).expect("a frame");
    assert!(frame::state().mons[0].region.iter().any(|r| r.contains(500.0, 10.0)), "the catcher covers the top band");
    let (_, (l, t, r, b)) = niriwin::shell::widgets::preset::widget_rects(monitor).into_iter().find(|(_, q)| q.3 <= 32).expect("the clock stands in the top band");
    let (x, y) = ((l + r) as f32 / 2.0, (t + b) as f32 / 2.0);
    let acts = |events: Vec<DomainEvent>| -> Vec<Action> {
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
    };
    assert!(frame::edge_input(monitor, x, y, Button::Left));
    assert_eq!(acts(frame::pump(0)), vec![Action::ToggleOverview]);
    assert!(frame::edge_input(monitor, x, y, Button::WheelUp));
    assert_eq!(acts(frame::pump(0)), vec![Action::FocusColumnLeft]);
    assert!(frame::edge_input(monitor, x, y, Button::WheelDown), "an unbound wheel falls to the zone's (volume-down)");
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

/// A Workspaces widget with a count of its own shows that many workspaces: the page of the active
/// one, so the widget is shorter than the one that shows them all.
#[test]
fn a_workspaces_widget_shows_the_count_it_was_given() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let width = |extra: &str, id: u64| {
        let cfg = Config::parse(&format!("[shell.top]\nwidgets = [ {{ kind = \"workspaces\", zone = \"left\"{extra} }} ]\n"));
        let monitor = MonitorId(id);
        niriwin::shell::bar::configure(&cfg);
        niriwin::shell::bar::show(BarSnapshot { monitor, ..snap() });
        niriwin::shell::widgets::preset::fix_desk(None);
        {
            let mut st = frame::state();
            st.settings.shell = cfg.shell_settings();
            st.mons.clear();
            st.mons.push(frame::Mon::offscreen(monitor, W, H, 1.0));
        }
        let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 0.0);
        let _ = gpu.kit.offscreen(W as u32, H as u32, draw);
        let _ = gpu.kit.offscreen(W as u32, H as u32, draw);
        let (_, (l, _, r, _)) = niriwin::shell::widgets::preset::widget_rects(monitor).into_iter().next().expect("the workspaces");
        r - l
    };
    let all = width("", 781);
    let one = width(", workspaces = 1", 782);
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
    assert!(one < all, "one workspace's page ({one}) is narrower than all of them ({all})");
}
