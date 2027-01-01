//! **The tray, network, Bluetooth, battery and active-window popouts are widget panels** (one-shell
//! ticket 11): they open from the Tray, Status and Window-title widgets wherever those stand, by the
//! widget's panel open mode, placed by its edge and zone. The first tests are the model's; the rest
//! need a hardware Direct3D device, as the program does.

use std::sync::Arc;

use niriwin::model::bar::{pill, BarSnapshot};
use niriwin::model::bar_widgets::{Button, Kind, Panel};
use niriwin::model::config::Config;
use niriwin::model::ids::{MonitorId, WindowId};
use niriwin::model::intents::Motion;
use niriwin::model::shell_config::Side;
use niriwin::model::shell_pointer::panel_under;
use niriwin::model::shell_slots::{Form, Slot};
use niriwin::model::frame::Box2;
use niriwin::shell::bar_data::{self, Data};
use niriwin::shell::frame::tray_link::{self, TrayItem};
use niriwin::shell::frame::{self, LocalTime};
use niriwin::shell::gpu::Gpu;

fn slot(kind: Kind, side: Side, at: Box2) -> Slot {
    Slot { index: 0, kind, side, zone: niriwin::model::bar_widgets::Zone::Right, form: Form::Inline, at, step: 0, floats: 0, open: kind.default_open(), more: vec![] }
}

#[test]
fn the_tray_status_and_title_widgets_have_panels_and_each_popout_its_own_item() {
    assert_eq!(Kind::Tray.panel(), Some(Panel::Tray));
    assert_eq!(Kind::Status.panel(), Some(Panel::Network));
    assert_eq!(Kind::FocusedTitle.panel(), Some(Panel::ActiveWindow));
    let items: Vec<_> = [Panel::Tray, Panel::Network, Panel::Bluetooth, Panel::Battery, Panel::ActiveWindow, Panel::TrayMenu(7)].map(|p| p.popout_item()).into();
    assert!(items.iter().all(|i| i.is_some()), "{items:?}");
    let mut sorted = items.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), items.len(), "one id each: {items:?}");
    assert_eq!(Panel::Calendar.popout_item(), None, "the older panels are drawers of their own");
}

#[test]
fn a_press_on_the_status_widget_asks_for_the_panel_of_the_glyph_under_it() {
    let row = slot(Kind::Status, Side::Top, Box2::new(100.0, 0.0, 190.0, 30.0));
    let column = slot(Kind::Status, Side::Left, Box2::new(0.0, 100.0, 30.0, 190.0));
    for (x, y, want) in [(110.0, 15.0, Panel::Network), (145.0, 15.0, Panel::Bluetooth), (180.0, 15.0, Panel::Battery)] {
        assert_eq!(panel_under(&row, x, y), Some(want), "along a row at {x}");
    }
    for (x, y, want) in [(15.0, 110.0, Panel::Network), (15.0, 145.0, Panel::Bluetooth), (15.0, 180.0, Panel::Battery)] {
        assert_eq!(panel_under(&column, x, y), Some(want), "down a column at {y}");
    }
    let tray = slot(Kind::Tray, Side::Left, Box2::new(0.0, 100.0, 30.0, 190.0));
    assert_eq!(panel_under(&tray, 15.0, 180.0), Some(Panel::Tray));
    assert_eq!(panel_under(&slot(Kind::Workspaces, Side::Top, Box2::default()), 0.0, 0.0), None);
}

// ---- the shell ----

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
    BarSnapshot {
        monitor,
        pills: vec![pill("1".into(), true, &[(WindowId(1), vec![None])])],
        floats: vec![],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: None,
        motion: Motion::Workspace { dy: 0.0 },
    }
}

fn icon(key: u64) -> TrayItem {
    let px: Vec<u8> = (0..16 * 16).flat_map(|_| [0u8, 0, 255, 255]).collect();
    TrayItem { key, program: format!("p{key}.exe"), entry: format!("p{key}.exe#1"), tip: String::new(), bgra: Some((16, 16, Arc::new(px))) }
}

