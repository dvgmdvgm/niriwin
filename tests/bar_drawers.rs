//! **The bar's panels are drawers** (unified-shell ticket 16): each of the seven opens out of
//! its widget's edge, drawn by the frame's painter - in the Bar layout (preset A) and in the
//! Frame layout (a scheme) - with the controls the accepted canvas shows, found here by name.
//! Needs a hardware Direct3D device, as the goldens do.


use niriwin::model::bar::{BarSnapshot, ShelfView};
use niriwin::model::bar_widgets::CONFIRM_MS;
use niriwin::model::config::{Config, ShelfButton};
use niriwin::model::drawers::Kind;
use niriwin::model::frame::Box2;
use niriwin::model::ids::MonitorId;
use niriwin::model::intents::Motion;
use niriwin::model::shell_config::Side;
use niriwin::shell::bar_data::{self, Battery, Data, Media};
use niriwin::shell::frame::{self, panels, Hit, Mon};
use niriwin::shell::{bar, bar_panel, gpu::Gpu};

use crate::PROGRAM as ONE;

const KINDS: [Kind; 7] = [Kind::QuickSettings, Kind::Media, Kind::Calendar, Kind::Sysmon, Kind::Keyboard, Kind::Actions, Kind::Power];

fn data() -> Data {
    Data {
        cpu: Some(12.0),
        ram: None,
        battery: Some(Some(Battery { percent: 82, charging: false, minutes_left: Some(220) })),
        volume: Some((64, false)),
        output: Some("Speakers".into()),
        mic: Some((80, true)),
        brightness: Some(Some(70)),
        wifi: Some(Some(true)),
        bluetooth: Some(Some(false)),
        network: Some(Some("Home-5G".into())),
        plan: Some(("Balanced".into(), vec!["Balanced".into(), "Power saver".into()])),
        media: Some(Some(Media { title: "Says".into(), artist: "Nils Frahm".into(), album: "Spaces".into(), playing: true, position: Some(1.0), length: Some(4.0) })),
        layout: Some("EN".into()),
        layouts: Some(vec![("EN".into(), "English".into()), ("UK".into(), "Ukrainian".into())]),
        ..Data::default()
    }
}

fn names(kind: Kind) -> Vec<String> {
    panels::plan(kind, "").items.into_iter().filter(|i| i.hit.is_some()).map(|i| i.name).collect()
}

#[test]
fn each_panel_has_the_controls_of_the_accepted_canvas() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    bar_data::freeze(data());
    let want: [(Kind, &[&str]); 7] = [
        (
            Kind::QuickSettings,
            &["Mute", "Volume", "Microphone mute", "Microphone", "Brightness", "Wi-Fi", "Bluetooth", "Night light", "Do not disturb", "Power plan", "Previous", "Pause", "Next", "Overview", "Animations", "Configurator"],
        ),
        (Kind::Media, &["Previous", "Pause", "Next"]),
        (Kind::Calendar, &["Previous month", "Next month"]),
        (Kind::Sysmon, &[]),
        (Kind::Keyboard, &["EN  English", "UK  Ukrainian"]),
        (Kind::Actions, &["Overview", "Animations: on", "Open configurator", "Reload config", "A"]),
        (Kind::Power, &["Lock", "Sleep", "Restart", "Sign out"]),
    ];
    for (kind, controls) in want {
        let have = names(kind);
        for c in controls {
            assert!(have.iter().any(|h| h == c), "{kind:?}: no control named {c:?} in {have:?}");
        }
    }
}