/// The Bar layout with `widgets` (a TOML list body) on `side`, drawn once.
fn stage(gpu: &Gpu, monitor: u64, side: &str, widgets: &str) -> MonitorId {
    bar_data::freeze(Data::default());
    let toml = format!("[shell]\nkind = \"bar\"\n[shell.{side}]\nstate = \"band\"\nthickness = {T}\nwidgets = [ {widgets} ]\n");
    let cfg = Config::parse(&toml);
    assert!(cfg.diagnostics.is_empty(), "{:?}", cfg.diagnostics);
    let id = MonitorId(monitor);
    niriwin::shell::bar::configure(&cfg);
    frame::set_hosting(true);
    niriwin::shell::widgets::preset::fix_desk(None);
    niriwin::shell::bar::show(snap(id));
    {
        let mut st = frame::state();
        st.settings.shell = cfg.shell_settings();
        st.snaps = vec![snap(id)];
        st.mons.clear();
        st.mons.push(frame::Mon::offscreen(id, W, H, 1.0));
    }
    paint(gpu, id);
    id
}

fn paint(gpu: &Gpu, id: MonitorId) {
    gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, id, 1.0e9)).expect("a frame");
}

fn in_band(side: &str, r: (i32, i32, i32, i32)) -> bool {
    match side {
        "top" => r.3 <= T,
        "left" => r.2 <= T && r.1 >= T,
        "right" => r.0 >= W - T && r.1 >= T,
        _ => r.1 >= H - T,
    }
}

/// The widget standing on `side`'s band (the top bar's own widgets are not in the tests' way: the
/// list is the band's alone).
fn rect_on(id: MonitorId, side: &str) -> (f32, f32, f32, f32) {
    let r = niriwin::shell::widgets::preset::widget_rects(id).into_iter().map(|(_, r)| r).find(|r| in_band(side, *r)).unwrap_or_else(|| panic!("no widget on {side}"));
    (r.0 as f32, r.1 as f32, r.2 as f32, r.3 as f32)
}

/// A point `frac` of the way along the widget, centred across it.
fn along(side: &str, r: (f32, f32, f32, f32), frac: f32) -> (f32, f32) {
    if matches!(side, "left" | "right") {
        ((r.0 + r.2) / 2.0, r.1 + (r.3 - r.1) * frac)
    } else {
        (r.0 + (r.2 - r.0) * frac, (r.1 + r.3) / 2.0)
    }
}

/// The panel out on the monitor: its popout item and where its drawer stands.
fn out(id: MonitorId) -> Option<(Option<u64>, Box2)> {
    let st = frame::state();
    let m = st.mons.iter().find(|m| m.id == id)?;
    m.open_widget().map(|w| (w.item, w.at))
}

fn done() {
    tray_link::fix_items(None);
    frame::set_hosting(false);
    frame::state().settings = frame::Settings::default();
}

#[test]
fn the_status_widget_opens_network_bluetooth_and_battery_panels_from_every_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, side) in ["top", "left", "right", "bottom"].into_iter().enumerate() {
        let id = stage(&gpu, 2000 + n as u64, side, "{ kind = \"status\", zone = \"center\" }");
        let r = rect_on(id, side);
        for (frac, item) in [(1.0 / 6.0, 2), (3.0 / 6.0, 3), (5.0 / 6.0, 4)] {
            let (x, y) = along(side, r, frac);
            assert!(frame::edge_input(id, x, y, Button::Left), "{side}: the press on glyph {item} is the widget's");
            paint(&gpu, id);
            let (shown, at) = out(id).unwrap_or_else(|| panic!("{side}: nothing opened for item {item}"));
            assert_eq!(shown, Some(item), "{side}");
            // Flush against its band, on the screen's inside of it.
            let flush = match side {
                "top" => at.t,
                "left" => at.l,
                "right" => W as f32 - at.r,
                _ => H as f32 - at.b,
            };
            assert!((flush - T as f32).abs() <= 1.5, "{side}: item {item} stands {flush} from the edge, {at:?}");
            assert!(at.w() > 100.0 && at.h() > 60.0, "{side}: a drawer with a size, {at:?}");
        }
        // The glyph that is out, pressed again, closes it.
        let (x, y) = along(side, r, 5.0 / 6.0);
        assert!(frame::edge_input(id, x, y, Button::Left));
        assert_eq!(out(id), None, "{side}: the same glyph again closes");
    }
    done();
}

#[test]
fn the_tray_widgets_chevron_opens_the_curtain_from_every_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    tray_link::fix_items(Some(vec![icon(11), icon(12)]));
    for (n, side) in ["top", "left", "right", "bottom"].into_iter().enumerate() {
        let id = stage(&gpu, 2100 + n as u64, side, "{ kind = \"tray\", zone = \"center\", open = \"click\" }");
        let r = rect_on(id, side);
        let (x, y) = along(side, r, 0.97);
        assert!(frame::edge_input(id, x, y, Button::Left), "{side}: the chevron takes the press");
        paint(&gpu, id);
        assert_eq!(out(id).map(|o| o.0), Some(Some(6)), "{side}: the curtain");
    }
    done();
}

#[test]
fn a_tray_widgets_open_mode_decides_whether_hovering_it_opens_the_curtain() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    for (n, (mode, opens)) in [("hover", true), ("click", false)].into_iter().enumerate() {
        let id = stage(&gpu, 2200 + n as u64, "left", &format!("{{ kind = \"tray\", zone = \"center\", open = \"{mode}\" }}"));
        let (x, y) = along("left", rect_on(id, "left"), 0.97);
        frame::bar_hover(id, x, y);
        assert_eq!(out(id).is_some(), opens, "open = {mode}: hovering the chevron");
        if opens {
            frame::bar_hover(id, 500.0, 300.0);
            assert_eq!(out(id), None, "the pointer left both the widget and the drawer");
        }
    }
    done();
}

#[test]
fn the_tray_hosts_icon_rectangles_come_from_the_preset_painter_on_every_edge() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    tray_link::fix_items(Some(vec![icon(11), icon(12)]));
    for (n, side) in ["top", "left", "right", "bottom"].into_iter().enumerate() {
        let id = stage(&gpu, 2300 + n as u64, side, "{ kind = \"tray\", zone = \"center\" }");
        let st = frame::state();
        let m = st.mons.iter().find(|m| m.id == id).expect("the monitor");
        let keys: Vec<u64> = m.tray_rects.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, [11, 12], "{side}: each icon, by key");
        for (_, b) in &m.tray_rects {
            let r = (b.l as i32, b.t as i32, b.r as i32, b.b as i32);
            assert!(in_band(side, r), "{side}: the icon stands in its band, {b:?}");
        }
        let bar = m.tray_bar.expect("the band the widget stands in");
        assert!((bar.w().min(bar.h()) - T as f32).abs() <= 2.0, "{side}: the band, {bar:?}");
    }
    done();
}

// ---- the Tasks widget's group panel (shell-taskbar ticket 18) ----

fn tasks_widget(m: u64, extra: &str) -> String {
    use niriwin::model::tasks::Eligible;
    let w = |id: u64, exe: &str| Eligible { id: WindowId(id), exe: Some(exe.into()), title: format!("w{id}"), minimized: false, monitor: MonitorId(m) };
    niriwin::shell::task_windows::freeze(Some(vec![w(301, r"C:\x\a.exe"), w(302, r"C:\x\a.exe"), w(303, r"C:\x\b.exe")]));
    format!("{{ kind = \"tasks\", zone = \"left\", scope = \"all\"{extra} }}")
}