/// What a media panel works: every place the track has a line is one to press, the player's own volume beside
/// everyone's; and with Windows' media service off it says so and offers the way out.
#[test]
fn the_media_panel_seeks_sets_the_volume_and_says_why_it_cannot() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let voice = |exe: &str| niriwin::shell::mixer::Voice { exe: exe.into(), level: 40, muted: false, sounding: true, sent: None };
    let playing = Data { player: Some("C:\\b\\zen.exe".into()), voices: vec![voice("C:\\a\\game.exe"), voice("C:\\b\\zen.exe")], ..data() };
    bar_data::freeze(playing.clone());
    let media = names(Kind::Media);
    for c in ["Position", "Volume", "Mute", "Program volume"] {
        assert_eq!(media.iter().filter(|n| *n == c).count(), 1, "{c}: {media:?}");
    }
    assert!(names(Kind::QuickSettings).contains(&"Position".to_string()), "the card in quick settings too");
    let off = "Turn it on (Windows asks first)".to_string();
    assert!(!media.contains(&off));
    bar_data::freeze(Data { no_sessions: true, ..playing });
    assert!(names(Kind::Media).contains(&off) && names(Kind::QuickSettings).contains(&off));
    bar_data::freeze(data());
}

/// The owner's machine, 2027-01-01: location off by policy, no device paired. The page said "No networks in
/// range" with Wi-Fi on, and there was nothing to press for a device.
#[test]
fn the_wifi_and_bluetooth_pages_have_something_to_do_with_location_off_and_nothing_paired() {
    use niriwin::shell::bluetooth::{Ask, Found};
    use niriwin::shell::frame::panels::Page;
    use niriwin::shell::sysinfo::{self, saved_rows, FrameData};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    bar_data::freeze(Data { bluetooth: Some(Some(true)), ..data() });
    let quick = || panels::plan(Kind::QuickSettings, "").texts();
    let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
    bar_panel::turn_to(Page::Wifi);
    sysinfo::freeze(FrameData { wifi_hidden: true, networks: Some(saved_rows(vec!["Office".into(), "Home".into()], Some(("Home".into(), 80)))), ..Default::default() });
    let t = quick();
    assert!(!has(&t, "No networks in range"), "{t:?}");
    for s in ["Home", "Connected", "Office", "Saved", "All networks", "Turn on location"] {
        assert!(has(&t, s), "{s}: {t:?}");
    }
    assert_eq!(t.iter().filter(|x| *x == "Home").count(), 1, "the one we are on is listed once");
    bar_panel::turn_to(Page::Bluetooth);
    let found = vec![Found { id: "a".into(), name: "Headset".into() }];
    sysinfo::freeze(FrameData { bt_found: found.clone(), ..Default::default() });
    let t = quick();
    assert!(has(&t, "Headset") && has(&t, "Pair"), "{t:?}");
    sysinfo::freeze(FrameData { bt_found: found, bt_busy: Some("Headset".into()), bt_asks: Some(Ask { name: "Headset".into(), pin: "123456".into(), confirm: true }), ..Default::default() });
    let t = quick();
    assert!(has(&t, "Does Headset show 123456?") && has(&t, "It does") && !has(&t, "Pair"), "{t:?}");
    bar_panel::turn_to(Page::None);
    sysinfo::freeze(Default::default());
    bar_data::freeze(data());
}

#[test]
fn a_source_with_no_data_reads_as_a_dash_and_an_armed_verb_says_so() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    bar_data::freeze(Data::default());
    let texts = |k| panels::plan(k, "").texts();
    assert!(texts(Kind::Sysmon).iter().any(|t| t == "\u{2014}"), "{:?}", texts(Kind::Sysmon));
    bar_data::freeze(data());
    let mut c = niriwin::model::bar_widgets::Confirm::new();
    assert!(!c.press(1, 0), "the first press arms");
    assert!(c.armed(10).is_some());
    assert!(c.press(1, 10), "the second acts");
    assert!(!c.press(2, 20) && !c.press(2, 20 + CONFIRM_MS + 1), "lapsed or another verb arms again");
}

#[test]
fn an_icon_only_widget_on_a_vertical_edge_shows_its_text_in_its_drawer() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    bar_data::freeze(data());
    assert!(panels::plan(Kind::Keyboard, "ENG").texts().iter().any(|t| t == "ENG"));
    assert!(!panels::plan(Kind::Keyboard, "").texts().iter().any(|t| t == "ENG"));
}