fn set_delay(id: MonitorId, ms: f64) {
    frame::state().mons.iter_mut().find(|m| m.id == id).expect("the monitor").drawers.hover_delay = ms;
}

#[test]
fn hovering_a_task_of_several_windows_opens_its_panel_only_after_the_hover_delay() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = stage(&gpu, 2400, "top", &tasks_widget(2400, ""));
    let (x, y) = along("top", rect_on(id, "top"), 0.15);
    set_delay(id, 1.0e12);
    frame::bar_hover(id, x, y);
    assert_eq!(out(id), None, "the delay has not run out");
    set_delay(id, 0.0);
    frame::bar_hover(id, x, y);
    // The group's panel, named by its last-active window.
    assert_eq!(out(id).map(|o| o.0), Some(Panel::Group(301).popout_item()));
    done();
}

#[test]
fn a_click_mode_tasks_widget_opens_the_panel_on_a_click_not_on_hover() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = stage(&gpu, 2401, "top", &tasks_widget(2401, ", open = \"click\""));
    let (x, y) = along("top", rect_on(id, "top"), 0.15);
    frame::bar_hover(id, x, y);
    assert_eq!(out(id), None, "open = click: hover opens nothing");
    assert!(frame::edge_input(id, x, y, Button::Left));
    assert_eq!(out(id).map(|o| o.0), Some(Panel::Group(301).popout_item()));
    done();
}

#[test]
fn the_wheel_over_a_group_is_the_widgets_own() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = stage(&gpu, 2402, "top", &tasks_widget(2402, ""));
    let r = rect_on(id, "top");
    let (x, y) = along("top", r, 0.15);
    assert!(frame::edge_input(id, x, y, Button::WheelUp), "a group: cycled by the widget");
    done();
}

/// The owner's report: the panel went the moment the pointer set out for it.
#[test]
fn a_hover_panel_waits_for_the_pointer_on_its_way_and_a_click_on_its_widget_pins_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    tray_link::fix_items(Some(vec![icon(41), icon(42)]));
    let id = stage(&gpu, 2500, "bottom", "{ kind = \"tray\", zone = \"center\", open = \"hover\" }");
    let set = |f: &dyn Fn(&mut frame::Mon)| f(frame::state().mons.iter_mut().find(|m| m.id == id).expect("the monitor"));
    set(&|m| m.drawers.grace = 300.0);
    let (x, y) = along("bottom", rect_on(id, "bottom"), 0.97);
    frame::bar_hover(id, x, y);
    assert!(out(id).is_some(), "it opened");
    // Off the widget before the panel was painted once, and then off both.
    frame::bar_leave(id);
    assert!(out(id).is_some(), "it is not painted yet: nothing to have left");
    paint(&gpu, id);
    frame::bar_hover(id, 20.0, 20.0);
    frame::bar_leave(id);
    assert!(out(id).is_some(), "it outlives the pointer for a while");
    assert!(frame::state().mons[0].drawers.watching(), "and the pointer is watched meanwhile");
    // The hand comes to press the widget and finds the panel out: it stays, and hover has no say any more.
    frame::bar_hover(id, x, y);
    assert!(frame::edge_input(id, x, y, Button::Left));
    std::thread::sleep(std::time::Duration::from_millis(330));
    frame::bar_leave(id);
    std::thread::sleep(std::time::Duration::from_millis(330));
    frame::bar_leave(id);
    assert!(out(id).is_some(), "pinned");
    // Pressed again it goes, and does not come straight back under the resting pointer.
    assert!(frame::edge_input(id, x, y, Button::Left));
    assert!(out(id).is_none());
    frame::bar_hover(id, x, y);
    assert!(out(id).is_none(), "the pointer has not left it");
    frame::bar_leave(id);
    frame::bar_hover(id, x, y);
    assert!(out(id).is_some());
    // Left alone it goes.
    paint(&gpu, id);
    frame::bar_leave(id);
    std::thread::sleep(std::time::Duration::from_millis(330));
    frame::bar_leave(id);
    assert!(out(id).is_none());
    done();
}