fn snapshot(monitor: MonitorId) -> BarSnapshot {
    BarSnapshot {
        monitor,
        pills: vec![],
        floats: vec![],
        sunken: false,
        tasks: Default::default(),
        zones: vec![],
        shelf: Some(ShelfView { at: ShelfButton::Right, count: 0 }),
        motion: Motion::Workspace { dy: 0.0 },
    }
}

fn gpu() -> Gpu {
    niriwin::shell::icon_font::resolve().expect("an icon font");
    niriwin::shell::widgets::preset::fix_clock("14:32");
    Gpu::create(&std::env::temp_dir()).expect("this test needs a hardware Direct3D device")
}

const W: i32 = 1280;
const H: i32 = 720;

/// Set a monitor up for the Bar layout (preset A) and draw it; pixels are premultiplied BGRA.
fn bar_layout(gpu: &Gpu, monitor: MonitorId, open: Option<(Kind, Side, f32)>) -> Vec<u8> {
    let cfg = Config::parse("[bar]\npreset = \"amber\"\n");
    bar::configure(&cfg);
    bar::show(snapshot(monitor));
    niriwin::shell::widgets::preset::fix_desk(None);
    {
        let mut st = frame::state();
        // The shell this config says, not what a test before this one left in the frame's
        // settings (a left band under x = 40 made a press "on the desktop" a press on us).
        st.settings.shell = cfg.shell_settings();
        st.mons.clear();
        st.mons.push(Mon::offscreen(monitor, W, H, 1.0));
    }
    if let Some((kind, side, along)) = open {
        frame::open_widget_at(monitor, 0, kind, side, niriwin::model::bar_widgets::Zone::Center, (along, along), "", 0.0);
    }
    let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 10_000.0);
    let _ = gpu.kit.offscreen(W as u32, H as u32, draw);
    gpu.kit.offscreen(W as u32, H as u32, draw).expect("a frame")
}

fn ink(px: &[u8], b: Box2) -> usize {
    let mut n = 0;
    for y in b.t as i32..b.b as i32 {
        for x in b.l as i32..b.r as i32 {
            if px[((y * W + x) * 4 + 3) as usize] > 0 {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn each_drawer_drawn_out_of_the_bar_has_ink_in_its_rectangle_and_its_controls_as_hits() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let monitor = MonitorId(2100);
    let rest = bar_layout(&gpu, monitor, None);
    for kind in KINDS {
        let px = bar_layout(&gpu, monitor, Some((kind, Side::Top, 900.0)));
        if let Ok(dir) = std::env::var("NIRIWIN_DRAWER_SHOTS") {
            let file = std::path::Path::new(&dir).join(format!("{kind:?}-top.png"));
            niriwin::shell::picture::png_of_bgra(W as u32, H as u32, &px, &file).expect("a png");
        }
        let (rect, hits) = {
            let st = frame::state();
            let m = &st.mons[0];
            let hole = Box2::new(0.0, m.region[0].b, W as f32, H as f32);
            let (w, h) = panels::size(kind, "");
            let r = niriwin::model::frame::rest(&hole, niriwin::model::frame::Edge::Top, w, h, 900.0);
            (r, m.hits.iter().filter(|(_, h)| matches!(h, Hit::Panel(_) | Hit::Level(..))).count())
        };
        // Below the fillet and the band: the drawer's own body.
        let body = Box2::new(rect.l + 4.0, rect.t + 4.0, rect.r - 4.0, rect.b - 4.0);
        assert!(ink(&px, body) as f32 > body.w() * body.h() * 0.9, "{kind:?}: the drawer is not filled");
        assert_eq!(ink(&rest, body), 0, "{kind:?}: nothing there at rest");
        let wanted = names(kind).len();
        assert_eq!(hits, wanted, "{kind:?}: every control is a hit");
    }
}

/// The drawer and the band are one shape: the band's own hairline does not run across the
/// drawer's mouth, and the fillet beside the drawer is ink (unified-shell review, finding 6).
#[test]
fn a_drawer_out_of_the_bar_is_filleted_into_the_band() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let monitor = MonitorId(2103);
    // The wall clock moves the band's own tweens between the draws; with motion snapped there is
    // nothing in flight to sample (it failed once under load).
    niriwin::shell::motion::set_anim_scale(0.0);
    let px = bar_layout(&gpu, monitor, Some((Kind::Power, Side::Top, 900.0)));
    niriwin::shell::motion::set_anim_scale(1.0);
    let (rect, band) = {
        let st = frame::state();
        let m = &st.mons[0];
        let band = m.region[0].b;
        let (w, h) = panels::size(Kind::Power, "");
        (niriwin::model::frame::rest(&Box2::new(0.0, band, W as f32, H as f32), niriwin::model::frame::Edge::Top, w, h, 900.0), band)
    };
    let at = |x: f32, y: f32| -> [u8; 4] {
        let i = ((y as i32 * W + x as i32) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    let x = (rect.l + rect.r) / 2.0 + 40.0;
    assert_eq!(at(x, band - 1.0), at(x, band + 3.0), "the band's hairline is covered where the drawer leaves it");
    assert!(at(rect.l - 3.0, band + 1.0)[3] > 0, "the fillet beside the drawer has ink");
    assert_eq!(at(rect.l - 12.0, band + 1.0)[3], 0, "and only as wide as its radius");
}

/// A drawer out of the bar touches the band's bottom edge, with `[shell] scale` other than 1
/// too: the Bar layout's band is in the monitor's own pixels, so no strip of desktop between.
#[test]
fn a_drawer_out_of_the_bar_touches_the_band_at_any_shell_scale() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let monitor = MonitorId(2105);
    niriwin::shell::motion::set_anim_scale(0.0);
    frame::state().settings.ui_scale = 0.9;
    bar_layout(&gpu, monitor, Some((Kind::Power, Side::Top, 900.0)));
    frame::state().settings.ui_scale = 1.0;
    niriwin::shell::motion::set_anim_scale(1.0);
    let st = frame::state();
    let m = &st.mons[0];
    let band = m.region[0].b;
    let drawer = m.widget.as_ref().expect("the drawer is out").at;
    assert_eq!(drawer.t, band, "the drawer's top is the band's bottom");
}

/// The wheel over a drawer's slider is the frame's in the Bar layout, not the bar's (finding 11).
#[test]
fn the_wheel_over_a_drawers_slider_reaches_the_frame_in_the_bar_layout() {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{WM_MOUSEMOVE, WM_MOUSEWHEEL};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let monitor = MonitorId(2104);
    bar_layout(&gpu, monitor, Some((Kind::QuickSettings, Side::Top, 900.0)));
    let slider = {
        let st = frame::state();
        st.mons[0].hits.iter().find_map(|(b, h)| matches!(h, Hit::Level(..)).then_some(*b)).expect("a slider in quick settings")
    };
    let at = |x: f32, y: f32| LPARAM(((y as isize) << 16) | (x as isize & 0xFFFF));
    let (x, y) = ((slider.l + slider.r) / 2.0, (slider.t + slider.b) / 2.0);
    // The screen is the monitor's own here (its corner is the origin).
    assert!(frame::takes_mouse(HWND(std::ptr::null_mut()), WM_MOUSEWHEEL, at(x, y)), "the wheel over the slider");
    assert!(frame::takes_mouse(HWND(std::ptr::null_mut()), WM_MOUSEMOVE, at(x, y)));
    assert!(!frame::takes_mouse(HWND(std::ptr::null_mut()), WM_MOUSEWHEEL, at(40.0, 400.0)), "the desktop's wheel is not the frame's");
}

#[test]
fn a_second_drawer_on_an_edge_closes_the_first_and_an_outside_press_closes_the_open_one() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let gpu = gpu();
    bar_data::freeze(data());
    let monitor = MonitorId(2101);
    bar_layout(&gpu, monitor, Some((Kind::QuickSettings, Side::Top, 900.0)));
    assert_eq!(frame::widget_open_from(monitor), Some(0));
    frame::open_widget_at(monitor, 1, Kind::Media, Side::Top, niriwin::model::bar_widgets::Zone::Center, (700.0, 700.0), "", 20_000.0);
    {
        let st = frame::state();
        let m = &st.mons[0];
        assert!(!m.drawers.get(Kind::QuickSettings).is_open() && m.drawers.get(Kind::Media).is_open());
    }
    assert_eq!(frame::widget_open_from(monitor), Some(1));
    // The same widget again closes it; another one moves it.
    frame::open_widget_at(monitor, 1, Kind::Media, Side::Top, niriwin::model::bar_widgets::Zone::Center, (700.0, 700.0), "", 20_001.0);
    assert_eq!(frame::widget_open_from(monitor), None);
    frame::open_widget_at(monitor, 2, Kind::Power, Side::Top, niriwin::model::bar_widgets::Zone::Center, (1100.0, 1100.0), "", 20_002.0);
    // Laid out once, a press inside the drawer keeps it and one outside closes it.
    let draw = |kit: &niriwin::shell::paint::Kit| frame::paint_offscreen(kit, monitor, 30_000.0);
    let _ = gpu.kit.offscreen(W as u32, H as u32, draw);
    frame::outside_press_at(40, 600, 30_000.0);
    assert_eq!(frame::widget_open_from(monitor), None, "a press on the desktop closes it");
    frame::open_widget_at(monitor, 2, Kind::Power, Side::Top, niriwin::model::bar_widgets::Zone::Center, (1100.0, 1100.0), "", 40_000.0);
    let _ = gpu.kit.offscreen(W as u32, H as u32, |kit| frame::paint_offscreen(kit, monitor, 50_000.0));
    frame::outside_press_at(1100, 80, 50_000.0);
    assert_eq!(frame::widget_open_from(monitor), Some(2), "a press on the drawer keeps it");
}

/// Ticket 25: the snapshot reaches the frame in every layout that stands on its windows, so a
/// widget on any edge has the workspaces and the title to draw (it was kept only in the Frame).
#[test]
fn the_bar_and_custom_layouts_keep_the_snapshot_for_their_widgets() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let custom = "[shell]
kind = \"custom\"
[shell.left]
state = \"band\"
thickness = 60
";
    for (toml, id) in [("[bar]
preset = \"amber\"
", 2110), (custom, 2111)] {
        bar::configure(&Config::parse(toml));
        assert!(frame::hosting(), "{toml}");
        bar::show(snapshot(MonitorId(id)));
        assert!(frame::state().snaps.iter().any(|s| s.monitor == MonitorId(id)), "{toml}");
    }
}

/// The OSD's schedule button: a click opened the brightness schedule only on the next mouse move
/// (the click marked nothing to paint), and another monitor's paint, its OSD hidden, closed it
/// again at once (one switch for every monitor).
#[test]
fn the_schedule_button_opens_the_schedule_at_once_and_only_on_its_monitor() {
    use niriwin::model::drawers::Why;
    use niriwin::shell::frame::drawers_paint::{act, sizes};
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let (a, b) = (MonitorId(2120), MonitorId(2121));
    {
        let mut st = frame::state();
        st.mons.clear();
        st.mons.push(Mon::offscreen(a, W, H, 1.0));
        st.mons.push(Mon::offscreen(b, W, H, 1.0));
        st.mons[0].drawers.open(Kind::Osd, Why::Hover, 0.0);
        st.mons.iter_mut().for_each(|m| m.dirty = false);
    }
    let narrow = sizes(&mut frame::state(), 0, 1.0, 0.0).osd.0;
    assert!(act(a, &Hit::BrightnessSchedule, frame::Button::Left));
    assert!(frame::state().mons[0].dirty, "the click paints its monitor");
    let mut st = frame::state();
    let _ = sizes(&mut st, 1, 1.0, 0.0);
    assert!(sizes(&mut st, 0, 1.0, 0.0).osd.0 > narrow, "another monitor's paint leaves it open");
}