/// The owner's desk: Stickers, the dashboard by hover from the top edge. Its cards stand off the band, and the
/// strip between was nobody's.
#[test]
fn the_pointer_walks_from_the_top_edge_into_the_dashboards_cards_and_keeps_them() {
    use niriwin::model::skin::Skin;
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    // His monitor: what fills it is drawn half as large again, and the strip with it.
    let (w, h) = (2560, 1440);
    for (n, skin) in [Skin::Stickers, Skin::Notch, Skin::Drops, Skin::Showcase, Skin::Shade].into_iter().enumerate() {
        let id = MonitorId(2600 + n as u64);
        bar_data::freeze(Data::default());
        let mut cfg = Config::parse("[shell]\ndashboard = true\ndashboard-trigger = \"edge\"\nhover-delay = 0\n[shell.top]\nstate = \"band\"\nthickness = 38\nwidgets = []\n");
        cfg.frame.skin = skin;
        niriwin::shell::bar::configure(&cfg);
        frame::set_hosting(true);
        niriwin::shell::bar::show(snap(id));
        {
            let mut st = frame::state();
            st.settings = frame::Settings { skin, shell: cfg.worn(), ..Default::default() };
            st.snaps = vec![snap(id)];
            let mut m = frame::Mon::offscreen(id, w, h, 1.0);
            m.drawers.apply_shell(&st.settings.shell);
            st.mons = vec![m];
        }
        let mut at = 1000.0;
        let mut paint = || {
            at += 900.0;
            frame::own_offscreen(&gpu.kit, id, at).expect("a frame");
        };
        paint();
        let x = w as f32 / 2.0;
        frame::pointer(id, Some((x, 2.0)));
        frame::pointer(id, Some((x, 2.0)));
        paint();
        paint();
        let open = || frame::state().mons[0].drawers.dashboard.is_open();
        assert!(open(), "{skin:?}: the edge opens it");
        let card = frame::state().mons[0].zones.dashboard;
        // Every pixel of the way, resting longer than the grace right in the gap.
        for y in 2..(card.t as i32 + 40) {
            frame::pointer(id, Some((x, y as f32)));
            assert!(open(), "{skin:?}: lost at y = {y}, the card begins at {}", card.t);
        }
        frame::pointer(id, Some((x, card.t - 2.0)));
        std::thread::sleep(std::time::Duration::from_millis(320));
        frame::pointer(id, Some((x, card.t - 2.0)));
        assert!(open(), "{skin:?}: resting between the band and the card");
        // Far below it, for longer than the grace: gone.
        frame::pointer(id, Some((3.0, h as f32 - 3.0)));
        std::thread::sleep(std::time::Duration::from_millis(320));
        frame::pointer(id, Some((3.0, h as f32 - 3.0)));
        assert!(!open(), "{skin:?}: left, it goes");
    }
    done();
}

#[test]
fn a_click_on_a_task_puts_its_previews_away_and_a_single_window_has_one() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    let id = stage(&gpu, 2700, "top", &tasks_widget(2700, ""));
    let r = rect_on(id, "top");
    let (x, y) = along("top", r, 0.85);
    frame::bar_hover(id, x, y);
    assert_eq!(out(id).map(|o| o.0), Some(Panel::Group(303).popout_item()), "one window, previewed all the same");
    assert!(frame::edge_input(id, x, y, Button::Left));
    assert_eq!(out(id), None, "what was asked for is done");
    frame::bar_hover(id, x, y);
    assert_eq!(out(id), None, "the pointer still rests on it");
    let (x, y) = along("top", r, 0.15);
    frame::bar_hover(id, x, y);
    assert_eq!(out(id).map(|o| o.0), Some(Panel::Group(301).popout_item()), "another task has its own");
    done();
}
